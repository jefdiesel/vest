//! Names Wallet as Vest's signer: the module reads schedules from the network itself (public
//! state, no wallet needed) and hands each write to Names Wallet as a `propose_call` or
//! `propose_private_call`, which the person approves in the Names app
//! (docs/wallet/PROVIDER-SDK.md of the Names Wallet).
//!
//! What Names Wallet's `propose_call` carries: the vesting program, the chosen account's data for
//! it, other accounts' data, its own accounts (PDAs), LEZ balances, the network clock (since Names
//! 0.18), and for token schedule creation (`create_call`) the token program as a second program
//! with the creator's holding, the token definition, the schedule's holding and optional native
//! LEZ fee float, matching the CLI's actor layout (`sdk/src/lez.rs`).
//!
//! Private claims (`private_claim_call`) go through `propose_private_call` with a public `signer`
//! (`private_call_signer`, SDK 1.1): the beneficiary's public account signs and pays the fee,
//! while a one-time blinded address of the person's shared private account receives the payout.
//! That path carries both native-LEZ schedules (one program) and token schedules (the vesting
//! program plus the token program). Public token claims and management writes still refuse with
//! plain words.

use crate::backend::{ModuleBackend, WalletAccount};
use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use vesting_core::{AccountId, Event, Schedule, Timestamp};
use vesting_program::{
    clock, schedule_seed, Asset, Instruction, NewSchedule, ScheduleState, Sponsor,
};
use vesting_sdk::names::{base58, RpcClient};
use vesting_sdk::{Backend, BackendError, ScheduleId};

/// What the module's direct writes answer with Names Wallet as the signer: those go through
/// Names Wallet as `propose_call`s (`create_call`, `claim_call`, `cancel_call`, ...), which the
/// person approves in the Names app.
pub const NOT_YET: &str = "With Names Wallet, Vest asks Names to sign each change: approve it in the Names app (create_call, claim_call, cancel_call, irrevocable_call, signal_call, transfer_call). To sign here instead, use a wallet folder (Settings, Advanced).";

/// What Names Wallet can't do for a token schedule yet.
const NO_TOKENS: &str = "Names Wallet can't sign for a token schedule yet: it reaches the token program's accounts, which Names Wallet's program calls don't carry. LEZ schedules work.";

/// Upper bound on the fee a private claim may pay (native LEZ base units).
/// Live testnet token private claim cost ~5.97M LEZ (docs/live/testnet-041-20261206.md).
pub const PRIVATE_CLAIM_MAX_FEE: u128 = 20_000_000;

/// An operation on an existing schedule that reads the clock, as Names Wallet signs it.
pub enum NamesOp {
    Cancel,
    MakeIrrevocable,
    SignalMilestone(u32),
    TransferBeneficiary(AccountId),
}

/// The network clock as Names Wallet 0.18's `propose_call` takes it: another program's account,
/// read only (`{"account", "program"}`).
pub fn clock_entry() -> Value {
    json!({
        "account": base58(&clock::CLOCK_PROGRAM_ACCOUNT_ID.into_value()),
        "program": base58(&clock::clock_account_id().into_value()),
    })
}

/// 32 random bytes: a new schedule's nonce.
pub fn random_nonce() -> Result<[u8; 32], String> {
    use std::io::Read as _;
    let mut out = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut out))
        .map_err(|e| format!("could not make a nonce: {e}"))?;
    Ok(out)
}

