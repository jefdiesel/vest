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
//! program plus the token program).
//!
//! Names Wallet 0.21 (`call_reaches_tokens`) takes accounts of the network's canonical token
//! program in `propose_call`, in one shape: `{"account": "signer" | <id>, "program": <token
//! program>, "seed"?}`. So token schedules are also created, claimed publicly (`claim_call`) and
//! managed (`op_call`) through `propose_call`, with the CLI's accounts in the CLI's order; a
//! public token claim to an account with no holding of that token first offers the holding
//! set-up (`holding_setup_call`, the CLI's `token-init`).

use crate::backend::{ModuleBackend, WalletAccount};
use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use vesting_core::{AccountId, Event, Schedule, ScheduleKind, Timestamp};
use vesting_program::{
    clock, config_address, schedule_seed, Asset, ConfigState, Instruction, NewSchedule,
    ScheduleState, Sponsor, CONFIG_STATE_TAG, CONFIG_VERSION,
};
use vesting_sdk::names::{base58, RpcClient};
use vesting_sdk::{Backend, BackendError, FeeEstimate, FeePayer, ScheduleId};

/// What the module's direct writes answer with Names Wallet as the signer: those go through
/// Names Wallet as `propose_call`s (`create_call`, `claim_call`, `cancel_call`, ...), which the
/// person approves in the Names app.
pub const NOT_YET: &str = "With Names Wallet, Vest asks Names to sign each change: approve it in the Names app (create_call, claim_call, cancel_call, irrevocable_call, signal_call, transfer_call). To sign here instead, use a wallet folder (Settings, Advanced).";

/// `token_core::Message::InitializeHolding`'s Borsh tag: variant 1 of the canonical token
/// program's append-only `Message` (`vendor/lez-programs-token/core/src/lib.rs`).
pub const INITIALIZE_HOLDING_TAG: u8 = 1;

/// `borsh(token_core::Message::InitializeHolding { definition })`: the tag, then the definition's
/// 32 bytes (what `sdk/src/lez.rs` `token_init` sends).
pub fn initialize_holding_message(definition: &AccountId) -> Vec<u8> {
    let mut message = vec![INITIALIZE_HOLDING_TAG];
    message.extend_from_slice(definition);
    message
}

/// The Names Wallet `propose_call` arguments that set up the chosen account's empty holding of
/// `definition` (the CLI's `token-init`): sent to the token program itself, the definition its
/// only other account. Names Wallet 0.21 takes this one call with the token program as the root.
pub fn holding_setup_call(token_program: &AccountId, definition: &AccountId) -> Value {
    json!({
        "program": base58(token_program),
        "accounts_json": json!([base58(definition)]).to_string(),
        "instruction_hex": hex::encode(initialize_holding_message(definition)),
    })
}

/// The Names Wallet `propose_call` arguments that create the fixed token account (ATA PDA) for
/// `(owner, definition)` under `token_program` via `ata_program` (`ata_core::Message::Create`).
/// Uses the same `call_reaches_tokens` PDA shape (`{account, seed, program}`) that `create_call`
/// uses for schedule holdings.
pub fn ata_create_call(
    ata_program: &AccountId,
    token_program: &AccountId,
    owner: &AccountId,
    definition: &AccountId,
) -> Value {
    let (ata, seed) =
        vesting_sdk::lez::derive_token_account(*ata_program, *token_program, *owner, *definition);
    let message = vesting_sdk::lez::encode_ata_create(*token_program, *owner, *definition);
    let tok_prog = base58(token_program);
    let ata_b58 = base58(&ata);
    let accounts = json!([
        {
            "account": ata_b58,
            "seed": hex::encode(seed),
            "program": tok_prog,
        },
        {
            "account": base58(definition),
            "program": tok_prog,
        },
    ]);
    json!({
        "program": base58(ata_program),
        "accounts_json": accounts.to_string(),
        "instruction_hex": hex::encode(message),
        "ata_account": ata_b58,
        "ata_account_hex": hex::encode(ata),
    })
}

/// Exact plain-language message shown when a token or token schedule is not from the network's
/// canonical token program (`docs/CANONICAL-TOKEN-DESIGN.md` §2).
pub const NON_CANONICAL_TOKEN_MSG: &str =
    "Vest only accepts tokens made with the network's token program.";

/// Message shown when `(C, V)` has not been initialized on chain yet (fail closed).
pub const CONFIG_NOT_INITIALIZED_MSG: &str =
    "Vest only accepts tokens made with the network's token program. Token schedules are disabled until this vesting program's config is initialized.";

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

/// One token holding of a public account (ordinary or fixed ATA), with its definition's name when readable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountTokenHolding {
    pub account: AccountId,
    pub definition: AccountId,
    pub name: Option<String>,
    pub balance: u128,
    pub total_supply: Option<u128>,
    /// True when this holding sits at the deterministic fixed ATA address for `(owner, definition)`
    /// rather than directly on an ordinary public account.
    pub is_ata: bool,
    /// For fixed ATA holdings (`is_ata == true`), the public owner account the ATA belongs to.
    pub owner: Option<AccountId>,
}

/// Raw actor state bytes for `(account, program)` via `rpc`, returning empty bytes when none.
pub fn actor_state_rpc(
    rpc: &RpcClient,
    account: &AccountId,
    program: &AccountId,
) -> Result<Vec<u8>, BackendError> {
    match rpc.get_actor_state(&base58(account), &base58(program)) {
        Ok(bytes) => Ok(bytes),
        // An account with nothing for this program.
        Err(error) if error.to_string().contains("no state for the program") => Ok(Vec::new()),
        Err(error) => Err(io(error)),
    }
}

/// Native LEZ balance of `account`, read directly from the chain's native token actor via `rpc`
/// (zero wallet syncs).
pub fn native_balance_rpc(rpc: &RpcClient, account: &AccountId) -> Result<u128, String> {
    let native_prog = lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID.into_value();
    let bytes = actor_state_rpc(rpc, account, &native_prog).map_err(|e| e.to_string())?;
    lee_core::native_token::decode_balance(&bytes)
        .map_err(|e| format!("could not read native LEZ balance: {e}"))
}

/// On-chain account nonce for `account_b58`, read directly via `getAccountView` on the native
/// token program. Returns `Some(0)` when the account has no view yet, `None` on RPC error.
pub fn account_nonce_rpc(rpc: &RpcClient, account_b58: &str) -> Option<u64> {
    let native_prog = base58(&lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID.into_value());
    let value = rpc.get_account_view(account_b58, &native_prog).ok()?;
    if value.is_null() {
        return Some(0);
    }
    value
        .get("data")
        .and_then(|d| d.get("nonce"))
        .or_else(|| value.get("nonce"))
        .and_then(Value::as_u64)
}

/// Read the vesting program's write-once config PDA `(C, V)` directly via `rpc`.
pub fn read_on_chain_config_rpc(
    rpc: &RpcClient,
    program: &[u8; 32],
) -> Result<Option<ConfigState>, String> {
    let cfg_addr = config_address(&lee(*program)).into_value();
    let bytes = actor_state_rpc(rpc, &cfg_addr, program).map_err(|e| e.to_string())?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let cfg: ConfigState =
        borsh::from_slice(&bytes).map_err(|e| format!("could not decode vesting config: {e}"))?;
    if cfg.tag != CONFIG_STATE_TAG || cfg.version != CONFIG_VERSION {
        return Err(format!(
            "unexpected vesting config (tag={}, version={})",
            cfg.tag, cfg.version
        ));
    }
    Ok(Some(cfg))
}