/// Matches `token_core::TokenState` (`vendor/lez-programs-token/core/src/lib.rs`, append-only
/// Borsh wire format): variant 0 = Definition, variant 1 = Holding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenState {
    Definition(TokenDefinition),
    Holding(TokenHolding),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenDefinition {
    pub name: String,
    pub total_supply: u128,
    pub authority: Option<lee_core::account::AccountId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenHolding {
    pub definition_id: lee_core::account::AccountId,
    pub balance: u128,
}

impl BorshSerialize for TokenDefinition {
    fn serialize<W: borsh::io::Write>(&self, writer: &mut W) -> borsh::io::Result<()> {
        BorshSerialize::serialize(&self.name, writer)?;
        BorshSerialize::serialize(&self.total_supply, writer)?;
        BorshSerialize::serialize(&self.authority, writer)?;
        Ok(())
    }
}

impl BorshDeserialize for TokenDefinition {
    fn deserialize_reader<R: borsh::io::Read>(reader: &mut R) -> borsh::io::Result<Self> {
        Ok(Self {
            name: String::deserialize_reader(reader)?,
            total_supply: u128::deserialize_reader(reader)?,
            authority: Option::<lee_core::account::AccountId>::deserialize_reader(reader)?,
        })
    }
}

impl BorshSerialize for TokenHolding {
    fn serialize<W: borsh::io::Write>(&self, writer: &mut W) -> borsh::io::Result<()> {
        BorshSerialize::serialize(&self.definition_id, writer)?;
        BorshSerialize::serialize(&self.balance, writer)?;
        Ok(())
    }
}

impl BorshDeserialize for TokenHolding {
    fn deserialize_reader<R: borsh::io::Read>(reader: &mut R) -> borsh::io::Result<Self> {
        Ok(Self {
            definition_id: lee_core::account::AccountId::deserialize_reader(reader)?,
            balance: u128::deserialize_reader(reader)?,
        })
    }
}

impl BorshSerialize for TokenState {
    fn serialize<W: borsh::io::Write>(&self, writer: &mut W) -> borsh::io::Result<()> {
        match self {
            TokenState::Definition(def) => {
                BorshSerialize::serialize(&0u8, writer)?;
                BorshSerialize::serialize(def, writer)
            }
            TokenState::Holding(holding) => {
                BorshSerialize::serialize(&1u8, writer)?;
                BorshSerialize::serialize(holding, writer)
            }
        }
    }
}

impl BorshDeserialize for TokenState {
    fn deserialize_reader<R: borsh::io::Read>(reader: &mut R) -> borsh::io::Result<Self> {
        match u8::deserialize_reader(reader)? {
            0 => Ok(TokenState::Definition(TokenDefinition::deserialize_reader(
                reader,
            )?)),
            1 => Ok(TokenState::Holding(TokenHolding::deserialize_reader(
                reader,
            )?)),
            other => Err(borsh::io::Error::new(
                borsh::io::ErrorKind::InvalidData,
                format!("unknown TokenState variant {other}"),
            )),
        }
    }
}

/// One token holding of a shared public account, with its definition's name when readable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountTokenHolding {
    pub account: AccountId,
    pub definition: AccountId,
    pub name: Option<String>,
    pub balance: u128,
    pub total_supply: Option<u128>,
}

#[derive(Serialize, Deserialize, Default)]
struct IdMap {
    next: ScheduleId,
    /// Local id -> schedule account, hex.
    ids: BTreeMap<ScheduleId, String>,
}

pub struct NamesBackend {
    rpc: RpcClient,
    program: [u8; 32],
    token_program: Option<[u8; 32]>,
    map_path: PathBuf,
    map: IdMap,
    accounts: Vec<WalletAccount>,
}

fn io(error: impl ToString) -> BackendError {
    BackendError::Io(error.to_string())
}

fn lee(id: [u8; 32]) -> lee_core::account::AccountId {
    lee_core::account::AccountId::new(id)
}

impl NamesBackend {
    pub fn open(
        rpc: RpcClient,
        program: [u8; 32],
        token_program: Option<[u8; 32]>,
        map_path: &Path,
        accounts: Vec<WalletAccount>,
    ) -> Result<Self, BackendError> {
        let map = match std::fs::read(map_path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|e| BackendError::Decode(e.to_string()))?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => IdMap::default(),
            Err(error) => return Err(io(error)),
        };
        Ok(Self {
            rpc,
            program,
            token_program,
            map_path: map_path.to_path_buf(),
            map,
            accounts,
        })
    }

    pub fn token_program(&self) -> Option<[u8; 32]> {
        self.token_program
    }

    pub fn set_accounts(&mut self, accounts: Vec<WalletAccount>) {
        self.accounts = accounts;
    }

    pub fn rpc(&self) -> &RpcClient {
        &self.rpc
    }

    fn persist(&self) -> Result<(), BackendError> {
        let bytes = serde_json::to_vec_pretty(&self.map)
            .map_err(|e| BackendError::Decode(e.to_string()))?;
        if let Some(parent) = self.map_path.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        std::fs::write(&self.map_path, bytes).map_err(io)
    }

    fn address(&self, id: ScheduleId) -> Result<AccountId, BackendError> {
        let hex = self.map.ids.get(&id).ok_or(BackendError::NotFound(id))?;
        hex::decode(hex)
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| BackendError::Decode("schedule address is not 32 bytes".into()))
    }

    fn actor_state(
        &self,
        account: &AccountId,
        program: &AccountId,
    ) -> Result<Vec<u8>, BackendError> {
        match self.rpc.get_actor_state(&base58(account), &base58(program)) {
            Ok(bytes) => Ok(bytes),
            // An account with nothing for this program.
            Err(error) if error.to_string().contains("no state for the program") => Ok(Vec::new()),
            Err(error) => Err(io(error)),
        }
    }

    /// The schedule account's whole state (asset, float, schedule).
    pub fn state_of(&self, address: &AccountId) -> Result<Option<ScheduleState>, BackendError> {
        let bytes = self.actor_state(address, &self.program)?;
        if bytes.is_empty() {
            return Ok(None);
        }
        borsh::from_slice(&bytes)
            .map(Some)
            .map_err(|e| BackendError::Decode(format!("not a vesting schedule: {e}")))
    }

    /// The token program's state on `account` (a definition or a holding), or `None` when empty.
    pub fn token_state_of(
        &self,
        account: &AccountId,
        token_program: &AccountId,
    ) -> Result<Option<TokenState>, BackendError> {
        let bytes = self.actor_state(account, token_program)?;
        if bytes.is_empty() {
            return Ok(None);
        }
        borsh::from_slice(&bytes)
            .map(Some)
            .map_err(|e| BackendError::Decode(format!("not a token state: {e}")))
    }

    /// The token holding of `account` under the network's token program, if any.
    pub fn token_holding_of(&self, account: &AccountId) -> Result<Option<TokenHolding>, String> {
        let Some(tp) = self.token_program else {
            return Ok(None);
        };
        match self
            .token_state_of(account, &tp)
            .map_err(|e| e.to_string())?
        {
            Some(TokenState::Holding(holding)) => Ok(Some(holding)),
            _ => Ok(None),
        }
    }

    /// The token definition at `definition` under the network's token program, if any.
    pub fn token_definition_of(
        &self,
        definition: &AccountId,
    ) -> Result<Option<TokenDefinition>, String> {
        let Some(tp) = self.token_program else {
            return Ok(None);
        };
        match self
            .token_state_of(definition, &tp)
            .map_err(|e| e.to_string())?
        {
            Some(TokenState::Definition(def)) => Ok(Some(def)),
            _ => Ok(None),
        }
    }

    /// Native LEZ balance of `account`, read from the chain's native token actor.
    pub fn native_balance_of(&self, account: &AccountId) -> Result<u128, String> {
        let native_prog = lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID.into_value();
        let bytes = self
            .actor_state(account, &native_prog)
            .map_err(|e| e.to_string())?;
        if bytes.is_empty() {
            return Ok(0);
        }
        lee_core::native_token::decode_balance(&bytes)
            .map_err(|e| format!("could not read native LEZ balance: {e}"))
    }

    /// Token holdings of every shared public account under the network's token program, with each
    /// token definition's name (when readable).
    pub fn token_holdings(&self) -> Result<Vec<AccountTokenHolding>, String> {
        if self.token_program.is_none() {
            return Ok(Vec::new());
        }
        let mut defs: BTreeMap<AccountId, Option<TokenDefinition>> = BTreeMap::new();
        let mut out = Vec::new();
        for account in self.accounts.iter().filter(|a| !a.private) {
            let Some(holding) = self.token_holding_of(&account.id)? else {
                continue;
            };
            let definition = *holding.definition_id.value();
            let def = if let Some(cached) = defs.get(&definition) {
                cached.clone()
            } else {
                let fetched = self.token_definition_of(&definition).ok().flatten();
                defs.insert(definition, fetched.clone());
                fetched
            };
            let name = def
                .as_ref()
                .and_then(|d| crate::display::clean_token_name(&d.name));
            out.push(AccountTokenHolding {
                account: account.id,
                definition,
                name,
                balance: holding.balance,
                total_supply: def.as_ref().map(|d| d.total_supply),
            });
        }
        Ok(out)
    }

    /// The `propose_call` that claims, publicly, what schedule `id` has vested for `caller` (its
    /// beneficiary) at the network's time: `ClaimAsOf` with the schedule's data, its LEZ and the
    /// caller's LEZ. Native-LEZ schedules only.
    pub fn claim_call(&self, id: ScheduleId, caller: AccountId) -> Result<Value, String> {
        let address = self.address(id).map_err(|e| e.to_string())?;
        let state = self
            .state_of(&address)
            .map_err(|e| e.to_string())?
            .ok_or("this schedule isn't on the network")?;
        if !matches!(state.asset, Asset::Native) {
            return Err("Names Wallet can't claim a token schedule for Vest yet: the claim reaches the token program's accounts, which Names Wallet's program calls don't carry. LEZ schedules can be claimed.".into());
        }
        let schedule = state
            .schedule
            .ok_or("this schedule is still being created; try again in a moment")?;
        let now = self.try_now().map_err(|e| e.to_string())?;
        let (_, amount, _event) =
            vesting_core::claim(&schedule, caller, now, false).map_err(|e| e.message())?;
        // Pass raw chain clock `now` (not `event.at = max(now, last_time)`): the program applies
        // `state.effective_time(as_of)` on chain, while `.timestamp_window(now..)` stays valid
        // even if canonical time steps backwards below `schedule.last_time`.
        let instruction = Instruction::ClaimAsOf {
            schedule: lee(address),
            to: lee(caller),
            to_private: false,
            as_of: now,
        };
        let message = borsh::to_vec(&instruction).map_err(|e| e.to_string())?;
        let s = base58(&address);
        let accounts =
            json!([s, { "account": s, "balance": true }, { "account": "signer", "balance": true }]);
        Ok(json!({
            "program": base58(&self.program),
            "accounts_json": accounts.to_string(),
            "instruction_hex": hex::encode(message),
            "amount": amount.to_string(),
            "caller": format!("Public/{}", base58(&caller)),
            "caller_hex": hex::encode(caller),
            "schedule_address": hex::encode(address),
            "schedule_address_base58": s,
            "as_of": now,
        }))
    }

    /// The `propose_private_call` arguments that claim schedule `id` privately for `caller` (its
    /// beneficiary, signing and paying the fee in public) into a one-time blinded address of
    /// `private` (a shared private account of the wallet). Supports both native-LEZ schedules and
    /// token schedules, matching the Vest CLI's actor layout (`sdk/src/lez.rs`).
    pub fn private_claim_call(
        &self,
        id: ScheduleId,
        caller: AccountId,
        private: AccountId,
    ) -> Result<Value, String> {
        let address = self.address(id).map_err(|e| e.to_string())?;
        let state = self
            .state_of(&address)
            .map_err(|e| e.to_string())?
            .ok_or("this schedule isn't on the network")?;
        let schedule = state
            .schedule
            .ok_or("this schedule is still being created; try again in a moment")?;
        let now = self.try_now().map_err(|e| e.to_string())?;
        let (_, amount, _event) =
            vesting_core::claim(&schedule, caller, now, true).map_err(|e| e.message())?;
        let opening = random_nonce()?;
        let alias = lee(private).blinded(&opening);
        // Pass raw chain clock `now` so `.timestamp_window(now..)` stays valid even if canonical
        // time steps backwards below `schedule.last_time`.
        let instruction = Instruction::ClaimAsOf {
            schedule: lee(address),
            to: alias,
            to_private: true,
            as_of: now,
        };
        let message = borsh::to_vec(&instruction).map_err(|e| e.to_string())?;
        let s = base58(&address);
        let prog = base58(&self.program);
        let mut programs = vec![prog.clone()];
        let mut accounts = vec![json!({ "account": s, "program": prog })];
        let mut credits = Vec::new();
        let (is_token, token_id, token_program) = match state.asset {
            Asset::Native => {
                accounts.push(json!({ "account": s, "program": "native" }));
                accounts.push(json!({
                    "actor": "account",
                    "program": "native",
                    "openings": true,
                    "authorizes": false,
                }));
                credits.push(json!({ "asset": "LEZ", "amount": amount.to_string() }));
                (false, [0u8; 32], None)
            }
            Asset::Token {
                program,
                definition,
            } => {
                let tok_prog = base58(program.value());
                if tok_prog != prog {
                    programs.push(tok_prog.clone());
                }
                // Matches sdk/src/lez.rs:881-945: schedule holding, alias holding (authorizes
                // InitializeHolding), token definition, alias native, schedule native float.
                accounts.push(json!({ "account": s, "program": tok_prog }));
                accounts.push(json!({
                    "actor": "account",
                    "program": tok_prog,
                    "openings": true,
                }));
                accounts.push(json!({
                    "account": base58(definition.value()),
                    "program": tok_prog,
                }));
                accounts.push(json!({
                    "actor": "account",
                    "program": "native",
                    "openings": true,
                }));
                accounts.push(json!({ "account": s, "program": "native" }));
                credits.push(json!({
                    "asset": format!("token:{}", hex::encode(definition.value())),
                    "amount": amount.to_string(),
                }));
                let draw = state.per_claim.min(state.float);
                if draw > 0 {
                    credits.push(json!({ "asset": "LEZ", "amount": draw.to_string() }));
                }
                (true, definition.into_value(), Some(program.into_value()))
            }
        };
        // Public beneficiary signs and pays the fee from its native LEZ actor.
        accounts.push(json!({ "actor": "signer", "program": "native" }));
        // A claim that empties a sponsored schedule returns any unused float to the creator.
        if state.float > 0 && schedule.creator != caller {
            accounts.push(json!({
                "account": base58(&schedule.creator),
                "program": "native",
            }));
        }
        let signer = format!("Public/{}", base58(&caller));
        let account = format!("Private/{}", base58(&private));
        let call = json!({
            "signer": signer,
            "programs": programs,
            "accounts": accounts,
            "message": hex::encode(message),
            "openings": [hex::encode(opening)],
            "fee_payer": "signer",
            "declared": {
                "credits": credits,
                "signer_debits": [],
                "max_fee": PRIVATE_CLAIM_MAX_FEE.to_string(),
            },
            "reveal_account": false,
        });
        Ok(json!({
            "account": account,
            "call": call,
            "amount": amount.to_string(),
            "caller": signer,
            "caller_hex": hex::encode(caller),
            "schedule_address": hex::encode(address),
            "schedule_address_base58": s,
            "as_of": now,
            "token": hex::encode(token_id),
            "token_program": token_program.map(hex::encode),
            "is_token": is_token,
        }))
    }
}