/// Return the canonical token program pinned in `(C, V)` via `rpc`, cross-checked against
/// `configured` when set. Fails closed when `(C, V)` is uninitialized or disagrees.
pub fn canonical_token_program_rpc(
    rpc: &RpcClient,
    program: &[u8; 32],
    configured: Option<[u8; 32]>,
) -> Result<[u8; 32], String> {
    let cfg = read_on_chain_config_rpc(rpc, program)?
        .ok_or_else(|| CONFIG_NOT_INITIALIZED_MSG.to_string())?;
    let on_chain = cfg.token_program.into_value();
    if let Some(configured) = configured {
        if configured != on_chain {
            return Err(format!(
                "{NON_CANONICAL_TOKEN_MSG} (on-chain config is {}, network profile is {})",
                base58(&on_chain),
                base58(&configured)
            ));
        }
    }
    Ok(on_chain)
}

/// The token program's state on `account` (a definition or a holding) via `rpc`, or `None`.
pub fn token_state_rpc(
    rpc: &RpcClient,
    account: &AccountId,
    token_program: &AccountId,
) -> Result<Option<TokenState>, BackendError> {
    let bytes = actor_state_rpc(rpc, account, token_program)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    borsh::from_slice(&bytes)
        .map(Some)
        .map_err(|e| BackendError::Decode(format!("not a token state: {e}")))
}

/// The token definition at `definition` under `token_program` via `rpc`, if any.
pub fn token_definition_rpc(
    rpc: &RpcClient,
    token_program: &AccountId,
    definition: &AccountId,
) -> Result<Option<TokenDefinition>, String> {
    match token_state_rpc(rpc, definition, token_program).map_err(|e| e.to_string())? {
        Some(TokenState::Definition(def)) => Ok(Some(def)),
        _ => Ok(None),
    }
}

/// Maximum `getAccountView` requests combined into a single JSON-RPC batch call when reading
/// ordinary or fixed (ATA) token holdings.
pub const TOKEN_VIEW_BATCH_SIZE: usize = 10;

/// Batch-read `token_state_rpc` for `accounts` under `token_program`, combining up to
/// [`TOKEN_VIEW_BATCH_SIZE`] `getAccountView` calls per JSON-RPC batch when the endpoint supports
/// batching, and falling back cleanly to single reads when batches are unsupported/rejected.
pub(crate) fn token_states_batch_rpc(
    rpc: &RpcClient,
    accounts: &[AccountId],
    token_program: &AccountId,
) -> Result<Vec<Option<TokenState>>, BackendError> {
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    let tp_b58 = base58(token_program);
    let mut out = Vec::with_capacity(accounts.len());
    let mut batch_ok = accounts.len() > 1;
    for chunk in accounts.chunks(TOKEN_VIEW_BATCH_SIZE) {
        if batch_ok && chunk.len() > 1 {
            let params: Vec<Value> = chunk
                .iter()
                .map(|a| json!([{ "account_id": base58(a), "program_account_id": tp_b58 }]))
                .collect();
            match rpc.try_batch("getAccountView", &params) {
                Ok(values) if values.len() == chunk.len() => {
                    for value in &values {
                        let bytes =
                            match vesting_sdk::names::decode_actor_state_value(value, &tp_b58) {
                                Ok(b) => b,
                                Err(e) if e.to_string().contains("no state for the program") => {
                                    Vec::new()
                                }
                                Err(e) => return Err(io(e)),
                            };
                        if bytes.is_empty() {
                            out.push(None);
                        } else {
                            out.push(borsh::from_slice::<TokenState>(&bytes).map(Some).map_err(
                                |e| BackendError::Decode(format!("not a token state: {e}")),
                            )?);
                        }
                    }
                    continue;
                }
                Ok(_)
                | Err(
                    vesting_sdk::names::RpcError::BatchUnsupported
                    | vesting_sdk::names::RpcError::BatchRejected,
                ) => {
                    batch_ok = false;
                }
                Err(e) => return Err(io(e)),
            }
        }
        for acct in chunk {
            out.push(token_state_rpc(rpc, acct, token_program)?);
        }
    }
    Ok(out)
}

/// Token holdings of every public account in `accounts` under the canonical token program via `rpc`.
pub fn token_holdings_rpc(
    rpc: &RpcClient,
    program: &[u8; 32],
    token_program: Option<[u8; 32]>,
    accounts: &[WalletAccount],
) -> Result<Vec<AccountTokenHolding>, String> {
    let Some(tp) = token_program else {
        return Ok(Vec::new());
    };
    let _canonical = canonical_token_program_rpc(rpc, program, token_program)?;
    let pub_accounts: Vec<AccountId> = accounts
        .iter()
        .filter(|a| !a.private)
        .map(|a| a.id)
        .collect();
    let states = token_states_batch_rpc(rpc, &pub_accounts, &tp).map_err(|e| e.to_string())?;
    let mut defs: BTreeMap<AccountId, Option<TokenDefinition>> = BTreeMap::new();
    let mut out = Vec::new();
    for (account_id, state) in pub_accounts.into_iter().zip(states.into_iter()) {
        let holding = match state {
            Some(TokenState::Holding(holding)) => holding,
            _ => continue,
        };
        let definition = *holding.definition_id.value();
        let def = if let Some(cached) = defs.get(&definition) {
            cached.clone()
        } else {
            let fetched = token_definition_rpc(rpc, &tp, &definition).ok().flatten();
            defs.insert(definition, fetched.clone());
            fetched
        };
        let name = def
            .as_ref()
            .and_then(|d| crate::display::clean_token_name(&d.name));
        out.push(AccountTokenHolding {
            account: account_id,
            definition,
            name,
            balance: holding.balance,
            total_supply: def.as_ref().map(|d| d.total_supply),
            is_ata: false,
            owner: None,
        });
    }
    Ok(out)
}

/// Resolve `token_account_for(owner, definition)` over JSON-RPC via the single SDK rule:
/// (a) `owner` itself if it holds `definition`,
/// (b) the fixed ATA account under `ata_program` if it exists on chain,
/// (c) any other ordinary wallet account in `other_accounts` holding `definition`,
/// (d) else the fixed ATA account with `exists = false`.
pub fn token_account_for_rpc(
    rpc: &RpcClient,
    ata_program: Option<&AccountId>,
    token_program: &AccountId,
    owner: &AccountId,
    definition: &AccountId,
) -> Result<Option<vesting_sdk::TokenAccount>, String> {
    let owner_holding =
        match token_state_rpc(rpc, owner, token_program).map_err(|e| e.to_string())? {
            Some(TokenState::Holding(h)) => Some((*h.definition_id.value(), h.balance)),
            _ => None,
        };
    let Some(ata_prog) = ata_program else {
        return Ok(owner_holding.and_then(|(def, bal)| {
            (def == *definition).then_some(vesting_sdk::TokenAccount {
                account: *owner,
                exists: true,
                balance: bal,
                is_ata: false,
            })
        }));
    };
    let (ata, _seed) =
        vesting_sdk::lez::derive_token_account(*ata_prog, *token_program, *owner, *definition);
    if owner_holding.is_some_and(|(def, _)| def == *definition) {
        return Ok(Some(vesting_sdk::resolve_token_account(
            *owner,
            *definition,
            owner_holding,
            ata,
            None,
            &[],
        )));
    }
    let ata_holding = match token_state_rpc(rpc, &ata, token_program).map_err(|e| e.to_string())? {
        Some(TokenState::Holding(h)) => Some((*h.definition_id.value(), h.balance)),
        _ => None,
    };
    Ok(Some(vesting_sdk::resolve_token_account(
        *owner,
        *definition,
        owner_holding,
        ata,
        ata_holding,
        &[],
    )))
}

/// Read existing fixed ATA holdings for each `(owner, definition)` pair under `(ata_program,
/// token_program)`. Only ATAs that actually exist on chain are returned (`is_ata: true`).
/// Uses JSON-RPC batching when supported so checking multiple owners × tokens stays fast.
pub fn ata_holdings_rpc(
    rpc: &RpcClient,
    ata_program: &AccountId,
    token_program: &AccountId,
    owners: &[AccountId],
    definitions: &[AccountId],
) -> Result<Vec<AccountTokenHolding>, String> {
    let mut defs: BTreeMap<AccountId, Option<TokenDefinition>> = BTreeMap::new();
    let mut out = Vec::new();
    let mut candidates: Vec<(AccountId, AccountId, AccountId)> = Vec::new();
    let mut seen_atas: Vec<AccountId> = Vec::new();
    for owner in owners {
        for definition in definitions {
            let (ata, _seed) = vesting_sdk::lez::derive_token_account(
                *ata_program,
                *token_program,
                *owner,
                *definition,
            );
            if seen_atas.contains(&ata) {
                continue;
            }
            seen_atas.push(ata);
            candidates.push((ata, *owner, *definition));
        }
    }
    if candidates.is_empty() {
        return Ok(out);
    }
    let ata_ids: Vec<AccountId> = candidates.iter().map(|(ata, _, _)| *ata).collect();
    let states = match token_states_batch_rpc(rpc, &ata_ids, token_program) {
        Ok(states) => states,
        Err(_) => ata_ids
            .iter()
            .map(|ata| token_state_rpc(rpc, ata, token_program).ok().flatten())
            .collect(),
    };
    for ((ata, owner, definition), state) in candidates.into_iter().zip(states.into_iter()) {
        let holding = match state {
            Some(TokenState::Holding(h)) if *h.definition_id.value() == definition => h,
            _ => continue,
        };
        let def = if let Some(cached) = defs.get(&definition) {
            cached.clone()
        } else {
            let fetched = token_definition_rpc(rpc, token_program, &definition)
                .ok()
                .flatten();
            defs.insert(definition, fetched.clone());
            fetched
        };
        let name = def
            .as_ref()
            .and_then(|d| crate::display::clean_token_name(&d.name));
        out.push(AccountTokenHolding {
            account: ata,
            definition,
            name,
            balance: holding.balance,
            total_supply: def.as_ref().map(|d| d.total_supply),
            is_ata: true,
            owner: Some(owner),
        });
    }
    Ok(out)
}

/// Read the chain's clock (last block timestamp) directly via `rpc`, without opening a wallet.
#[allow(dead_code)]
pub fn clock_rpc(rpc: &RpcClient) -> Result<Timestamp, String> {
    let clock_account = clock::CLOCK_PROGRAM_ACCOUNT_ID.into_value();
    let clock_program = clock::clock_account_id().into_value();
    let bytes = rpc
        .get_actor_state(&base58(&clock_account), &base58(&clock_program))
        .map_err(|e| format!("could not read the chain's clock: {e}"))?;
    let (_, timestamp): (u64, u64) =
        borsh::from_slice(&bytes).map_err(|e| format!("could not read the chain's clock: {e}"))?;
    if timestamp == 0 {
        return Err("could not read the chain's clock".into());
    }
    Ok(timestamp)
}

/// Read `(local_id, account)` pairs from an id map JSON file on disk (0 RPCs).
#[allow(dead_code)]
pub fn load_id_map_entries(map_path: &Path) -> Vec<(ScheduleId, AccountId)> {
    let map: IdMap = match std::fs::read(map_path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => return Vec::new(),
    };
    map.ids
        .iter()
        .filter_map(|(&id, hex_addr)| {
            let addr: AccountId = hex::decode(hex_addr).ok()?.try_into().ok()?;
            Some((id, addr))
        })
        .collect()
}

/// List known schedules from `map_path` directly via `rpc`, without opening a wallet.
/// Used while a background wallet job owns `storage.json` so `list()` keeps working.
/// Uses JSON-RPC batching when the endpoint supports it.
#[allow(dead_code, clippy::type_complexity)]
pub fn list_checked_rpc(
    rpc: &RpcClient,
    program: &[u8; 32],
    token_program: Option<[u8; 32]>,
    map_path: &Path,
) -> (
    Vec<(ScheduleId, Schedule, Option<AccountId>, Option<u64>)>,
    Vec<Value>,
) {
    let entries = load_id_map_entries(map_path);
    let mut valid = Vec::new();
    let mut hidden = Vec::new();
    let mut cached_canonical: Option<Result<[u8; 32], String>> = None;
    let mut batch_ok = entries.len() > 1;
    for chunk in entries.chunks(10) {
        let states: Vec<Option<ScheduleState>> = if batch_ok && chunk.len() > 1 {
            let ids: Vec<AccountId> = chunk.iter().map(|(_, a)| *a).collect();
            match crate::discover::try_read_states_batch(rpc, &ids, program) {
                Ok(Some(views)) if views.len() == chunk.len() => views,
                _ => {
                    batch_ok = false;
                    chunk
                        .iter()
                        .map(|(_, a)| {
                            actor_state_rpc(rpc, a, program)
                                .ok()
                                .filter(|b| !b.is_empty())
                                .and_then(|b| borsh::from_slice::<ScheduleState>(&b).ok())
                        })
                        .collect()
                }
            }
        } else {
            chunk
                .iter()
                .map(|(_, a)| {
                    actor_state_rpc(rpc, a, program)
                        .ok()
                        .filter(|b| !b.is_empty())
                        .and_then(|b| borsh::from_slice::<ScheduleState>(&b).ok())
                })
                .collect()
        };
        for (&(id, address), state) in chunk.iter().zip(states.into_iter()) {
            let Some(state) = state else {
                continue;
            };
            let chain_id = crate::discover::chain_id_from_nonce(&state.nonce);
            let Some(schedule) = state.schedule else {
                continue;
            };
            if let Asset::Token {
                program: tok_prog, ..
            } = state.asset
            {
                let canonical_res = cached_canonical.get_or_insert_with(|| {
                    canonical_token_program_rpc(rpc, program, token_program)
                });
                let reason = match canonical_res {
                    Ok(canonical) if *tok_prog.value() == *canonical => None,
                    Ok(_) => Some(NON_CANONICAL_TOKEN_MSG.to_string()),
                    Err(err) => Some(err.clone()),
                };
                if let Some(reason) = reason {
                    hidden.push(json!({
                        "id": id,
                        "chain_id": chain_id,
                        "address": hex::encode(address),
                        "address_base58": base58(&address),
                        "token_program": base58(tok_prog.value()),
                        "reason": reason,
                    }));
                    continue;
                }
            }
            valid.push((id, schedule, Some(address), chain_id));
        }
    }
    (valid, hidden)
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
    ata_program: Option<[u8; 32]>,
    /// Cached canonical token program read once from the write-once config PDA `(C, V)`.
    /// Only an initialized value is cached; uninitialized config always re-checks and fails closed.
    canonical_token_cache: std::sync::Mutex<Option<[u8; 32]>>,
    /// Cached on-chain schedule id decoded from `ScheduleState.nonce[24..32]` per local id.
    chain_id_cache: std::sync::Mutex<BTreeMap<ScheduleId, Option<u64>>>,
    map_path: PathBuf,
    map: IdMap,
    accounts: Vec<WalletAccount>,
    /// Caller set by `Backend::set_caller` before `estimate_fee` (the paying account).
    caller: Option<AccountId>,
}