impl NamesBackend {
    /// The `propose_call` that creates one native-LEZ or token schedule from `params.creator`
    /// (the account the person must choose), matching the CLI's actor layout (`sdk/src/lez.rs`):
    /// - Native LEZ: creator's LEZ, schedule state and LEZ (from its seed), and the network clock.
    /// - Token: creator's token holding, token definition, (if sponsored) creator's LEZ, schedule
    ///   state, schedule's token holding, (if sponsored) schedule's LEZ float, and the clock;
    ///   with the token program as the second program.
    ///
    /// `nonce` picks the schedule's address. Checked here first with the network's time, holding
    /// and sponsor LEZ balance, as the program will.
    pub fn create_call(
        &self,
        params: vesting_core::CreateParams,
        nonce: [u8; 32],
        sponsor: Option<Sponsor>,
        known_token_name: Option<&str>,
    ) -> Result<Value, String> {
        let is_token = params.token != [0u8; 32];
        if !is_token {
            if sponsor.is_some() {
                return Err("a claim fee float (sponsor) is for token schedules only".into());
            }
            let now = self.try_now().map_err(|e| e.to_string())?;
            vesting_core::create(params.clone(), now).map_err(|e| e.message())?;
            let creator = lee(params.creator);
            let program = lee(self.program);
            let seed = schedule_seed(&creator, &nonce);
            let pda = lee_core::account::AccountId::for_public_pda(&program, &seed);
            let address = pda.into_value();
            if self
                .state_of(&address)
                .map_err(|e| e.to_string())?
                .is_some()
            {
                return Err("a schedule with this nonce exists already; ask again".into());
            }
            let schedule = NewSchedule {
                nonce,
                beneficiary: lee(params.beneficiary),
                asset: Asset::Native,
                total: params.total,
                kind: params.kind,
                cancelable: params.cancelable,
                transferable: params.transferable,
                cancel_authority: params.cancel_authority.map(lee),
                milestone_authority: params.milestone_authority.map(lee),
                sponsor: None,
            };
            let message = borsh::to_vec(&Instruction::Create {
                schedules: vec![schedule],
            })
            .map_err(|e| e.to_string())?;
            let prog_b58 = base58(&self.program);
            let (s, seed_hex) = (base58(&address), hex::encode(seed.as_ref()));
            let accounts = json!([
                { "account": "signer", "balance": true },
                { "account": s, "seed": seed_hex },
                { "account": s, "seed": seed_hex, "balance": true },
                clock_entry(),
            ]);
            return Ok(json!({
                "program": prog_b58,
                "programs": [prog_b58],
                "accounts_json": accounts.to_string(),
                "instruction_hex": hex::encode(message),
                "amount": params.total.to_string(),
                "caller": format!("Public/{}", base58(&params.creator)),
                "caller_hex": hex::encode(params.creator),
                "schedule_address": s,
                "schedule_address_hex": hex::encode(address),
                "is_token": false,
                "token": hex::encode(params.token),
                "token_base58": Value::Null,
                "token_name": Value::Null,
                "token_program": Value::Null,
                "sponsor_deposit": Value::Null,
                "sponsor_per_claim": Value::Null,
            }));
        }

        let tok_prog = self.token_program.ok_or(
            "this network names no token program: set one in Settings before creating a token schedule",
        )?;
        if let Some(sp) = sponsor {
            if sp.deposit == 0 || sp.per_claim == 0 {
                return Err(
                    "both sponsor deposit and per-claim amount must be greater than 0".into(),
                );
            }
            if sp.per_claim > sp.deposit {
                return Err("sponsor per-claim amount cannot exceed the sponsor deposit".into());
            }
            let known_lez = self
                .accounts
                .iter()
                .find(|a| !a.private && a.id == params.creator)
                .and_then(|a| a.balance);
            let lez_balance = match known_lez {
                Some(bal) => bal,
                None => self.native_balance_of(&params.creator)?,
            };
            if lez_balance < sp.deposit {
                return Err(format!(
                    "sponsoring claim fees needs {}, and the paying account holds {}: add LEZ to the paying account first",
                    crate::display::amount(sp.deposit),
                    crate::display::amount(lez_balance),
                ));
            }
        }
        let holding = self
            .token_holding_of(&params.creator)?
            .ok_or("the paying account holds no holding of this token")?;
        if *holding.definition_id.value() != params.token {
            return Err(format!(
                "the paying account holds a different token ({}), not {}",
                base58(holding.definition_id.value()),
                base58(&params.token),
            ));
        }
        if holding.balance < params.total {
            return Err(format!(
                "this schedule needs {}, and the paying account holds {}: lower the amount or add more tokens first",
                crate::display::amount_of_named(params.total, &params.token, known_token_name),
                crate::display::amount_of_named(holding.balance, &params.token, known_token_name),
            ));
        }
        let now = self.try_now().map_err(|e| e.to_string())?;
        vesting_core::create(params.clone(), now).map_err(|e| e.message())?;
        let creator = lee(params.creator);
        let program = lee(self.program);
        let seed = schedule_seed(&creator, &nonce);
        let address = lee_core::account::AccountId::for_public_pda(&program, &seed).into_value();
        if self
            .state_of(&address)
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Err("a schedule with this nonce exists already; ask again".into());
        }
        let token_name = match known_token_name.and_then(crate::display::clean_token_name) {
            Some(name) => Some(name),
            None => self
                .token_definition_of(&params.token)
                .ok()
                .flatten()
                .and_then(|d| crate::display::clean_token_name(&d.name)),
        };
        let schedule = NewSchedule {
            nonce,
            beneficiary: lee(params.beneficiary),
            asset: Asset::Token {
                program: lee(tok_prog),
                definition: lee(params.token),
            },
            total: params.total,
            kind: params.kind,
            cancelable: params.cancelable,
            transferable: params.transferable,
            cancel_authority: params.cancel_authority.map(lee),
            milestone_authority: params.milestone_authority.map(lee),
            sponsor,
        };
        let message = borsh::to_vec(&Instruction::Create {
            schedules: vec![schedule],
        })
        .map_err(|e| e.to_string())?;
        let prog_b58 = base58(&self.program);
        let tok_prog_b58 = base58(&tok_prog);
        let def_b58 = base58(&params.token);
        let (s, seed_hex) = (base58(&address), hex::encode(seed.as_ref()));
        let mut programs = vec![prog_b58.clone()];
        if tok_prog != self.program {
            programs.push(tok_prog_b58.clone());
        }
        // Exact actor order of sdk/src/lez.rs::send_create (root actor (creator, vesting) is
        // prepended by Names Wallet's propose_call).
        let mut accounts = vec![
            json!({ "account": "signer", "program": tok_prog_b58 }),
            json!({ "account": def_b58, "program": tok_prog_b58 }),
        ];
        if sponsor.is_some() {
            accounts.push(json!({ "account": "signer", "balance": true }));
        }
        accounts.push(json!({ "account": s, "seed": seed_hex }));
        accounts.push(json!({ "account": s, "seed": seed_hex, "program": tok_prog_b58 }));
        if sponsor.is_some() {
            accounts.push(json!({ "account": s, "seed": seed_hex, "balance": true }));
        }
        accounts.push(clock_entry());
        Ok(json!({
            "program": prog_b58,
            "programs": programs,
            "accounts_json": Value::Array(accounts).to_string(),
            "instruction_hex": hex::encode(message),
            "amount": params.total.to_string(),
            "caller": format!("Public/{}", base58(&params.creator)),
            "caller_hex": hex::encode(params.creator),
            "schedule_address": s,
            "schedule_address_hex": hex::encode(address),
            "is_token": true,
            "token": hex::encode(params.token),
            "token_base58": def_b58,
            "token_name": token_name,
            "token_program": tok_prog_b58,
            "sponsor_deposit": sponsor.map(|sp| sp.deposit.to_string()),
            "sponsor_per_claim": sponsor.map(|sp| sp.per_claim.to_string()),
        }))
    }

    /// The `propose_call` for `op` on native-LEZ schedule `id` by `caller` (the account the
    /// person must choose), checked first at the network's time as the program will run it. The
    /// schedule's data and LEZ, the creator's LEZ for a cancel's refund, and the clock.
    pub fn op_call(
        &self,
        id: ScheduleId,
        caller: AccountId,
        op: &NamesOp,
    ) -> Result<Value, String> {
        let address = self.address(id).map_err(|e| e.to_string())?;
        let state = self
            .state_of(&address)
            .map_err(|e| e.to_string())?
            .ok_or("this schedule isn't on the network")?;
        if !matches!(state.asset, Asset::Native) {
            return Err(NO_TOKENS.into());
        }
        if state.pending.is_some() {
            return Err("this schedule is still being changed; try again in a moment".into());
        }
        let schedule = state
            .schedule
            .ok_or("this schedule is still being created; try again in a moment")?;
        let now = self.try_now().map_err(|e| e.to_string())?;
        let schedule_id = lee(address);
        let s = base58(&address);
        let mut accounts = vec![json!(s), json!({ "account": s, "balance": true })];
        let mut amount = 0u128;
        let instruction = match op {
            NamesOp::Cancel => {
                let (_, refund, _) =
                    vesting_core::cancel(&schedule, caller, now).map_err(|e| e.message())?;
                amount = refund;
                // The refund goes to the creator: the chosen account's LEZ when it is the creator.
                accounts.push(if schedule.creator == caller {
                    json!({ "account": "signer", "balance": true })
                } else {
                    json!({ "account": base58(&schedule.creator), "balance": true })
                });
                Instruction::Cancel {
                    schedule: schedule_id,
                }
            }
            NamesOp::MakeIrrevocable => {
                vesting_core::make_irrevocable(&schedule, caller, now).map_err(|e| e.message())?;
                Instruction::MakeIrrevocable {
                    schedule: schedule_id,
                }
            }
            NamesOp::SignalMilestone(index) => {
                let (_, unlocked, _) =
                    vesting_core::signal_milestone(&schedule, caller, *index as usize, now)
                        .map_err(|e| e.message())?;
                amount = unlocked;
                Instruction::SignalMilestone {
                    schedule: schedule_id,
                    index: *index,
                }
            }
            NamesOp::TransferBeneficiary(to) => {
                vesting_core::transfer_beneficiary(&schedule, caller, *to, now)
                    .map_err(|e| e.message())?;
                Instruction::TransferBeneficiary {
                    schedule: schedule_id,
                    new_beneficiary: lee(*to),
                }
            }
        };
        accounts.push(clock_entry());
        let message = borsh::to_vec(&instruction).map_err(|e| e.to_string())?;
        Ok(json!({
            "program": base58(&self.program),
            "accounts_json": Value::Array(accounts).to_string(),
            "instruction_hex": hex::encode(message),
            "amount": amount.to_string(),
            "caller": format!("Public/{}", base58(&caller)),
            "caller_hex": hex::encode(caller),
            "schedule_address": s,
        }))
    }
}