/// Extract `(base_fee_exec, base_fee_stor)` from a LEZ `getFeeState` RPC reply.
pub(crate) fn parse_fee_state(value: &Value) -> Result<(u128, u128), String> {
    let root = value
        .get("fee_state")
        .or_else(|| value.get("base_fees"))
        .unwrap_or(value);
    let pick = |keys: &[&str]| -> Option<u128> {
        for key in keys {
            if let Some(v) = root.get(*key) {
                match v {
                    Value::Number(n) => {
                        if let Some(u) = n.as_u64() {
                            return Some(u128::from(u));
                        }
                    }
                    Value::String(s) => {
                        if let Ok(u) = s.trim().parse::<u128>() {
                            return Some(u);
                        }
                    }
                    _ => {}
                }
            }
        }
        None
    };
    let exec = pick(&[
        "base_fee_exec",
        "exec_base_fee",
        "execution_base_fee",
        "exec",
    ])
    .ok_or_else(|| "getFeeState answer has no execution base fee".to_string())?;
    let stor = pick(&["base_fee_stor", "stor_base_fee", "storage_base_fee", "stor"])
        .ok_or_else(|| "getFeeState answer has no storage base fee".to_string())?;
    Ok((exec, stor))
}

/// Estimate `(fee_at_head, reserve_at_head)` for a public `ClaimAsOf` on LEZ v0.4.1 using the
/// chain's head base fees and the measured cycle/wire profile (25% declared-gas headroom).
pub(crate) fn estimate_public_claim_fee(
    asset: &Asset,
    has_float: bool,
    is_milestone: bool,
    base_fee_exec: u128,
    base_fee_stor: u128,
) -> (u128, u128) {
    let (cycles, wire_bytes): (u128, u128) = match asset {
        Asset::Native => {
            let c = if is_milestone { 57_417 } else { 58_462 };
            (c, 709)
        }
        Asset::Token { .. } => {
            // Post-V-06 fix (2026-12-16, image 7c29037c): public token claims read the recipient's
            // holding via `ReadState` before transferring.
            // - Base (no float): pre-fix `docs/COSTS.md` testnet max on `Ag79c…`/`FWX7CE…`
            //   (107,287 cycles, "Claim to a public account, token (to the claimant's own holding)")
            //   + worst-case V-06 delta (+46,551 cycles, clock `Claim` 133,801 -> 180,352)
            //   = 153,838 -> rounded up to the next 1,000 = 154_000 cycles.
            // - With fee-sponsor float: adds the `docs/COSTS.md` `Ag79c…` fee-sponsor overhead
            //   (196,744 - 189,164 = +7,580 cycles) -> 161,418 -> rounded up to 162_000 cycles.
            // - Wire bytes: 880 / 950 stay well above the measured 774 (ClaimAsOf) and 839
            //   (clock Claim); V-06 added 0 wire bytes.
            let c = if has_float { 162_000 } else { 154_000 };
            let b = if has_float { 950 } else { 880 };
            (c, b)
        }
    };
    let declared_gas = cycles.saturating_add(cycles.div_ceil(4));
    let stor_cost = wire_bytes.saturating_mul(base_fee_stor);
    let fee = cycles
        .saturating_mul(base_fee_exec)
        .saturating_add(stor_cost);
    let reserve = declared_gas
        .saturating_mul(base_fee_exec)
        .saturating_add(stor_cost);
    (fee, reserve)
}

/// Measured LEZ v0.4.1 testnet base fees (fallback when `getFeeState` is unavailable).
pub(crate) const MEASURED_BASE_FEE_EXEC: u128 = 8;
pub(crate) const MEASURED_BASE_FEE_STOR: u128 = 8;

/// Read `(base_fee_exec, base_fee_stor)` from head `getFeeState`, falling back to measured defaults.
pub(crate) fn head_base_fees_rpc(rpc: &RpcClient) -> (u128, u128) {
    rpc.get_fee_state()
        .ok()
        .and_then(|v| parse_fee_state(&v).ok())
        .unwrap_or((MEASURED_BASE_FEE_EXEC, MEASURED_BASE_FEE_STOR))
}

fn fee_and_reserve(
    cycles: u128,
    wire_bytes: u128,
    base_fee_exec: u128,
    base_fee_stor: u128,
) -> (u128, u128) {
    let declared_gas = cycles.saturating_add(cycles.div_ceil(4));
    let stor_cost = wire_bytes.saturating_mul(base_fee_stor);
    let fee = cycles
        .saturating_mul(base_fee_exec)
        .saturating_add(stor_cost);
    let reserve = declared_gas
        .saturating_mul(base_fee_exec)
        .saturating_add(stor_cost);
    (fee, reserve)
}

/// Estimated `(fee, reserve)` for `token_core::Message::InitializeHolding`.
/// Measured 2026-12-13 on LEZ v0.4.1 testnet at base fee 8: ~336,000 LEZ fee, ~418,000 reserve.
#[allow(dead_code)]
pub(crate) fn estimate_holding_setup_fee(base_fee_exec: u128, base_fee_stor: u128) -> (u128, u128) {
    fee_and_reserve(41_500, 500, base_fee_exec, base_fee_stor)
}

/// Estimated `(fee, reserve)` for `ata_core::Message::Create` (creates the fixed token account
/// PDA and chains to `token_core::Message::InitializeHolding`).
/// In wallet-folder mode, `token_setup_plan` with `simulate: true` runs a live dry run via
/// `LezBackend::estimate_create_token_account_fee` for the exact fee. This head-base-fee estimate
/// (~471,000–472,000 LEZ at base fee 8; observed live charges vary per call, e.g. 471,224 LEZ in
/// round 8 and 471,744 LEZ in round 9) is ONLY an approximate estimate used when no local wallet
/// dry run is available (Names Wallet mode or fallback). Never treat it as an exact constant:
/// callers must keep `fee_simulated: false` so the UI shows "About …" while Names Wallet shows
/// the exact fee before approval.
pub(crate) fn estimate_ata_create_fee(base_fee_exec: u128, base_fee_stor: u128) -> (u128, u128) {
    fee_and_reserve(58_223, 680, base_fee_exec, base_fee_stor)
}