impl Backend for NamesBackend {
    /// The network's clock (the last block's timestamp), failing explicitly on RPC/decode error.
    fn try_now(&self) -> Result<Timestamp, BackendError> {
        let clock_account = clock::CLOCK_PROGRAM_ACCOUNT_ID.into_value();
        let clock_program = clock::clock_account_id().into_value();
        let bytes = self
            .rpc
            .get_actor_state(&base58(&clock_account), &base58(&clock_program))
            .map_err(|e| BackendError::Io(format!("could not read the network's clock: {e}")))?;
        let (_, timestamp): (u64, u64) = borsh::from_slice(&bytes).map_err(|e| {
            BackendError::Decode(format!("could not read the network's clock: {e}"))
        })?;
        if timestamp == 0 {
            return Err(BackendError::Io(
                "could not read the network's clock".into(),
            ));
        }
        Ok(timestamp)
    }

    /// The network's clock (the last block's timestamp); 0 when it can't be read.
    fn now(&self) -> Timestamp {
        self.try_now().unwrap_or_default()
    }

    fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
        let address = self.address(id)?;
        self.state_of(&address)?
            .ok_or(BackendError::NotFound(id))?
            .schedule
            .ok_or_else(|| BackendError::Decode("schedule is being created".into()))
    }

    fn store(&mut self, _id: ScheduleId, _state: &Schedule) -> Result<(), BackendError> {
        Err(io(NOT_YET))
    }

    fn next_id(&mut self) -> ScheduleId {
        let id = self.map.next;
        self.map.next += 1;
        id
    }

    fn list(&self) -> Vec<(ScheduleId, Schedule)> {
        self.map
            .ids
            .keys()
            .filter_map(|id| self.load(*id).ok().map(|state| (*id, state)))
            .collect()
    }

    fn submit(&mut self, _event: &Event) -> Result<(), BackendError> {
        Err(io(NOT_YET))
    }

    fn submit_batch(
        &mut self,
        _items: &[(ScheduleId, Schedule, Event)],
    ) -> Result<(), BackendError> {
        Err(io(NOT_YET))
    }
}

impl ModuleBackend for NamesBackend {
    fn accounts(&self) -> Result<Vec<WalletAccount>, String> {
        Ok(self.accounts.clone())
    }

    fn import_account(&mut self, account: AccountId) -> Result<ScheduleId, String> {
        let hex = hex::encode(account);
        if let Some((id, _)) = self.map.ids.iter().find(|(_, known)| **known == hex) {
            return Ok(*id);
        }
        match self.state_of(&account).map_err(|e| e.to_string())? {
            Some(state) if state.schedule.is_some() => {}
            _ => {
                return Err(format!(
                    "{} is not a schedule of this Vest program",
                    base58(&account)
                ))
            }
        }
        let id = self.next_id();
        self.map.ids.insert(id, hex);
        self.persist().map_err(|e| e.to_string())?;
        Ok(id)
    }

    fn schedule_address(&self, id: ScheduleId) -> Option<AccountId> {
        self.address(id).ok()
    }

    fn schedule_id(&self, account: &AccountId) -> Option<ScheduleId> {
        let hex = hex::encode(account);
        self.map
            .ids
            .iter()
            .find(|(_, known)| **known == hex)
            .map(|(id, _)| *id)
    }

    fn knows(&self, account: &AccountId) -> bool {
        self.schedule_id(account).is_some()
    }
}