/// Estimated `(fee, reserve)` for a public native LEZ transfer (`native_token::Message::Transfer`).
#[allow(dead_code)]
pub(crate) fn estimate_native_transfer_fee(
    base_fee_exec: u128,
    base_fee_stor: u128,
) -> (u128, u128) {
    fee_and_reserve(15_000, 400, base_fee_exec, base_fee_stor)
}

/// Estimated `(fee, reserve)` for creating one token schedule (`docs/COSTS.md`).
/// Measured 2026-12-13 on current program `Ag79c…` at base fee 8: 189,164 cycles / 1,068 bytes
/// (linear, fee 1,521,856), 191,554 cycles / 1,104 bytes (3 milestones, fee 1,541,264);
/// sponsorship adds ~6,810 cycles and ~162 bytes.
#[allow(dead_code)]
pub(crate) fn estimate_token_create_fee(
    sponsored: bool,
    base_fee_exec: u128,
    base_fee_stor: u128,
) -> (u128, u128) {
    let (cycles, wire_bytes) = if sponsored {
        (198_364, 1_266)
    } else {
        (191_554, 1_104)
    };
    fee_and_reserve(cycles, wire_bytes, base_fee_exec, base_fee_stor)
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
            ata_program: None,
            canonical_token_cache: std::sync::Mutex::new(None),
            chain_id_cache: std::sync::Mutex::new(BTreeMap::new()),
            map_path: map_path.to_path_buf(),
            map,
            accounts,
            caller: None,
        })
    }

    pub fn set_ata_program(&mut self, ata_program: Option<[u8; 32]>) {
        self.ata_program = ata_program;
    }

    #[allow(dead_code)]
    pub fn ata_program(&self) -> Option<[u8; 32]> {
        self.ata_program
    }

    pub fn token_program(&self) -> Option<[u8; 32]> {
        self.token_program
    }

    /// Read the vesting program's write-once config PDA `(C, V)` from the network.
    pub fn read_on_chain_config(&self) -> Result<Option<ConfigState>, String> {
        let cfg_addr = config_address(&lee(self.program)).into_value();
        let bytes = self
            .actor_state(&cfg_addr, &self.program)
            .map_err(|e| e.to_string())?;
        if bytes.is_empty() {
            return Ok(None);
        }
        let cfg: ConfigState = borsh::from_slice(&bytes)
            .map_err(|e| format!("could not decode vesting config: {e}"))?;
        if cfg.tag != CONFIG_STATE_TAG || cfg.version != CONFIG_VERSION {
            return Err(format!(
                "unexpected vesting config (tag={}, version={})",
                cfg.tag, cfg.version
            ));
        }
        Ok(Some(cfg))
    }

    /// Return the canonical token program pinned in `(C, V)`, cross-checked against the network
    /// profile's `token_program` when set. Fails closed when `(C, V)` is uninitialized or disagrees.
    pub fn canonical_token_program(&self) -> Result<[u8; 32], String> {
        if let Ok(guard) = self.canonical_token_cache.lock() {
            if let Some(cached) = *guard {
                if let Some(configured) = self.token_program {
                    if configured != cached {
                        return Err(format!(
                            "{NON_CANONICAL_TOKEN_MSG} (on-chain config is {}, network profile is {})",
                            base58(&cached),
                            base58(&configured)
                        ));
                    }
                }
                return Ok(cached);
            }
        }
        let cfg = self
            .read_on_chain_config()?
            .ok_or_else(|| CONFIG_NOT_INITIALIZED_MSG.to_string())?;
        let on_chain = cfg.token_program.into_value();
        if let Some(configured) = self.token_program {
            if configured != on_chain {
                return Err(format!(
                    "{NON_CANONICAL_TOKEN_MSG} (on-chain config is {}, network profile is {})",
                    base58(&on_chain),
                    base58(&configured)
                ));
            }
        }
        if let Ok(mut guard) = self.canonical_token_cache.lock() {
            *guard = Some(on_chain);
        }
        Ok(on_chain)
    }

    /// Fail closed if `asset` is a token schedule whose token program is not the canonical one.
    /// Native LEZ schedules never touch `(C, V)`.
    pub fn verify_asset(&self, asset: &Asset) -> Result<(), String> {
        match asset {
            Asset::Native => Ok(()),
            Asset::Token { program, .. } => {
                let canonical = self.canonical_token_program()?;
                if *program.value() != canonical {
                    return Err(NON_CANONICAL_TOKEN_MSG.into());
                }
                Ok(())
            }
        }
    }

    /// List known schedules, separating valid schedules from token schedules hidden because their
    /// token program is not canonical or `(C, V)` is uninitialized (never a silent drop).
    /// Uses JSON-RPC batching when the endpoint supports it.
    #[allow(clippy::type_complexity)]
    pub fn list_checked(
        &self,
    ) -> (
        Vec<(ScheduleId, Schedule, Option<AccountId>, Option<u64>)>,
        Vec<Value>,
    ) {
        let entries: Vec<(ScheduleId, AccountId)> = self
            .map
            .ids
            .keys()
            .filter_map(|&id| self.address(id).ok().map(|addr| (id, addr)))
            .collect();
        let mut valid = Vec::new();
        let mut hidden = Vec::new();
        let mut batch_ok = entries.len() > 1;
        for chunk in entries.chunks(10) {
            let states: Vec<Option<ScheduleState>> = if batch_ok && chunk.len() > 1 {
                let ids: Vec<AccountId> = chunk.iter().map(|(_, a)| *a).collect();
                match crate::discover::try_read_states_batch(&self.rpc, &ids, &self.program) {
                    Ok(Some(views)) if views.len() == chunk.len() => views,
                    _ => {
                        batch_ok = false;
                        chunk
                            .iter()
                            .map(|(_, a)| self.state_of(a).ok().flatten())
                            .collect()
                    }
                }
            } else {
                chunk
                    .iter()
                    .map(|(_, a)| self.state_of(a).ok().flatten())
                    .collect()
            };
            for (&(id, address), state) in chunk.iter().zip(states.into_iter()) {
                let Some(state) = state else {
                    continue;
                };
                let chain_id = crate::discover::chain_id_from_nonce(&state.nonce);
                if let Ok(mut cache) = self.chain_id_cache.lock() {
                    cache.insert(id, chain_id);
                }
                let Some(schedule) = state.schedule else {
                    continue;
                };
                if let Asset::Token { program, .. } = state.asset {
                    if let Err(reason) = self.verify_asset(&state.asset) {
                        hidden.push(json!({
                            "id": id,
                            "chain_id": chain_id,
                            "address": hex::encode(address),
                            "address_base58": base58(&address),
                            "token_program": base58(program.value()),
                            "reason": reason,
                        }));
                        continue;
                    }
                }
                valid.push((id, schedule, Some(address), chain_id));
            }
        }
        (valid, hidden)
    }

    pub fn set_accounts(&mut self, accounts: Vec<WalletAccount>) {
        self.accounts = accounts;
    }

    pub fn rpc(&self) -> &RpcClient {
        &self.rpc
    }

    /// Remove any id-map entries whose lowercase hex address is in `remove_hex`, persisting when
    /// changed (used to repair read-only schedules that were mistakenly assigned numeric id 0).
    pub fn prune_accounts(
        &mut self,
        remove_hex: &std::collections::BTreeSet<String>,
    ) -> Result<usize, BackendError> {
        if remove_hex.is_empty() || self.map.ids.is_empty() {
            return Ok(0);
        }
        let before = self.map.ids.len();
        self.map
            .ids
            .retain(|_, addr_hex| !remove_hex.contains(addr_hex));
        let removed = before.saturating_sub(self.map.ids.len());
        if removed > 0 {
            if self.map.ids.is_empty() {
                self.map.next = 0;
            }
            self.persist()?;
        }
        Ok(removed)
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

    /// Token holdings of every shared public account under the network's canonical token program,
    /// with each token definition's name (when readable). Fails closed if `(C, V)` is uninitialized
    /// or disagrees with the network profile.
    pub fn token_holdings(&self) -> Result<Vec<AccountTokenHolding>, String> {
        let Some(tp) = self.token_program else {
            return Ok(Vec::new());
        };
        let _canonical = self.canonical_token_program()?;
        let pub_accounts: Vec<AccountId> = self
            .accounts
            .iter()
            .filter(|a| !a.private)
            .map(|a| a.id)
            .collect();
        let states =
            token_states_batch_rpc(&self.rpc, &pub_accounts, &tp).map_err(|e| e.to_string())?;
        let mut defs: BTreeMap<AccountId, Option<TokenDefinition>> = BTreeMap::new();
        let mut out = Vec::new();
        for (account_id, state) in pub_accounts.into_iter().zip(states.into_iter()) {
            let holding = match state {
                Some(TokenState::Holding(holding)) => holding,
                _ => continue,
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
                account: account_id,
                definition,
                name,
                balance: holding.balance,
                total_supply: def.as_ref().map(|d| d.total_supply),
                is_ata: false,
                owner: None,
            });
        }
        Ok(out)
    }

    /// The `propose_call` that claims, publicly, what schedule `id` has vested for `caller` (its
    /// beneficiary) at the network's time: `ClaimAsOf` to the caller itself. A native-LEZ schedule
    /// reaches its data, its LEZ and the caller's LEZ. A token schedule (Names Wallet 0.21,
    /// `call_reaches_tokens`) reaches what the CLI's public claim does (`sdk/src/lez.rs` `send_op`),
    /// in its order: the schedule's data, the schedule's token holding, the vesting config, the
    /// caller's own token holding, and when the schedule holds a claim fee float, the schedule's
    /// LEZ and the creator's (the float left over goes back to the creator).
    ///
    /// A token claim lands only in a holding of that token. When the caller has none, the answer
    /// is `{needs_holding: true, setup: {program, accounts_json, instruction_hex}, ...}` instead:
    /// the holding set-up to approve first ([`holding_setup_call`]). When it holds another token
    /// (an account holds one at a time), a plain refusal.
    pub fn claim_call(&self, id: ScheduleId, caller: AccountId) -> Result<Value, String> {
        self.claim_call_to(id, caller, caller)
    }

    /// [`Self::claim_call`] paying `to`, another public account, instead of the caller (Vest
    /// 0.9.3): the program's `to`. `caller` (the beneficiary) still signs; the destination's LEZ
    /// (native schedule) or its token holding (token schedule) is reached in place of the
    /// signer's, and the holding checks above are made on `to`. Its set-up, when `to` has no
    /// holding, is approved by `to` itself.
    pub fn claim_call_to(
        &self,
        id: ScheduleId,
        caller: AccountId,
        to: AccountId,
    ) -> Result<Value, String> {
        let address = self.address(id).map_err(|e| e.to_string())?;
        let state = self
            .state_of(&address)
            .map_err(|e| e.to_string())?
            .ok_or("this schedule isn't on the network")?;
        self.verify_asset(&state.asset)?;
        let schedule = state
            .schedule
            .ok_or("this schedule is still being created; try again in a moment")?;
        let now = self.try_now().map_err(|e| e.to_string())?;
        let (_, amount, _event) =
            vesting_core::claim(&schedule, caller, now, false).map_err(|e| e.message())?;
        let s = base58(&address);
        let mut effective_to = to;
        let mut answer = json!({
            "program": base58(&self.program),
            "amount": amount.to_string(),
            "caller": format!("Public/{}", base58(&caller)),
            "caller_hex": hex::encode(caller),
            "to": format!("Public/{}", base58(&effective_to)),
            "to_hex": hex::encode(effective_to),
            "schedule_address": hex::encode(address),
            "schedule_address_base58": s,
            "as_of": now,
            "is_token": false,
        });
        let accounts = match state.asset {
            Asset::Native => {
                let dest = if effective_to == caller {
                    "signer".to_string()
                } else {
                    base58(&effective_to)
                };
                json!([s, { "account": s, "balance": true }, { "account": dest, "balance": true }])
            }
            Asset::Token {
                program,
                definition,
            } => {
                let tok_prog = base58(program.value());
                answer["is_token"] = json!(true);
                answer["token"] = json!(hex::encode(definition.value()));
                answer["token_base58"] = json!(base58(definition.value()));
                answer["token_program"] = json!(tok_prog);
                let def_id = *definition.value();
                let tp_id = *program.value();
                // Resolve destination under the one-account-per-token rule:
                // (a) `to` itself if it already holds `definition`,
                // (b) when claiming without an alternate receiver (`to == caller`) or directly to
                //     the beneficiary's fixed account (`to == ata`), apply the shared SDK rule
                //     (`resolve_token_account`): existing fixed ATA, else any other shared
                //     ordinary public account holding `definition`, else one-approval ATA Create.
                let derived_ata = self.ata_program.map(|ata_prog| {
                    vesting_sdk::lez::derive_token_account(ata_prog, tp_id, caller, def_id).0
                });
                let to_state = self
                    .token_state_of(&to, &tp_id)
                    .map_err(|e| e.to_string())?;
                let to_holds_it = matches!(
                    to_state,
                    Some(TokenState::Holding(ref h)) if h.definition_id == definition
                );
                if to_holds_it {
                    if derived_ata.is_some_and(|ata| to == ata) {
                        answer["ata_account"] = json!(base58(&to));
                        answer["ata_account_hex"] = json!(hex::encode(to));
                    }
                } else if let (Some(ata_prog), Some(ata)) = (self.ata_program, derived_ata) {
                    if to == caller || to == ata {
                        let owner_holding = if to == caller {
                            match to_state {
                                Some(TokenState::Holding(ref h)) => {
                                    Some((*h.definition_id.value(), h.balance))
                                }
                                _ => None,
                            }
                        } else {
                            None
                        };
                        let ata_state = if to == ata {
                            to_state
                        } else {
                            self.token_state_of(&ata, &tp_id)
                                .map_err(|e| e.to_string())?
                        };
                        let ata_holding = match ata_state {
                            Some(TokenState::Holding(ref h)) => {
                                Some((*h.definition_id.value(), h.balance))
                            }
                            _ => None,
                        };
                        let resolved = if to == ata {
                            vesting_sdk::resolve_token_account(
                                caller,
                                def_id,
                                None,
                                ata,
                                ata_holding,
                                &[],
                            )
                        } else if ata_holding.is_some_and(|(d, _)| d == def_id) {
                            vesting_sdk::resolve_token_account(
                                caller,
                                def_id,
                                owner_holding,
                                ata,
                                ata_holding,
                                &[],
                            )
                        } else {
                            let other_pub: Vec<AccountId> = self
                                .accounts
                                .iter()
                                .filter(|a| !a.private && a.id != caller && a.id != ata)
                                .map(|a| a.id)
                                .collect();
                            let other_states = if other_pub.is_empty() {
                                Vec::new()
                            } else {
                                token_states_batch_rpc(&self.rpc, &other_pub, &tp_id)
                                    .unwrap_or_default()
                            };
                            let mut wallet_holdings = Vec::new();
                            for (acct, st) in other_pub.into_iter().zip(other_states.into_iter()) {
                                if let Some(TokenState::Holding(h)) = st {
                                    wallet_holdings.push((
                                        acct,
                                        *h.definition_id.value(),
                                        h.balance,
                                    ));
                                }
                            }
                            vesting_sdk::resolve_token_account(
                                caller,
                                def_id,
                                owner_holding,
                                ata,
                                ata_holding,
                                &wallet_holdings,
                            )
                        };
                        effective_to = resolved.account;
                        answer["to"] = json!(format!("Public/{}", base58(&effective_to)));
                        answer["to_hex"] = json!(hex::encode(effective_to));
                        if resolved.is_ata {
                            answer["ata_account"] = json!(base58(&ata));
                            answer["ata_account_hex"] = json!(hex::encode(ata));
                        }
                        if !resolved.exists {
                            let (base_exec, base_stor) = head_base_fees_rpc(&self.rpc);
                            let (setup_fee, setup_reserve) =
                                estimate_ata_create_fee(base_exec, base_stor);
                            answer["needs_holding"] = json!(true);
                            answer["needs_ata"] = json!(true);
                            answer["setup"] = ata_create_call(&ata_prog, &tp_id, &caller, &def_id);
                            answer["setup_fee"] = json!(setup_fee.to_string());
                            answer["setup_fee_display"] = json!(crate::display::amount(setup_fee));
                            answer["setup_reserve"] = json!(setup_reserve.to_string());
                            answer["setup_reserve_display"] =
                                json!(crate::display::amount(setup_reserve));
                            answer["fee_simulated"] = json!(false);
                            return Ok(answer);
                        }
                    } else {
                        match to_state {
                            None => {
                                answer["needs_holding"] = json!(true);
                                answer["setup"] = holding_setup_call(&tp_id, &def_id);
                                return Ok(answer);
                            }
                            Some(TokenState::Holding(holding)) => {
                                return Err(format!(
                                    "this account holds another token ({}) of the network's token program, and an account holds one token at a time, so it can't receive this schedule's token publicly; claim it to a private account instead",
                                    base58(holding.definition_id.value())
                                ));
                            }
                            Some(TokenState::Definition(_)) => {
                                return Err("this account is a token's definition, so it can't receive tokens; claim to a private account instead".into());
                            }
                        }
                    }
                } else {
                    match to_state {
                        None => {
                            answer["needs_holding"] = json!(true);
                            answer["setup"] = holding_setup_call(&tp_id, &def_id);
                            return Ok(answer);
                        }
                        Some(TokenState::Holding(holding)) => {
                            return Err(format!(
                                "this account holds another token ({}) of the network's token program, and an account holds one token at a time, so it can't receive this schedule's token publicly; claim it to a private account instead",
                                base58(holding.definition_id.value())
                            ));
                        }
                        Some(TokenState::Definition(_)) => {
                            return Err("this account is a token's definition, so it can't receive tokens; claim to a private account instead".into());
                        }
                    }
                }
                let dest = if effective_to == caller {
                    "signer".to_string()
                } else {
                    base58(&effective_to)
                };
                let cfg_b58 = base58(&config_address(&lee(self.program)).into_value());
                // Exact actor order of sdk/src/lez.rs::send_op for a public claim (the root actor
                // (caller, vesting) is prepended by Names Wallet's propose_call).
                let mut accounts = vec![
                    json!(s),
                    json!({ "account": s, "program": tok_prog }),
                    json!(cfg_b58),
                    json!({ "account": dest, "program": tok_prog }),
                ];
                if state.float > 0 {
                    accounts.push(json!({ "account": s, "balance": true }));
                    accounts.push(if schedule.creator == caller {
                        json!({ "account": "signer", "balance": true })
                    } else {
                        json!({ "account": base58(&schedule.creator), "balance": true })
                    });
                }
                Value::Array(accounts)
            }
        };
        // Pass raw chain clock `now` (not `event.at = max(now, last_time)`): the program applies
        // `state.effective_time(as_of)` on chain, while `.timestamp_window(now..)` stays valid
        // even if canonical time steps backwards below `schedule.last_time`.
        let instruction = Instruction::ClaimAsOf {
            schedule: lee(address),
            to: lee(effective_to),
            to_private: false,
            as_of: now,
        };
        let message = borsh::to_vec(&instruction).map_err(|e| e.to_string())?;
        answer["instruction_hex"] = json!(hex::encode(message));
        answer["accounts_json"] = json!(accounts.to_string());
        Ok(answer)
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
        self.verify_asset(&state.asset)?;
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
                // Matches sdk/src/lez.rs::send_op: config PDA (C, V), schedule holding, alias
                // holding (authorizes InitializeHolding), token definition, alias native, schedule
                // native float.
                let cfg_b58 = base58(&config_address(&lee(self.program)).into_value());
                accounts.push(json!({ "account": cfg_b58, "program": prog }));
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

        if self.token_program.is_none() {
            return Err(
                "this network names no token program: set one in Settings before creating a token schedule"
                    .into(),
            );
        }
        let tok_prog = self.canonical_token_program()?;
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
        // Verify the token definition exists under the canonical token program before inspecting
        // the creator's holding, so any custom token from another program gets the exact refusal.
        let def = self
            .token_definition_of(&params.token)?
            .ok_or(NON_CANONICAL_TOKEN_MSG)?;
        let token_name = known_token_name
            .and_then(crate::display::clean_token_name)
            .or_else(|| crate::display::clean_token_name(&def.name));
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
                crate::display::amount_of_named(params.total, &params.token, token_name.as_deref()),
                crate::display::amount_of_named(holding.balance, &params.token, token_name.as_deref()),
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
        let cfg_b58 = base58(&config_address(&program).into_value());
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
        accounts.push(json!(cfg_b58));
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

    /// The `propose_call` for `op` on schedule `id` by `caller` (the account the person must
    /// choose), checked first at the network's time as the program will run it. A native-LEZ
    /// schedule: its data and LEZ, the creator's LEZ for a cancel's refund, and the clock. A token
    /// schedule (Names Wallet 0.21, `call_reaches_tokens`), as the CLI's `send_op`: its data and
    /// its token holding; for a cancel the vesting config and the creator's token holding (the
    /// refund), and with a claim fee float its LEZ and the creator's; then the clock.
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
        self.verify_asset(&state.asset)?;
        // A token schedule's escrow is its holding of the token (Names Wallet 0.21 reaches it).
        let token_program = match state.asset {
            Asset::Native => None,
            Asset::Token { program, .. } => Some(base58(program.value())),
        };
        if state.pending.is_some() {
            return Err("this schedule is still being changed; try again in a moment".into());
        }
        let schedule = state
            .schedule
            .ok_or("this schedule is still being created; try again in a moment")?;
        let now = self.try_now().map_err(|e| e.to_string())?;
        let schedule_id = lee(address);
        let s = base58(&address);
        // The schedule's data and its escrow: its LEZ, or its holding of the token. Token
        // schedules follow sdk/src/lez.rs::send_op's order.
        let mut accounts = vec![
            json!(s),
            match &token_program {
                None => json!({ "account": s, "balance": true }),
                Some(tok_prog) => json!({ "account": s, "program": tok_prog }),
            },
        ];
        let mut amount = 0u128;
        let instruction = match op {
            NamesOp::Cancel => {
                let (_, refund, _) =
                    vesting_core::cancel(&schedule, caller, now).map_err(|e| e.message())?;
                amount = refund;
                // The refund goes to the creator: the chosen account's when it is the creator.
                let creator_is_caller = schedule.creator == caller;
                let creator_lez = if creator_is_caller {
                    json!({ "account": "signer", "balance": true })
                } else {
                    json!({ "account": base58(&schedule.creator), "balance": true })
                };
                match &token_program {
                    None => accounts.push(creator_lez),
                    Some(tok_prog) => {
                        accounts.push(json!(base58(
                            &config_address(&lee(self.program)).into_value()
                        )));
                        accounts.push(if creator_is_caller {
                            json!({ "account": "signer", "program": tok_prog })
                        } else {
                            json!({ "account": base58(&schedule.creator), "program": tok_prog })
                        });
                        // A claim fee float goes back to the creator too.
                        if state.float > 0 {
                            accounts.push(json!({ "account": s, "balance": true }));
                            accounts.push(creator_lez);
                        }
                    }
                }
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
        let state = self.state_of(&address)?.ok_or(BackendError::NotFound(id))?;
        let chain_id = crate::discover::chain_id_from_nonce(&state.nonce);
        if let Ok(mut cache) = self.chain_id_cache.lock() {
            cache.insert(id, chain_id);
        }
        self.verify_asset(&state.asset).map_err(io)?;
        state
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

    fn set_caller(&mut self, caller: [u8; 32]) {
        self.caller = Some(caller);
    }

    /// Quote a public claim's fee without a local signer using the chain's head `getFeeState`
    /// and the paying account's native LEZ balance. Private claims in Names mode are quoted
    /// directly by Names Wallet (`proposePrivateCall`).
    fn estimate_fee(
        &mut self,
        id: ScheduleId,
        state: &Schedule,
        event: &Event,
    ) -> Result<Option<FeeEstimate>, BackendError> {
        let payer = self.caller.take().unwrap_or(state.beneficiary);
        let Event::Claimed {
            to_private: false, ..
        } = event
        else {
            return Ok(None);
        };
        let address = self.address(id)?;
        let chain = self.state_of(&address)?.ok_or(BackendError::NotFound(id))?;
        self.verify_asset(&chain.asset).map_err(io)?;
        let fee_state = self.rpc.get_fee_state().map_err(io)?;
        let (base_fee_exec, base_fee_stor) = parse_fee_state(&fee_state).map_err(io)?;
        let is_milestone = matches!(state.kind, ScheduleKind::Milestone { .. });
        let (fee, reserve) = estimate_public_claim_fee(
            &chain.asset,
            chain.float > 0,
            is_milestone,
            base_fee_exec,
            base_fee_stor,
        );
        let known_lez = self
            .accounts
            .iter()
            .find(|a| !a.private && a.id == payer)
            .and_then(|a| a.balance);
        let available = self.native_balance_of(&payer).ok().or(known_lez);
        Ok(Some(FeeEstimate {
            fee,
            reserve,
            payer: FeePayer::Caller,
            available,
            revert_reason: None,
        }))
    }

    fn submit_batch(
        &mut self,
        _items: &[(ScheduleId, Schedule, Event)],
    ) -> Result<(), BackendError> {
        Err(io(NOT_YET))
    }

    fn token_account_for(
        &self,
        owner: AccountId,
        definition: AccountId,
    ) -> Result<Option<vesting_sdk::TokenAccount>, BackendError> {
        let Some(tp) = self.token_program else {
            return Ok(None);
        };
        token_account_for_rpc(
            &self.rpc,
            self.ata_program.as_ref(),
            &tp,
            &owner,
            &definition,
        )
        .map_err(io)
    }
}

impl ModuleBackend for NamesBackend {
    fn accounts(&self) -> Result<Vec<WalletAccount>, String> {
        Ok(self.accounts.clone())
    }

    fn import_account(&mut self, account: AccountId) -> Result<ScheduleId, String> {
        self.import_account_with_state(account).map(|(id, _)| id)
    }

    fn import_account_with_state(
        &mut self,
        account: AccountId,
    ) -> Result<(ScheduleId, Option<Schedule>), String> {
        let hex = hex::encode(account);
        if let Some((id, _)) = self.map.ids.iter().find(|(_, known)| **known == hex) {
            return Ok((*id, None));
        }
        let (schedule, chain_id) = match self.state_of(&account).map_err(|e| e.to_string())? {
            Some(state) if state.schedule.is_some() => {
                self.verify_asset(&state.asset)?;
                let chain_id = crate::discover::chain_id_from_nonce(&state.nonce);
                (state.schedule, chain_id)
            }
            _ => {
                return Err(format!(
                    "{} is not a schedule of this Vest program",
                    base58(&account)
                ))
            }
        };
        let id = self.next_id();
        self.map.ids.insert(id, hex);
        if let Ok(mut cache) = self.chain_id_cache.lock() {
            cache.insert(id, chain_id);
        }
        self.persist().map_err(|e| e.to_string())?;
        Ok((id, schedule))
    }

    fn register_known_accounts(&mut self, accounts: &[AccountId]) -> Result<usize, String> {
        let mut added = 0usize;
        for account in accounts {
            if self.knows(account) {
                continue;
            }
            let id = self.next_id();
            self.map.ids.insert(id, hex::encode(account));
            added += 1;
        }
        if added > 0 {
            self.persist().map_err(|e| e.to_string())?;
        }
        Ok(added)
    }

    fn id_map_entries(&self) -> Vec<(ScheduleId, AccountId)> {
        self.map
            .ids
            .keys()
            .filter_map(|&id| self.address(id).ok().map(|addr| (id, addr)))
            .collect()
    }

    fn schedule_address(&self, id: ScheduleId) -> Option<AccountId> {
        self.address(id).ok()
    }

    fn schedule_chain_id(&self, id: ScheduleId) -> Option<u64> {
        if let Ok(cache) = self.chain_id_cache.lock() {
            if let Some(&cached) = cache.get(&id) {
                return cached;
            }
        }
        None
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
