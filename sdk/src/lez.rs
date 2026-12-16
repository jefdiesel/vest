//! LEZ v0.4.1 backend for the vesting SDK (feature `lez`).
//!
//! It talks to the vesting program in `program/` (crate `vesting-program`) through its own types,
//! so there is no second copy of the wire format. Reads decode the schedule actor's state, which
//! holds `vesting-core`'s `Schedule` verbatim. Writes send one real transaction per SDK
//! `store`/`submit` pair (one for a whole batch), signed by the caller the client names.
//!
//! Claims use the program's "as of" instruction at the time the client computed the claim (the
//! event's `at`), so the transaction pays exactly what the client showed and, being valid from
//! that time on, a private claim's proof never expires. A private destination is a one-time alias
//! of a private account of the wallet; the account kind always comes from the wallet.

#[cfg(feature = "lez")]
pub use backend_impl::{wallet_cli, LastTx, LezBackend};
#[cfg(feature = "lez")]
pub use vesting_program as program;

/// The public accounts a transaction touched, read by its hash (`getTransaction`) through
/// `rpc` (tools and measurements: finding the schedule account a Create made).
#[cfg(all(feature = "lez", feature = "guard"))]
#[doc(hidden)]
pub fn transaction_accounts(rpc: &str, hash: &str) -> Result<Vec<[u8; 32]>, String> {
    let request = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "getTransaction", "params": [hash] });
    let text = ureq::post(rpc)
        .set("Content-Type", "application/json")
        .send_string(&request.to_string())
        .map_err(|e| e.to_string())?
        .into_string()
        .map_err(|e| e.to_string())?;
    let answer: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let found = answer
        .get("result")
        .cloned()
        .ok_or_else(|| format!("no result: {text:.200}"))?;
    let (tx, _block): (common::transaction::LeeTransaction, u64) =
        serde_json::from_value(found).map_err(|e| e.to_string())?;
    match tx {
        common::transaction::LeeTransaction::Public(tx) => Ok(tx
            .affected_public_account_ids()
            .into_iter()
            .map(|id| id.into_value())
            .collect()),
        common::transaction::LeeTransaction::PrivacyPreserving(tx) => Ok(tx
            .affected_public_account_ids()
            .into_iter()
            .map(|id| id.into_value())
            .collect()),
    }
}

/// Query `getZoneId` on `rpc` (LEZ v0.4.1), returning the 32-byte zone identifier.
#[cfg(all(feature = "lez", feature = "guard"))]
pub fn fetch_zone_id(rpc: &str) -> Result<[u8; 32], String> {
    let request =
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "getZoneId", "params": [] });
    let text = ureq::post(rpc)
        .set("Content-Type", "application/json")
        .send_string(&request.to_string())
        .map_err(|e| format!("getZoneId: {e}"))?
        .into_string()
        .map_err(|e| format!("getZoneId: {e}"))?;
    let answer: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("getZoneId: {e}"))?;
    let result = answer
        .get("result")
        .ok_or_else(|| format!("getZoneId: no result: {text:.200}"))?;
    let bytes: Vec<u8> = match result {
        serde_json::Value::String(id) => hex::decode(id.trim_start_matches("0x"))
            .map_err(|e| format!("getZoneId: invalid hex '{id}': {e}"))?,
        serde_json::Value::Array(items) => items
            .iter()
            .map(|item| {
                item.as_u64()
                    .and_then(|b| u8::try_from(b).ok())
                    .ok_or_else(|| "getZoneId: bad byte in array".to_string())
            })
            .collect::<Result<Vec<u8>, String>>()?,
        other => return Err(format!("getZoneId: unexpected answer {other}")),
    };
    bytes
        .try_into()
        .map_err(|_| "getZoneId: expected 32-byte zone id".to_string())
}

/// The write-once config PDA address `C = config_address(&V)` for vesting program `program`.
#[cfg(feature = "lez")]
pub fn config_account(program: [u8; 32]) -> [u8; 32] {
    vesting_program::config_address(&lee_core::account::AccountId::new(program)).into_value()
}

/// Read the vesting program's write-once config PDA `(C, V)` through a `logos_rpc::Client`,
/// using the same `getAccountView` `Actor` request (`{ account_id, program_account_id }`) and
/// decoding path as the Basecamp module (`miniapp/module/core/src/names_backend.rs`).
///
/// Returns `Ok(None)` when `(C, V)` is uninitialized; fails closed on RPC, decode, or tag/version
/// errors.
#[cfg(all(feature = "lez", feature = "guard"))]
pub fn fetch_on_chain_config_with_client(
    client: &logos_rpc::Client,
    program: [u8; 32],
) -> Result<Option<vesting_program::ConfigState>, String> {
    let program_id = lee_core::account::AccountId::new(program);
    let cfg_id = vesting_program::config_address(&program_id);
    let bytes = match client.get_actor_state(&cfg_id.to_string(), &program_id.to_string()) {
        Ok(bytes) => bytes,
        Err(error) if error.to_string().contains("no state for the program") => Vec::new(),
        Err(error) => return Err(format!("getAccountView: {error}")),
    };
    if bytes.is_empty() {
        return Ok(None);
    }
    let cfg: vesting_program::ConfigState = borsh::from_slice(&bytes)
        .map_err(|e| format!("could not decode on-chain config state: {e}"))?;
    if cfg.tag != vesting_program::CONFIG_STATE_TAG
        || cfg.version != vesting_program::CONFIG_VERSION
    {
        return Err(format!(
            "unexpected on-chain config state (tag={}, version={})",
            cfg.tag, cfg.version
        ));
    }
    Ok(Some(cfg))
}

/// Read-only RPC query for the vesting program's write-once config PDA `(C, V)` without opening a
/// wallet. Returns `Ok(None)` when `(C, V)` is uninitialized.
#[cfg(all(feature = "lez", feature = "guard"))]
pub fn fetch_on_chain_config(
    rpc: &str,
    program: [u8; 32],
) -> Result<Option<vesting_program::ConfigState>, String> {
    let client = logos_rpc::Client::new(std::sync::Arc::new(logos_rpc::HttpTransport::new(rpc)));
    fetch_on_chain_config_with_client(&client, program)
}

/// For the RPC relay (`rpc_guard`): the hash of a `sendTransaction`'s transaction, as
/// `getTransaction` takes it, so a refused write is looked up before it is ever resent.
#[cfg(all(feature = "lez", feature = "guard"))]
pub fn tx_hash_hook() -> Box<crate::rpc_guard::TxHash> {
    Box::new(|params: &serde_json::Value| {
        let tx = match params {
            serde_json::Value::Array(items) => items.first()?,
            serde_json::Value::Object(map) => map.get("tx")?,
            _ => return None,
        };
        let tx: common::transaction::LeeTransaction = serde_json::from_value(tx.clone()).ok()?;
        Some(serde_json::Value::String(tx.hash().to_string()))
    })
}

/// The RISC Zero image id of a guest ELF (hex, as the program header stores it), computed
/// offline, and the number of program-loader segments its user ELF takes (96 KiB each,
/// `program_loader::MAX_SEGMENT_DATA_LEN` in LEZ v0.4.1): what a deployment of `elf` holds and needs.
#[cfg(feature = "lez")]
pub fn image_id(elf: &[u8]) -> Result<(String, usize), String> {
    const MAX_SEGMENT_DATA_LEN: usize = 96 * 1024;
    let id = risc0_binfmt::compute_image_id(elf).map_err(|error| error.to_string())?;
    let user_elf = risc0_binfmt::ProgramBinary::decode(elf)
        .map_err(|error| error.to_string())?
        .user_elf
        .len();
    Ok((id.to_string(), user_elf.div_ceil(MAX_SEGMENT_DATA_LEN)))
}

/// Decide whether a simulated batch create may proceed to on-chain submission.
///
/// Refuses with a clear message when the dry-run/simulation reverted (for example, when a batch
/// exceeds the 10,000,000-cycle execution budget on LEZ v0.4.1, where a reverted transaction
/// would still burn its fee). Nothing is sent when this returns `Err`.
#[allow(dead_code)]
pub(crate) fn check_batch_simulation_revert(
    batch_len: usize,
    revert_reason: Option<&str>,
) -> Result<(), crate::BackendError> {
    if let Some(reason) = revert_reason {
        let reason = reason.trim();
        let detail = if reason.is_empty() {
            "simulation reverted"
        } else {
            reason
        };
        return Err(crate::BackendError::Io(format!(
            "batch of {batch_len} schedule(s) reverted in simulation ({detail}); refusing to send (nothing was submitted). Split the batch or pass a higher --gas-limit."
        )));
    }
    Ok(())
}

/// Refuse a simulated transaction whose fee payer cannot cover the fee **reserve** (not only the
/// fee), explaining in plain words how much native LEZ is short. Nothing is sent on `Err`.
pub fn check_fee_reserve(estimate: &crate::FeeEstimate) -> Result<(), crate::BackendError> {
    if let Some(short) = estimate.shortfall() {
        let have = estimate.available.unwrap_or(0);
        let need = estimate.needed();
        return Err(crate::BackendError::Io(format!(
            "not enough LEZ for the fee reserve: payer holds {have} LEZ, but the fee reserve is {need} LEZ ({short} LEZ short); refusing to send (nothing was submitted)"
        )));
    }
    Ok(())
}

/// Check every target schedule address before simulating or sending a `Create` transaction.
/// If a schedule already exists on chain (e.g. an earlier timed-out send landed), refuse with
/// [`crate::BackendError::AlreadyExists`] before simulating so the program's raw panic is never hit.
pub fn check_create_schedules_not_on_chain<F>(
    addresses: &[String],
    mut exists_on_chain: F,
) -> Result<(), crate::BackendError>
where
    F: FnMut(&str) -> Result<bool, crate::BackendError>,
{
    for addr in addresses {
        if exists_on_chain(addr)? {
            return Err(crate::BackendError::AlreadyExists {
                address: addr.clone(),
            });
        }
    }
    Ok(())
}

fn is_action_applies_line(trimmed: &str) -> bool {
    trimmed
        .strip_prefix("action:")
        .is_some_and(|rest| rest.trim() == "applies")
}

/// One `(account, program)` actor that a transaction's transfer will credit on chain.
///
/// On LEZ v0.4.1 the executor reverts the whole transaction if any account credited by a native
/// LEZ or token transfer is not declared in the transaction's account list, even when the guest
/// program ran to completion (so the wallet's local simulation alone would answer `action: applies`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreditedActor {
    /// Account id credited by the transfer (public account, or blinded private alias).
    pub account: [u8; 32],
    /// Asset program whose actor `(account, program)` is credited (`NATIVE_TOKEN_PROGRAM_ID`
    /// for native LEZ, or the canonical token program for a fungible token).
    pub program: [u8; 32],
    /// Plain-language description of the transfer.
    pub reason: &'static str,
}

/// Asset descriptor for computing the actors a Vest instruction's transfers will credit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreditedAsset {
    Native {
        native_program: [u8; 32],
    },
    Token {
        token_program: [u8; 32],
        native_program: [u8; 32],
    },
}

/// Credited actors for `Instruction::Create`: native escrow, token escrow, and optional sponsor
/// fee float deposit for each schedule in the batch.
pub fn credits_for_create(
    schedules: &[([u8; 32], CreditedAsset, u128, u128)],
) -> Vec<CreditedActor> {
    let mut out = Vec::new();
    for &(schedule, asset, total, sponsor_deposit) in schedules {
        match asset {
            CreditedAsset::Native { native_program } => {
                if total > 0 {
                    out.push(CreditedActor {
                        account: schedule,
                        program: native_program,
                        reason: "native escrow deposit to schedule's native account",
                    });
                }
            }
            CreditedAsset::Token {
                token_program,
                native_program,
            } => {
                if total > 0 {
                    out.push(CreditedActor {
                        account: schedule,
                        program: token_program,
                        reason: "token escrow deposit to schedule's token holding",
                    });
                }
                if sponsor_deposit > 0 {
                    out.push(CreditedActor {
                        account: schedule,
                        program: native_program,
                        reason: "fee float deposit to schedule's native account",
                    });
                }
            }
        }
    }
    out
}

/// Credited actors for `Instruction::Claim` / `Instruction::ClaimAsOf`: claim payout, optional
/// private-claim native LEZ fee reimbursement (`per_claim.min(float)`), and optional automatic
/// fee-float refund to `creator` when the claim empties the schedule.
#[allow(clippy::too_many_arguments)]
pub fn credits_for_claim(
    asset: CreditedAsset,
    destination: [u8; 32],
    to_private: bool,
    claim_amount: u128,
    creator: [u8; 32],
    float: u128,
    per_claim: u128,
    will_empty_schedule: bool,
) -> Vec<CreditedActor> {
    let mut out = Vec::new();
    match asset {
        CreditedAsset::Native { native_program } => {
            if claim_amount > 0 {
                out.push(CreditedActor {
                    account: destination,
                    program: native_program,
                    reason: "native claim payout to destination's native account",
                });
            }
        }
        CreditedAsset::Token {
            token_program,
            native_program,
        } => {
            if claim_amount > 0 {
                out.push(CreditedActor {
                    account: destination,
                    program: token_program,
                    reason: "token claim payout to destination's token holding",
                });
            }
            let draw = if to_private { per_claim.min(float) } else { 0 };
            if draw > 0 {
                out.push(CreditedActor {
                    account: destination,
                    program: native_program,
                    reason: "private claim fee reimbursement to destination's native account",
                });
            }
            let remaining_float = float.saturating_sub(draw);
            if will_empty_schedule && remaining_float > 0 {
                out.push(CreditedActor {
                    account: creator,
                    program: native_program,
                    reason: "automatic fee float refund to creator's native account",
                });
            }
        }
    }
    out
}

/// Credited actors for `Instruction::Cancel`: unvested refund to `creator` and optional automatic
/// fee-float refund to `creator` when nothing remains claimable.
pub fn credits_for_cancel(
    asset: CreditedAsset,
    creator: [u8; 32],
    refund_amount: u128,
    float: u128,
    will_empty_schedule: bool,
) -> Vec<CreditedActor> {
    let mut out = Vec::new();
    match asset {
        CreditedAsset::Native { native_program } => {
            if refund_amount > 0 {
                out.push(CreditedActor {
                    account: creator,
                    program: native_program,
                    reason: "cancel refund to creator's native account",
                });
            }
        }
        CreditedAsset::Token {
            token_program,
            native_program,
        } => {
            if refund_amount > 0 {
                out.push(CreditedActor {
                    account: creator,
                    program: token_program,
                    reason: "cancel refund to creator's token holding",
                });
            }
            if will_empty_schedule && float > 0 {
                out.push(CreditedActor {
                    account: creator,
                    program: native_program,
                    reason: "automatic fee float refund to creator's native account",
                });
            }
        }
    }
    out
}

/// Credited actors for `Instruction::TopUpFloat`: native LEZ transfer into `(schedule, native)`.
pub fn credits_for_top_up_float(
    schedule: [u8; 32],
    amount: u128,
    native_program: [u8; 32],
) -> Vec<CreditedActor> {
    if amount == 0 {
        return Vec::new();
    }
    vec![CreditedActor {
        account: schedule,
        program: native_program,
        reason: "fee float top-up to schedule's native account",
    }]
}

/// Credited actors for `Instruction::WithdrawFloat`: native LEZ withdrawal to `(creator, native)`.
pub fn credits_for_withdraw_float(
    creator: [u8; 32],
    float: u128,
    native_program: [u8; 32],
) -> Vec<CreditedActor> {
    if float == 0 {
        return Vec::new();
    }
    vec![CreditedActor {
        account: creator,
        program: native_program,
        reason: "fee float withdrawal to creator's native account",
    }]
}

/// Credited actors for a direct native LEZ transfer to `(to, native)`.
pub fn credits_for_native_transfer(
    to: [u8; 32],
    amount: u128,
    native_program: [u8; 32],
) -> Vec<CreditedActor> {
    if amount == 0 {
        return Vec::new();
    }
    vec![CreditedActor {
        account: to,
        program: native_program,
        reason: "native LEZ transfer to recipient's native account",
    }]
}

/// Credited actors for `token_core::Message::NewDefinition`: initial supply to `(holder, token)`.
pub fn credits_for_token_new(
    holder: [u8; 32],
    supply: u128,
    token_program: [u8; 32],
) -> Vec<CreditedActor> {
    if supply == 0 {
        return Vec::new();
    }
    vec![CreditedActor {
        account: holder,
        program: token_program,
        reason: "initial token supply to holder's token account",
    }]
}

/// Reproduce the LEZ v0.4.1 executor's rule that every `(account, program)` actor credited by a
/// transfer must be declared in the transaction's account list. Returns `None` when every credit
/// is declared, or `Some(plain_message)` naming every missing account and program.
pub fn missing_declared_transfer_credits(
    declared: &[([u8; 32], [u8; 32])],
    credits: &[CreditedActor],
) -> Option<String> {
    let missing: Vec<&CreditedActor> = credits
        .iter()
        .filter(|c| !declared.contains(&(c.account, c.program)))
        .collect();
    if missing.is_empty() {
        return None;
    }
    let detail = missing
        .iter()
        .map(|c| {
            format!(
                "{} (account {}, program {})",
                c.reason,
                hex::encode(c.account),
                hex::encode(c.program)
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    Some(format!(
        "transfer credits undeclared account(s): {detail}; the chain executor reverts any transaction that does not declare every credited account"
    ))
}

/// Pre-send check: refuse any transaction whose transfers credit an `(account, program)` actor
/// missing from `declared` before signing or submitting (nothing is sent on `Err`).
pub fn check_declared_transfer_credits(
    declared: &[([u8; 32], [u8; 32])],
    credits: &[CreditedActor],
) -> Result<(), crate::BackendError> {
    if let Some(reason) = missing_declared_transfer_credits(declared, credits) {
        return Err(crate::BackendError::Io(format!(
            "refusing to send: {reason} (nothing was submitted)"
        )));
    }
    Ok(())
}

/// Rewrite a wallet dry-run report when the declared-credit check fails so `--dry-run` never
/// reports `action: applies` for a transaction the LEZ executor would revert.
pub fn rewrite_dry_run_report_with_credit_refusal(raw_report: &str, reason: &str) -> String {
    let mut out = Vec::new();
    let mut replaced_action = false;
    for line in raw_report.lines() {
        let trimmed = line.trim();
        if is_action_applies_line(trimmed) {
            let indent_len = line.len() - line.trim_start().len();
            let indent = &line[..indent_len];
            out.push(format!("{indent}action: refused ({reason})"));
            replaced_action = true;
        } else {
            out.push(line.to_string());
        }
    }
    if !replaced_action && !raw_report.contains("REVERTS") && !raw_report.contains("refused") {
        out.push(format!("action: refused ({reason})"));
    }
    out.push(format!("credit check: REFUSED: {reason}"));
    out.join("\n")
}

/// Apply the declared-credit check to a wallet dry-run report: returns `(report, Some(reason))`
/// with `action: applies` replaced by `action: refused (...)` when any credited actor is missing,
/// or `(raw_report, None)` when all credited actors are declared.
pub fn annotate_dry_run_credit_check(
    raw_report: &str,
    declared: &[([u8; 32], [u8; 32])],
    credits: &[CreditedActor],
) -> (String, Option<String>) {
    match missing_declared_transfer_credits(declared, credits) {
        Some(reason) => (
            rewrite_dry_run_report_with_credit_refusal(raw_report, &reason),
            Some(reason),
        ),
        None => (raw_report.to_string(), None),
    }
}

/// Annotate a wallet dry-run report with the SDK's fee-reserve check so `--dry-run` never reports
/// `action: applies` for a transaction the sequencer would refuse for the fee reserve.
pub fn annotate_dry_run_report(raw_report: &str, estimate: &crate::FeeEstimate) -> String {
    if estimate.revert_reason.is_some() {
        return raw_report.to_string();
    }
    let Some(have) = estimate.available else {
        return raw_report.to_string();
    };
    let need = estimate.needed();
    if let Some(short) = estimate.shortfall() {
        let mut out = Vec::new();
        for line in raw_report.lines() {
            let trimmed = line.trim();
            if is_action_applies_line(trimmed) {
                let indent_len = line.len() - line.trim_start().len();
                let indent = &line[..indent_len];
                out.push(format!(
                    "{indent}action: refused (payer holds {have} LEZ, fee reserve is {need} LEZ; {short} LEZ short)"
                ));
            } else {
                out.push(line.to_string());
            }
        }
        out.push(format!(
            "fee check: NOT ENOUGH: payer holds {have} LEZ, but the fee reserve is {need} LEZ ({short} LEZ short)"
        ));
        out.join("\n")
    } else {
        format!(
            "{}\nfee check: ok (payer holds {have} LEZ; fee reserve is {need} LEZ)",
            raw_report.trim_end_matches('\n')
        )
    }
}

/// Resolve the destination of a LEZ claim against the wallet's private accounts (RFP Privacy 3).
///
/// - Public claim (`to_private == false`): ignores any queued target and routes to `beneficiary`.
/// - Private claim (`to_private == true`): picks `queued_target.unwrap_or(beneficiary)` and asks
///   `resolve_private` whether that account is a private account of the wallet; rejects with
///   `"the claim target is not a private account of this wallet"` if not.
#[allow(dead_code)]
pub(crate) fn resolve_claim_destination<Id: Copy, Priv>(
    to_private: bool,
    beneficiary: Id,
    queued_target: Option<Id>,
    resolve_private: impl FnOnce(Id) -> Option<Priv>,
) -> Result<(Id, Option<Priv>), crate::BackendError> {
    let target = match (to_private, queued_target) {
        (true, Some(target)) => target,
        _ => beneficiary,
    };
    if !to_private {
        return Ok((target, None));
    }
    match resolve_private(target) {
        Some(identity) => Ok((target, Some(identity))),
        None => Err(crate::BackendError::Io(
            "the claim target is not a private account of this wallet".into(),
        )),
    }
}

/// Derive the deterministic fixed token account (ATA PDA) and its 32-byte PDA seed for
/// `(ata_program, token_program, owner, definition)`.
#[cfg(any(feature = "names", feature = "lez"))]
pub fn derive_token_account(
    ata_program: [u8; 32],
    token_program: [u8; 32],
    owner: [u8; 32],
    definition: [u8; 32],
) -> ([u8; 32], [u8; 32]) {
    let ata_id = lee_core::account::AccountId::new(ata_program);
    let seed = ata_core::compute_ata_seed(
        lee_core::account::AccountId::new(token_program),
        lee_core::account::AccountId::new(owner),
        lee_core::account::AccountId::new(definition),
    );
    let account = ata_core::get_associated_token_account_id(&ata_id, &seed);
    let mut seed_bytes = [0u8; 32];
    seed_bytes.copy_from_slice(seed.as_ref());
    (account.into_value(), seed_bytes)
}

/// Encode `ata_core::Message::Create { token_program_id, owner, definition }` as Borsh bytes.
#[cfg(any(feature = "names", feature = "lez"))]
pub fn encode_ata_create(
    token_program: [u8; 32],
    owner: [u8; 32],
    definition: [u8; 32],
) -> Vec<u8> {
    borsh::to_vec(&ata_core::Message::Create {
        token_program_id: lee_core::account::AccountId::new(token_program),
        owner: lee_core::account::AccountId::new(owner),
        definition: lee_core::account::AccountId::new(definition),
    })
    .expect("borsh")
}

/// Resolve the token-holding account for `(owner, definition)` under the single destination rule
/// shared by the Basecamp module, CLI `summary`, and CLI `claim`:
/// (a) `owner` itself if `owner_holding` holds `definition`,
/// (b) `ata_account` (the beneficiary's fixed account) if `ata_holding` already exists on chain,
/// (c) any other ordinary public account in the wallet (`wallet_holdings`) that already holds
///     `definition` (picking the largest balance, tie-breaking deterministically),
/// (d) else `ata_account` (the fixed account) with `exists = false, is_ata = true, balance = 0`.
pub fn resolve_token_account(
    owner: [u8; 32],
    definition: [u8; 32],
    owner_holding: Option<([u8; 32], u128)>,
    ata_account: [u8; 32],
    ata_holding: Option<([u8; 32], u128)>,
    wallet_holdings: &[([u8; 32], [u8; 32], u128)],
) -> crate::TokenAccount {
    if let Some((def, balance)) = owner_holding {
        if def == definition {
            return crate::TokenAccount {
                account: owner,
                exists: true,
                balance,
                is_ata: false,
            };
        }
    }
    if let Some((def, balance)) = ata_holding {
        if def == definition {
            return crate::TokenAccount {
                account: ata_account,
                exists: true,
                balance,
                is_ata: true,
            };
        }
    }
    let mut best_other: Option<([u8; 32], u128)> = None;
    for &(acct, def, balance) in wallet_holdings {
        if acct == owner || acct == ata_account || def != definition {
            continue;
        }
        if best_other.is_none_or(|(_, best_bal)| balance > best_bal) {
            best_other = Some((acct, balance));
        }
    }
    if let Some((account, balance)) = best_other {
        return crate::TokenAccount {
            account,
            exists: true,
            balance,
            is_ata: false,
        };
    }
    crate::TokenAccount {
        account: ata_account,
        exists: false,
        balance: 0,
        is_ata: true,
    }
}

/// Extra polling window when `wallet.poll_transaction` times out waiting for block inclusion:
/// poll every 15 seconds for up to 5 more minutes (20 attempts) before reporting unconfirmed.
pub const TX_EXTRA_POLL_TIMEOUT_SECS: u64 = 300;
pub const TX_EXTRA_POLL_INTERVAL_SECS: u64 = 15;
pub const TX_EXTRA_POLL_ATTEMPTS: usize =
    (TX_EXTRA_POLL_TIMEOUT_SECS / TX_EXTRA_POLL_INTERVAL_SECS) as usize;

/// Whether a `poll_transaction` error means the transaction has not yet been found in a block
/// (rather than a hard rejection), so extended polling should keep checking for it.
pub fn is_inclusion_timeout_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("not found in preconfigured amount of blocks")
        || lower.contains("transaction not found")
}

/// Extract the transaction id from a `"<tx_id> not included: ..."` error message, if present.
pub fn extract_tx_id_from_not_included(err: &str) -> Option<&str> {
    let trimmed = err
        .trim()
        .strip_prefix("backend I/O error:")
        .map(str::trim)
        .unwrap_or_else(|| err.trim());
    let (prefix, _) = trimmed.split_once(" not included:")?;
    let id = prefix.split_whitespace().last()?;
    (!id.is_empty()).then_some(id)
}

/// Format a plain-words follow-up message for a create/submit that timed out waiting for block
/// inclusion ("not included: Transaction not found in preconfigured amount of blocks" or
/// `BackendError::NotConfirmed`), printing the transaction id and advising `vesting show-tx <id>`.
pub fn format_timeout_submit_error(error: &crate::BackendError) -> Option<String> {
    match error {
        crate::BackendError::NotConfirmed { hash } => Some(format!(
            "not confirmed yet: transaction {hash}\n\
             It may still be included. Check with `vesting show-tx {hash}` before sending again."
        )),
        crate::BackendError::Io(msg) if is_inclusion_timeout_error(msg) => {
            if let Some(tx_id) = extract_tx_id_from_not_included(msg) {
                Some(format!(
                    "{msg}\n\
                     transaction {tx_id}\n\
                     It may still be included. Check with `vesting show-tx {tx_id}` before sending again."
                ))
            } else {
                Some(format!(
                    "{msg}\n\
                     It may still be included. Check with `vesting show-tx <id>` before sending again."
                ))
            }
        }
        _ => None,
    }
}

/// Pure tracker for confirmed (`ids`) and timed-out (`pending`) local schedule ids.
/// When a create times out before inclusion, its `(id, hex_address)` is stored in `pending`
/// without rolling back `next`. A later `list` checks `pending` against the chain and promotes
/// any schedule that now exists into `ids`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingScheduleTracker {
    pub next: crate::ScheduleId,
    pub ids: std::collections::BTreeMap<crate::ScheduleId, String>,
    pub pending: std::collections::BTreeMap<crate::ScheduleId, String>,
}

impl PendingScheduleTracker {
    pub fn record_pending(&mut self, items: &[(crate::ScheduleId, String)]) {
        for (id, hex_addr) in items {
            if !self.ids.contains_key(id) {
                self.pending.insert(*id, hex_addr.clone());
            }
            if *id >= self.next {
                self.next = id.saturating_add(1);
            }
        }
    }

    /// Promote every pending entry for which `exists_on_chain(hex_addr)` is true into `ids`.
    pub fn promote_existing<F>(
        &mut self,
        mut exists_on_chain: F,
    ) -> Vec<(crate::ScheduleId, String)>
    where
        F: FnMut(&str) -> bool,
    {
        let mut promoted = Vec::new();
        let keys: Vec<crate::ScheduleId> = self.pending.keys().copied().collect();
        for id in keys {
            if let Some(addr) = self.pending.get(&id).cloned() {
                if exists_on_chain(&addr) {
                    self.pending.remove(&id);
                    self.ids.insert(id, addr.clone());
                    promoted.push((id, addr));
                }
            }
        }
        promoted
    }
}

/// Metadata emitted immediately when a transaction is accepted by the sequencer mempool
/// (before block inclusion), so callers can display the hash, log it, and persist it on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmittedTx {
    pub hash: String,
    pub signer: Option<[u8; 32]>,
    pub nonce: Option<u64>,
}

/// Number of blocks deep a transaction must sit (`tip - block >= TX_FINALITY_DEPTH`) before
/// Vest treats it as final and removes its pending-send record. Until then, an un-done block
/// returns the send cleanly to waiting (never resending, never failing).
pub const TX_FINALITY_DEPTH: u64 = 6;

/// How many blocks have been built on top of `block` at chain `tip`.
pub fn tx_confirmations(block: u64, tip: u64) -> u64 {
    tip.saturating_sub(block)
}

/// Whether a transaction in `block` is final at chain `tip` (`TX_FINALITY_DEPTH` blocks deep).
pub fn is_tx_final(block: u64, tip: u64) -> bool {
    tx_confirmations(block, tip) >= TX_FINALITY_DEPTH
}

/// Compute the actual fee charged from the fee payer's native LEZ balance before and after
/// inclusion, accounting for any known non-fee native LEZ delta (`expected_non_fee_delta`:
/// positive when the payer received native LEZ such as a native claim to self, negative when the
/// payer spent native LEZ such as a native create or sponsor float).
/// Returns `None` when balances or non-fee delta aren't known cleanly, or when the delta isn't
/// strictly positive (for example, if an unrelated incoming transfer landed in the same block).
pub fn compute_fee_charged(
    balance_before: Option<u128>,
    balance_after: Option<u128>,
    expected_non_fee_delta: Option<i128>,
) -> Option<u128> {
    let before = i128::try_from(balance_before?).ok()?;
    let after = i128::try_from(balance_after?).ok()?;
    let delta = expected_non_fee_delta?;
    let expected_without_fee = before.checked_add(delta)?;
    let charged = expected_without_fee.checked_sub(after)?;
    if charged > 0 {
        u128::try_from(charged).ok()
    } else {
        None
    }
}

/// One observation of a submitted transaction against the chain tip while waiting for finality.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TxChainObservation {
    /// Not currently in any block (either still waiting for first inclusion, or its earlier block
    /// was un-done by the network).
    Pending,
    /// Currently included in `block`, with `confirmations = tip.saturating_sub(block)`.
    Included {
        block: u64,
        tip: u64,
        confirmations: u64,
        reverted: Option<bool>,
    },
}

/// Outcome once a transaction remains included in a block at least `finality_depth` blocks deep.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinalizedTx {
    pub block: u64,
    pub tip: u64,
    pub reverted: Option<bool>,
}

/// One check step for [`poll_for_tx_finality`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TxCheckOutcome {
    /// Clean chain answer: transaction is not in any block right now.
    NotInBlock,
    /// Clean chain answer: transaction is in `block` at chain `tip`.
    InBlock {
        block: u64,
        tip: u64,
        reverted: Option<bool>,
    },
    /// Transient RPC error: keep the previous observation unchanged and retry on the next tick.
    TransientError,
}

/// Poll a submitted transaction until it is included in a block at least `finality_depth` blocks
/// deep (`tip.saturating_sub(block) >= finality_depth`).
///
/// - Invokes `on_update` whenever the observed state changes (including when a transaction that
///   was included disappears because its block was un-done, returning to `Pending`).
/// - Never resends and never fails when a block is un-done; keeps polling until re-included and
///   final.
pub fn poll_for_tx_finality<E, F, U, S>(
    finality_depth: u64,
    mut check: F,
    mut on_update: U,
    mut sleep: S,
) -> Result<FinalizedTx, E>
where
    F: FnMut() -> Result<TxCheckOutcome, E>,
    U: FnMut(&TxChainObservation),
    S: FnMut(u64),
{
    let mut last: Option<TxChainObservation> = None;
    let mut attempt: usize = 0;
    loop {
        match check()? {
            TxCheckOutcome::NotInBlock => {
                let obs = TxChainObservation::Pending;
                if last.as_ref() != Some(&obs) {
                    on_update(&obs);
                    last = Some(obs);
                }
            }
            TxCheckOutcome::InBlock {
                block,
                tip,
                reverted,
            } => {
                let confirmations = tx_confirmations(block, tip);
                let obs = TxChainObservation::Included {
                    block,
                    tip,
                    confirmations,
                    reverted,
                };
                if last.as_ref() != Some(&obs) {
                    on_update(&obs);
                    last = Some(obs);
                }
                if confirmations >= finality_depth {
                    return Ok(FinalizedTx {
                        block,
                        tip,
                        reverted,
                    });
                }
            }
            TxCheckOutcome::TransientError => {}
        }
        sleep(poll_delay_secs(attempt));
        attempt = attempt.saturating_add(1);
    }
}

/// Polling backoff for waiting on a submitted transaction: 5 s, 10 s, then 15 s steady state.
pub fn poll_delay_secs(attempt: usize) -> u64 {
    match attempt {
        0 => 5,
        1 => 10,
        _ => TX_EXTRA_POLL_INTERVAL_SECS,
    }
}

/// Poll `check()` immediately and then indefinitely (backing off to every 15 s) until
/// `Ok(Some(value))` or `Err(e)`. Used by background wallet-folder sends so a submitted
/// transaction is never given up.
pub fn poll_for_tx_forever<T, E, F, S>(mut check: F, mut sleep: S) -> Result<T, E>
where
    F: FnMut() -> Result<Option<T>, E>,
    S: FnMut(u64),
{
    if let Some(found) = check()? {
        return Ok(found);
    }
    let mut attempt: usize = 0;
    loop {
        sleep(poll_delay_secs(attempt));
        attempt = attempt.saturating_add(1);
        if let Some(found) = check()? {
            return Ok(found);
        }
    }
}

/// Poll `check()` immediately and then up to `retries` more times, calling `sleep()` between
/// attempts, returning the first `Ok(Some(value))`, or `Ok(None)` if still not found.
pub fn poll_for_tx_until<T, E, F, S>(
    retries: usize,
    mut check: F,
    mut sleep: S,
) -> Result<Option<T>, E>
where
    F: FnMut() -> Result<Option<T>, E>,
    S: FnMut(),
{
    if let Some(found) = check()? {
        return Ok(Some(found));
    }
    for _ in 0..retries {
        sleep();
        if let Some(found) = check()? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// Read-only transaction status returned by `getTransaction` (used by `vesting show-tx <hash>`).
#[cfg(feature = "guard")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TxStatus {
    pub hash: String,
    pub block: u64,
    pub reverted: Option<bool>,
    pub timestamp: Option<u64>,
    pub accounts: Vec<String>,
}

/// Parse the JSON `result` of `getTransaction` (`[tx, block]` or `null`) into `(block, raw_tx)`.
#[cfg(feature = "guard")]
pub fn parse_get_transaction_result(
    result: &serde_json::Value,
) -> Result<Option<(serde_json::Value, u64)>, String> {
    if result.is_null() {
        return Ok(None);
    }
    let arr = result
        .as_array()
        .ok_or_else(|| format!("getTransaction: unexpected result shape: {result}"))?;
    if arr.len() < 2 {
        return Err(format!(
            "getTransaction: expected [tx, block], got {result}"
        ));
    }
    let block = arr[1]
        .as_u64()
        .ok_or_else(|| format!("getTransaction: expected integer block id, got {}", arr[1]))?;
    Ok(Some((arr[0].clone(), block)))
}

/// Query `getLastBlockId` on `rpc` (read-only, no wallet needed).
#[cfg(feature = "guard")]
pub fn fetch_last_block_id(rpc: &str) -> Result<u64, String> {
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getLastBlockId",
        "params": []
    });
    let text = ureq::post(rpc)
        .set("Content-Type", "application/json")
        .send_string(&request.to_string())
        .map_err(|e| format!("getLastBlockId: {e}"))?
        .into_string()
        .map_err(|e| format!("getLastBlockId: {e}"))?;
    let answer: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("getLastBlockId: {e}"))?;
    if let Some(err) = answer.get("error").filter(|v| !v.is_null()) {
        return Err(format!("getLastBlockId: {err}"));
    }
    answer
        .get("result")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| format!("getLastBlockId: expected block number, got {text:.200}"))
}

/// Query `getTransaction` on `rpc` (read-only, no wallet needed). Returns `Ok(None)` when the
/// transaction is not yet found in any block.
#[cfg(feature = "guard")]
pub fn fetch_tx_status(rpc: &str, hash: &str) -> Result<Option<TxStatus>, String> {
    let hash = hash.trim();
    if hash.is_empty() {
        return Err("transaction hash must not be empty".into());
    }
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getTransaction",
        "params": [hash]
    });
    let text = ureq::post(rpc)
        .set("Content-Type", "application/json")
        .send_string(&request.to_string())
        .map_err(|e| format!("getTransaction: {e}"))?
        .into_string()
        .map_err(|e| format!("getTransaction: {e}"))?;
    let answer: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("getTransaction: {e}"))?;
    if let Some(err) = answer.get("error").filter(|v| !v.is_null()) {
        let msg = err
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if msg.contains("not found") || msg.contains("unknown") {
            return Ok(None);
        }
        return Err(format!("getTransaction: {err}"));
    }
    let result = answer
        .get("result")
        .ok_or_else(|| format!("getTransaction: no result: {text:.200}"))?;
    let Some((_raw_tx, block)) = parse_get_transaction_result(result)? else {
        return Ok(None);
    };
    #[allow(unused_mut)]
    let mut reverted: Option<bool> = None;
    #[allow(unused_mut)]
    let mut timestamp: Option<u64> = None;
    #[allow(unused_mut)]
    let mut accounts: Vec<String> = Vec::new();
    #[cfg(feature = "lez")]
    {
        if let Ok((tx, _)) =
            serde_json::from_value::<(common::transaction::LeeTransaction, u64)>(result.clone())
        {
            let fmt_id = |id: lee_core::account::AccountId| {
                #[cfg(feature = "names")]
                {
                    crate::names::base58(&id.into_value())
                }
                #[cfg(not(feature = "names"))]
                {
                    hex::encode(id.into_value())
                }
            };
            accounts = match &tx {
                common::transaction::LeeTransaction::Public(t) => t
                    .affected_public_account_ids()
                    .into_iter()
                    .map(fmt_id)
                    .collect(),
                common::transaction::LeeTransaction::PrivacyPreserving(t) => t
                    .affected_public_account_ids()
                    .into_iter()
                    .map(fmt_id)
                    .collect(),
            };
            let tx_hash = tx.hash();
            // Best-effort block lookup for timestamp and reverted bit.
            let block_req = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "getBlock",
                "params": [block]
            });
            if let Ok(resp) = ureq::post(rpc)
                .set("Content-Type", "application/json")
                .send_string(&block_req.to_string())
            {
                if let Ok(btext) = resp.into_string() {
                    if let Ok(bval) = serde_json::from_str::<serde_json::Value>(&btext) {
                        if let Some(bres) = bval.get("result").filter(|v| !v.is_null()) {
                            if let Ok(blk) =
                                serde_json::from_value::<common::block::Block>(bres.clone())
                            {
                                timestamp = Some(blk.header.timestamp);
                                let pos = blk
                                    .body
                                    .transactions
                                    .iter()
                                    .position(|t| t.hash() == tx_hash);
                                reverted = Some(pos.is_some_and(|p| blk.body.is_reverted(p)));
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(Some(TxStatus {
        hash: hash.to_string(),
        block,
        reverted,
        timestamp,
        accounts,
    }))
}

/// Duration for which a synced `WalletCore` handle may be reused by read-only dry-run fee
/// estimates without repeating `WalletCore::new_update_chain`. Real writes always re-sync.
pub const WALLET_SYNC_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(15);

/// Stamp tracking whether a cached synced `WalletCore` is still fresh for a dry-run fee quote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletSyncStamp {
    pub synced_at: std::time::Instant,
    pub gas_limit: Option<u64>,
    pub storage_len: Option<u64>,
    pub storage_mtime: Option<std::time::SystemTime>,
}

impl WalletSyncStamp {
    /// True when the cached sync is younger than `ttl` and neither `gas_limit` nor the wallet's
    /// `storage.json` fingerprint changed on disk.
    pub fn is_fresh(
        &self,
        now: std::time::Instant,
        ttl: std::time::Duration,
        gas_limit: Option<u64>,
        storage_len: Option<u64>,
        storage_mtime: Option<std::time::SystemTime>,
    ) -> bool {
        now.saturating_duration_since(self.synced_at) < ttl
            && self.gas_limit == gas_limit
            && self.storage_len == storage_len
            && self.storage_mtime == storage_mtime
    }
}

/// Refuse a beneficiary address that nobody can sign for (V-05): the zero address, the
/// schedule's own account, or any of the program's own accounts (program, config PDA, token
/// program, ATA program, native token, or clock).
pub fn check_sink_beneficiary(
    beneficiary: [u8; 32],
    schedule_addr: Option<[u8; 32]>,
    program_accounts: &[[u8; 32]],
) -> Result<(), crate::BackendError> {
    if beneficiary == [0u8; 32] {
        return Err(crate::BackendError::Io(
            "beneficiary cannot be the zero address: nobody can sign for it and the funds would be locked permanently"
                .into(),
        ));
    }
    if schedule_addr == Some(beneficiary) {
        return Err(crate::BackendError::Io(
            "beneficiary cannot be the schedule's own account: nobody can sign for a schedule account and the funds would be locked permanently"
                .into(),
        ));
    }
    if program_accounts.contains(&beneficiary) {
        return Err(crate::BackendError::Io(
            "beneficiary cannot be one of the program's own accounts (program, config, token program, ATA program, or system program): funds would be locked permanently"
                .into(),
        ));
    }
    Ok(())
}

/// Refuse a claim destination that would permanently lock the claimed funds (V-05): the
/// schedule's own account or the zero address.
pub fn check_sink_claim_destination(
    destination: [u8; 32],
    schedule_addr: Option<[u8; 32]>,
) -> Result<(), crate::BackendError> {
    if destination == [0u8; 32] {
        return Err(crate::BackendError::Io(
            "claim destination cannot be the zero address: funds would be locked permanently"
                .into(),
        ));
    }
    if schedule_addr == Some(destination) {
        return Err(crate::BackendError::Io(
            "claim destination cannot be the schedule's own account: claiming to the schedule itself would consume the claim and lock the funds in escrow"
                .into(),
        ));
    }
    Ok(())
}

/// Parsed mode for `vesting wallet <args...>` (V-09): explicit wallet creation (`wallet init`)
/// versus forwarding to an already-existing wallet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum WalletInitArgs {
    Init { allow_empty_password: bool },
    Forward,
}

#[allow(dead_code)]
pub(crate) fn parse_wallet_init_args(args: &[String]) -> Result<WalletInitArgs, String> {
    if args.first().map(String::as_str) != Some("init") {
        return Ok(WalletInitArgs::Forward);
    }
    let mut allow_empty_password = false;
    for arg in &args[1..] {
        match arg.as_str() {
            "--allow-empty-password" => allow_empty_password = true,
            "-h" | "--help" => {
                return Err(
                    "usage: vesting --network <url> --wallet <dir> wallet init [--allow-empty-password]"
                        .into(),
                );
            }
            other => {
                return Err(format!(
                    "unknown argument for `wallet init`: {other} (only --allow-empty-password is supported)"
                ));
            }
        }
    }
    Ok(WalletInitArgs::Init {
        allow_empty_password,
    })
}

/// Plain error shown when `vesting wallet ...` is run against a folder that has no wallet yet.
/// Vest never creates a wallet implicitly (V-09).
#[allow(dead_code)]
pub(crate) fn missing_wallet_message(wallet_dir: &std::path::Path, sequencer: &str) -> String {
    format!(
        "no LEZ wallet found at {}: Vest will not create a wallet implicitly. \
         Create one explicitly with:\n  vesting --network {sequencer} --wallet {} wallet init\n\
         (This prints the recovery phrase once with a warning to write it down and asks for a password; \
         pass --allow-empty-password only if you deliberately want an unencrypted wallet.)",
        wallet_dir.display(),
        wallet_dir.display()
    )
}

/// Resolve the password for an explicit `wallet init` (V-09):
/// - empty passwords are refused unless `allow_empty` (`--allow-empty-password`) is set;
/// - non-empty `LEE_WALLET_PASSWORD` is accepted without prompting;
/// - otherwise an interactive terminal prompts for a non-empty password.
#[allow(dead_code)]
pub(crate) fn resolve_new_wallet_password<F>(
    allow_empty: bool,
    env_password: Option<String>,
    interactive: bool,
    prompt: F,
) -> Result<String, String>
where
    F: FnOnce() -> Result<String, String>,
{
    if let Some(pw) = env_password {
        if !pw.is_empty() {
            return Ok(pw);
        }
        if allow_empty {
            return Ok(String::new());
        }
        return Err(
            "refusing to create a wallet with an empty password (LEE_WALLET_PASSWORD is empty); \
             set a non-empty password or pass --allow-empty-password if you deliberately want an unencrypted wallet"
                .into(),
        );
    }
    if allow_empty {
        return Ok(String::new());
    }
    if interactive {
        let pw = prompt()?;
        if pw.is_empty() {
            return Err("empty password is not allowed without --allow-empty-password".into());
        }
        return Ok(pw);
    }
    Err(
        "no password provided for new wallet: run in a terminal to be prompted, \
         set LEE_WALLET_PASSWORD, or pass --allow-empty-password if you deliberately want an unencrypted wallet"
            .into(),
    )
}

/// Notice printed once by `wallet init` showing the recovery phrase and a clear warning (V-09).
#[allow(dead_code)]
pub(crate) fn format_wallet_init_notice(
    phrase: &str,
    wallet_dir: &std::path::Path,
    encrypted: bool,
) -> String {
    let lines = [
        format!("Created a new LEZ wallet at {}.", wallet_dir.display()),
        if encrypted {
            "Wallet encryption: enabled (password-protected).".to_string()
        } else {
            "WARNING: Wallet encryption is disabled (--allow-empty-password). Anyone who can read this folder can spend its funds.".to_string()
        },
        String::new(),
        "WARNING: Write down this recovery phrase now and store it safely offline.".to_string(),
        "It is shown ONLY ONCE and cannot be recovered if you lose this wallet folder:".to_string(),
        String::new(),
        format!("  {phrase}"),
        String::new(),
    ];
    lines.join("\n")
}

/// How long the wallet waits for a transaction to land: blocks polled, and retries on errors.
/// The official testnet makes a block a minute and its sequencers take turns, so inclusion can
/// take several minutes (the wallet's own defaults, 5 and 5, give up too early there).
#[cfg(feature = "lez")]
pub const SEQ_TX_POLL_MAX_BLOCKS: usize = 15;
#[cfg(feature = "lez")]
pub const SEQ_POLL_MAX_RETRIES: u64 = 15;

#[cfg(feature = "lez")]
mod backend_impl {
    use super::{
        derive_token_account, encode_ata_create, is_inclusion_timeout_error, poll_for_tx_forever,
        poll_for_tx_until, resolve_token_account, SubmittedTx, SEQ_POLL_MAX_RETRIES,
        SEQ_TX_POLL_MAX_BLOCKS, TX_EXTRA_POLL_ATTEMPTS, TX_EXTRA_POLL_INTERVAL_SECS,
        TX_EXTRA_POLL_TIMEOUT_SECS,
    };
    use crate::{Backend, BackendError, FeeEstimate, FeePayer, ScheduleId, TokenAccount};
    use lee::privacy_preserving_transaction::circuit::ProgramCatalog;
    use lee::program::Program;
    use lee_core::account::{AccountId, Actor};
    use lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID;
    use sequencer_service_rpc::SequencerClient;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use vesting_core::{Event, Schedule, Timestamp};
    use vesting_program::{
        clock, config_address, schedule_address, Asset, ConfigState, Instruction, NewSchedule,
        ScheduleState, Sponsor, CONFIG_STATE_TAG, CONFIG_VERSION,
    };
    use wallet::{
        config::{SequencerConnectionData, WalletConfigOverrides},
        program_facades::program_loader::ProgramLoader,
        utils::read_password,
        AccountIdentity, AccountMention, AsyncDelivery, DryRunReport, ExecutionFailureKind,
        WalletCore,
    };

    #[derive(serde::Serialize, serde::Deserialize, Default)]
    struct IdMap {
        next: ScheduleId,
        /// Local SDK id -> on-chain schedule account, hex.
        ids: BTreeMap<ScheduleId, String>,
        /// Schedules whose create timed out locally before confirmation; picked up by `list`
        /// once they exist on chain and promoted into `ids`.
        #[serde(default)]
        pending: BTreeMap<ScheduleId, String>,
        /// The nonce tag of this map's schedules (random per map, so two maps of the same creator
        /// never collide).
        #[serde(default)]
        tag: Option<String>,
    }

    /// What the last write did on chain.
    #[derive(Debug, Clone, Default)]
    pub struct LastTx {
        pub hash: String,
        pub block: u64,
        pub timestamp: u64,
        /// Actual network fee charged in base LEZ units when readable from the fee payer's
        /// balance delta across inclusion; `None` when not cleanly readable.
        pub fee_charged: Option<u128>,
    }

    /// A send's outcome: included on chain, or (dry run) the wallet's simulation report plus any
    /// SDK declared-credit refusal (reproducing the LEZ executor's rule on undeclared transfer
    /// destinations).
    enum Sent {
        Applied(LastTx),
        DryRun(Box<DryRunReport>, Option<String>),
    }

    fn declared_actors_from_mentions(accounts: &[AccountMention]) -> Vec<([u8; 32], [u8; 32])> {
        let mut out = Vec::with_capacity(accounts.len());
        for m in accounts {
            let acct = m.identity.account_id();
            let prog = m.program_account_id.into_value();
            out.push((acct.into_value(), prog));
            for opening in &m.address_openings {
                out.push((acct.blinded(opening).into_value(), prog));
            }
        }
        out
    }

    fn credited_asset(asset: Asset) -> super::CreditedAsset {
        let native_program = NATIVE_TOKEN_PROGRAM_ID.into_value();
        match asset {
            Asset::Native => super::CreditedAsset::Native { native_program },
            Asset::Token { program, .. } => super::CreditedAsset::Token {
                token_program: program.into_value(),
                native_program,
            },
        }
    }

    pub struct LezBackend {
        runtime: tokio::runtime::Runtime,
        wallet_config: PathBuf,
        wallet_storage: PathBuf,
        password: String,
        sequencer: url::Url,
        /// Pinned LEZ v0.4.1 zone ID for zone-bound signing and `getZoneId` verification.
        zone_id: Option<[u8; 32]>,
        program: AccountId,
        token_program: Option<AccountId>,
        ata_program: Option<AccountId>,
        sponsor: Option<Sponsor>,
        clock_elf: Option<PathBuf>,
        map_path: PathBuf,
        map: IdMap,
        pending: Option<(ScheduleId, Schedule)>,
        claim_target: Option<AccountId>,
        public_claim_target: Option<AccountId>,
        claim_as_of: Option<Timestamp>,
        caller: Option<[u8; 32]>,
        dry_run: bool,
        /// The report of the last dry-run send.
        dry_report: Option<Box<DryRunReport>>,
        /// Cached fee estimate from the last dry-run send so `estimate_fee` reuses it with 0 extra RPCs.
        dry_estimate: Option<FeeEstimate>,
        /// Deployed programs read for a transaction's catalog, kept 10 minutes: a claim summary
        /// and the claim after it would otherwise read every ELF segment twice.
        programs: std::sync::Mutex<BTreeMap<AccountId, (std::time::Instant, Program)>>,
        /// Schedule states read in the last 3 seconds (one refresh reads each once); forgotten
        /// after every transaction.
        reads: std::sync::Mutex<BTreeMap<AccountId, (std::time::Instant, Vec<u8>)>>,
        /// Cached write-once on-chain config PDA `(C, V)`.
        config_cache: std::sync::Mutex<Option<ConfigState>>,
        /// Recently synced `WalletCore` handle reused by dry-run fee estimates within
        /// `WALLET_SYNC_CACHE_TTL` so `Check claim` skips repeating `WalletCore::new_update_chain`
        /// right after opening a wallet or another recent sync. Real writes always invalidate and
        /// open a fresh synced wallet.
        cached_wallet:
            std::sync::Mutex<Option<(super::WalletSyncStamp, WalletCore<SequencerClient>)>>,
        caching: bool,
        gas_limit: Option<u64>,
        last: Option<LastTx>,
        /// Optional callback invoked the moment the sequencer accepts a transaction (before
        /// waiting for block inclusion).
        on_submitted: Option<std::sync::Arc<dyn Fn(SubmittedTx) + Send + Sync>>,
        /// When true (background app sends), poll indefinitely (backing off to 15 s) once a
        /// transaction is submitted; when false (CLI), stop after the 5-minute extended window.
        wait_forever: bool,
    }

    impl LezBackend {
        pub fn open(
            sequencer: &str,
            wallet_dir: &Path,
            program: [u8; 32],
            clock_elf: Option<PathBuf>,
            map_path: &Path,
        ) -> Result<Self, BackendError> {
            Self::open_with_password(sequencer, wallet_dir, program, clock_elf, map_path, None)
        }

        /// As [`LezBackend::open`], with the wallet's password given (an app has no terminal to
        /// prompt on). With `None`, an encrypted wallet needs the LEZ wallet's password variable,
        /// and is refused otherwise instead of prompting.
        pub fn open_with_password(
            sequencer: &str,
            wallet_dir: &Path,
            program: [u8; 32],
            clock_elf: Option<PathBuf>,
            map_path: &Path,
            password: Option<String>,
        ) -> Result<Self, BackendError> {
            let sequencer = url::Url::parse(sequencer)
                .map_err(|e| BackendError::Io(format!("--network: {e}")))?;
            if !matches!(sequencer.scheme(), "http" | "https") {
                return Err(BackendError::Io("--network must be an http(s) URL".into()));
            }
            let wallet_storage = wallet_dir.join("storage.json");
            if !wallet_storage.exists() {
                return Err(BackendError::Io(format!(
                    "no wallet at {}",
                    wallet_dir.display()
                )));
            }
            let password = match password {
                Some(password) => password,
                None => {
                    let encrypted = wallet::storage::Storage::is_encrypted(&wallet_storage)
                        .map_err(|e| BackendError::Io(e.to_string()))?;
                    let from_env = std::env::var(wallet::PASSWORD_ENV_VAR)
                        .map(|p| !p.is_empty())
                        .unwrap_or(false);
                    if encrypted
                        && !from_env
                        && !std::io::IsTerminal::is_terminal(&std::io::stdin())
                    {
                        return Err(BackendError::Io(
                            "the wallet is encrypted: give its password".into(),
                        ));
                    }
                    read_password(&wallet_storage)
                        .map_err(|e| BackendError::Io(e.to_string()))?
                        .to_string()
                }
            };
            let mut map: IdMap = match std::fs::read(map_path) {
                Ok(bytes) => serde_json::from_slice(&bytes)
                    .map_err(|e| BackendError::Decode(e.to_string()))?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => IdMap::default(),
                Err(error) => return Err(BackendError::Io(error.to_string())),
            };
            if map.tag.is_none() {
                map.tag = Some(hex::encode(&random32()?[..8]));
            }
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|e| BackendError::Io(e.to_string()))?;
            Ok(Self {
                runtime,
                wallet_config: wallet_dir.join("wallet_config.json"),
                wallet_storage,
                password,
                sequencer,
                zone_id: None,
                program: AccountId::new(program),
                token_program: None,
                ata_program: None,
                sponsor: None,
                clock_elf,
                map_path: map_path.to_path_buf(),
                map,
                pending: None,
                claim_target: None,
                public_claim_target: None,
                claim_as_of: None,
                caller: None,
                dry_run: false,
                dry_report: None,
                dry_estimate: None,
                programs: Default::default(),
                reads: Default::default(),
                config_cache: Default::default(),
                cached_wallet: Default::default(),
                caching: true,
                gas_limit: None,
                last: None,
                on_submitted: None,
                wait_forever: false,
            })
        }

        /// Whether the wallet folder's `storage.json` is encrypted (never prompts on stdin).
        pub fn wallet_is_encrypted(wallet_dir: &Path) -> Result<bool, BackendError> {
            let wallet_storage = wallet_dir.join("storage.json");
            if !wallet_storage.exists() {
                return Err(BackendError::Io(format!(
                    "no wallet at {}",
                    wallet_dir.display()
                )));
            }
            wallet::storage::Storage::is_encrypted(&wallet_storage)
                .map_err(|e| BackendError::Io(e.to_string()))
        }

        /// Measurements: turn the read caches (program catalog, schedule states, wallet sync) off.
        #[doc(hidden)]
        pub fn set_caching(&mut self, on: bool) {
            self.caching = on;
            self.programs.lock().map(|mut p| p.clear()).ok();
            self.reads.lock().map(|mut r| r.clear()).ok();
            self.config_cache.lock().map(|mut c| *c = None).ok();
            self.invalidate_wallet_cache();
        }

        /// Pin the LEZ v0.4.1 zone ID: passed to `WalletConfigOverrides.zone_id` for
        /// zone-bound signing and checked against `getZoneId` before sending.
        pub fn set_zone_id(&mut self, zone_id: [u8; 32]) {
            self.zone_id = Some(zone_id);
        }

        pub fn zone_id(&self) -> Option<[u8; 32]> {
            self.zone_id
        }

        /// Verify that the sequencer's `getZoneId` matches the pinned `zone_id` (when set).
        pub fn verify_zone(&self) -> Result<(), BackendError> {
            if let Some(expected) = self.zone_id {
                let served =
                    super::fetch_zone_id(self.sequencer.as_str()).map_err(BackendError::Io)?;
                if served != expected {
                    return Err(BackendError::Io(format!(
                        "{} serves zone {}, not {}: refusing to sign on the wrong zone",
                        self.sequencer,
                        hex::encode(served),
                        hex::encode(expected)
                    )));
                }
            }
            Ok(())
        }

        /// The 0.4 token program for token schedules (`--token` other than zero).
        pub fn set_token_program(&mut self, program: [u8; 32]) {
            self.token_program = Some(AccountId::new(program));
        }

        /// Logos's Associated Token Account (ATA) program (`programs.ata` in the network profile).
        pub fn set_ata_program(&mut self, program: [u8; 32]) {
            self.ata_program = Some(AccountId::new(program));
        }

        pub fn ata_program(&self) -> Option<[u8; 32]> {
            self.ata_program.map(AccountId::into_value)
        }

        /// Fee sponsorship of private claims for new token schedules.
        pub fn set_sponsor(&mut self, deposit: u128, per_claim: u128) {
            self.sponsor = Some(Sponsor { deposit, per_claim });
        }

        /// Clear any fee sponsorship set by [`Self::set_sponsor`].
        pub fn clear_sponsor(&mut self) {
            self.sponsor = None;
        }

        /// After a background worker writes to the wallet or id map: reload the id map from disk,
        /// clear cached schedule reads, and clear any per-create sponsor override.
        pub fn reload_after_external_write(&mut self) {
            if let Ok(bytes) = std::fs::read(&self.map_path) {
                if let Ok(map) = serde_json::from_slice::<IdMap>(&bytes) {
                    self.map = map;
                }
            }
            self.reads.lock().map(|mut r| r.clear()).ok();
            self.config_cache.lock().map(|mut c| *c = None).ok();
            self.invalidate_wallet_cache();
            self.sponsor = None;
        }

        /// Register a callback invoked the instant a transaction is accepted by the sequencer
        /// mempool (before waiting for block inclusion).
        pub fn set_on_submitted(
            &mut self,
            hook: Option<std::sync::Arc<dyn Fn(SubmittedTx) + Send + Sync>>,
        ) {
            self.on_submitted = hook;
        }

        /// When `true`, once a transaction has been submitted, keep polling `getTransaction`
        /// indefinitely (backing off to 15 s) instead of stopping after the 5-minute CLI window.
        pub fn set_wait_forever(&mut self, on: bool) {
            self.wait_forever = on;
        }

        /// Simulate writes only; each reports the wallet's dry-run (cycles, bytes, fee) as an error.
        pub fn set_dry_run(&mut self, on: bool) {
            self.dry_run = on;
        }

        /// The execution gas a public transaction declares at most (`None`: the wallet's default).
        pub fn set_gas_limit(&mut self, limit: Option<u64>) {
            if self.gas_limit != limit {
                self.gas_limit = limit;
                self.invalidate_wallet_cache();
            }
        }

        pub fn last_tx(&self) -> Option<&LastTx> {
            self.last.as_ref()
        }

        /// The on-chain account of a schedule id.
        pub fn address(&self, id: ScheduleId) -> Result<[u8; 32], BackendError> {
            Ok(self.address_of(id)?.into_value())
        }

        /// The on-chain 32-byte nonce stored in `ScheduleState` for `id`, reading from the warm
        /// 3-second RPC cache when available (0 extra RPCs right after `list_checked`).
        pub fn schedule_nonce(&self, id: ScheduleId) -> Option<[u8; 32]> {
            let address = self.address_of(id).ok()?;
            let chain = self.chain_state_rpc(address).ok()??;
            Some(chain.nonce)
        }

        /// The vesting program account id.
        pub fn program_id(&self) -> [u8; 32] {
            self.program.into_value()
        }

        /// The write-once config PDA address `C = config_address(&V)`.
        pub fn config_account(&self) -> [u8; 32] {
            config_address(&self.program).into_value()
        }

        fn rpc_client(&self) -> logos_rpc::Client {
            logos_rpc::Client::new(std::sync::Arc::new(logos_rpc::HttpTransport::new(
                self.sequencer.as_str(),
            )))
        }

        fn public_state_rpc(
            &self,
            account: AccountId,
            program: AccountId,
        ) -> Result<Vec<u8>, BackendError> {
            let client = self.rpc_client();
            match client.get_actor_state(&account.to_string(), &program.to_string()) {
                Ok(bytes) => Ok(bytes),
                Err(error) if error.to_string().contains("no state for the program") => {
                    Ok(Vec::new())
                }
                Err(error) => Err(BackendError::Io(format!("getAccountView: {error}"))),
            }
        }

        fn account_nonce_rpc(&self, account: AccountId) -> Option<u64> {
            let client = self.rpc_client();
            let value = client
                .get_account_view(&account.to_string(), &NATIVE_TOKEN_PROGRAM_ID.to_string())
                .ok()?;
            if value.is_null() {
                return Some(0);
            }
            value.get("nonce").and_then(serde_json::Value::as_u64)
        }

        /// Read the on-chain config PDA `(C, V)` directly via RPC without syncing `WalletCore`.
        /// Returns `Ok(None)` when uninitialized.
        pub fn on_chain_config(&self) -> Result<Option<ConfigState>, BackendError> {
            self.read_on_chain_config_rpc()
        }

        fn read_on_chain_config_rpc(&self) -> Result<Option<ConfigState>, BackendError> {
            if self.caching {
                if let Ok(guard) = self.config_cache.lock() {
                    if let Some(cfg) = *guard {
                        return Ok(Some(cfg));
                    }
                }
            }
            let bytes = self.public_state_rpc(config_address(&self.program), self.program)?;
            if bytes.is_empty() {
                return Ok(None);
            }
            let cfg: ConfigState = borsh::from_slice(&bytes)
                .map_err(|e| BackendError::Decode(format!("not a vesting config: {e}")))?;
            if cfg.tag != CONFIG_STATE_TAG || cfg.version != CONFIG_VERSION {
                return Err(BackendError::Decode(format!(
                    "unexpected vesting config (tag={}, version={})",
                    cfg.tag, cfg.version
                )));
            }
            if self.caching {
                if let Ok(mut guard) = self.config_cache.lock() {
                    *guard = Some(cfg);
                }
            }
            Ok(Some(cfg))
        }

        fn verify_token_program_rpc(&self, token_program: AccountId) -> Result<(), BackendError> {
            let cfg = self.read_on_chain_config_rpc()?.ok_or_else(|| {
                BackendError::Io(
                    "Vest only accepts tokens made with the network's token program (on-chain config is not initialized yet; run `vesting init-config`)."
                        .into(),
                )
            })?;
            if cfg.token_program != token_program {
                return Err(BackendError::Io(format!(
                    "Vest only accepts tokens made with the network's token program (canonical program is {}, got {}).",
                    cfg.token_program, token_program
                )));
            }
            if let Some(configured) = self.token_program {
                if configured != cfg.token_program {
                    return Err(BackendError::Io(format!(
                        "on-chain canonical token program {} does not match configured token program {}; refusing token operation.",
                        cfg.token_program, configured
                    )));
                }
            }
            Ok(())
        }

        fn read_on_chain_config(
            &self,
            _wallet: &WalletCore<SequencerClient>,
        ) -> Result<Option<ConfigState>, BackendError> {
            self.read_on_chain_config_rpc()
        }

        fn verify_token_program(
            &self,
            _wallet: &WalletCore<SequencerClient>,
            token_program: AccountId,
        ) -> Result<(), BackendError> {
            self.verify_token_program_rpc(token_program)
        }
        /// What InitConfig's signer should hold before it is sent: the fee reserve seen on LEZ v0.4.1 was
        /// 412,520, so this leaves room.
        const INIT_CONFIG_MIN_FEE: u128 = 1_000_000;

        /// Initialize the write-once config PDA `(C, V)` with `token_program`.
        ///
        /// Normally signed by the vesting program's own header key `(V, V)`; `as_account` exists
        /// so tests can prove that any other signer is rejected on-chain.
        pub fn init_config(
            &mut self,
            token_program: [u8; 32],
            payer: Option<[u8; 32]>,
            as_account: Option<[u8; 32]>,
        ) -> Result<[u8; 32], BackendError> {
            let signer = as_account.map(AccountId::new).unwrap_or(self.program);
            let cfg = config_address(&self.program);
            let wallet = self.wallet()?;
            let identity = Self::identity(&wallet, signer);
            let public_signer = !identity.is_private();
            let accounts = vec![
                identity.select_program_actor_state(self.program),
                Self::nosign(cfg, self.program),
            ];
            drop(wallet);
            // LEZ v0.4.1 charges a public transaction's fee to its signer, and InitConfig is signed by
            // the program account itself: `payer` only applies to a private signer. Say so before
            // the sequencer refuses a signer that holds nothing.
            if public_signer && !self.dry_run {
                let (held, _) = self.balances(signer.into_value(), None)?;
                if held < Self::INIT_CONFIG_MIN_FEE {
                    let who = signer.to_string();
                    return Err(BackendError::Io(format!(
                        "the program account {who} pays this transaction's fee and holds {held} LEZ. \
                         Send it about {min} LEZ first, for example: \
                         vesting wallet auth-transfer send --from Public/<your account> --to Public/{who} --amount {min}",
                        min = Self::INIT_CONFIG_MIN_FEE
                    )));
                }
            }
            let message = borsh::to_vec(&Instruction::InitConfig {
                token_program: AccountId::new(token_program),
            })
            .expect("borsh");
            self.runtime_send(
                accounts,
                message,
                vec![self.program],
                payer.map(AccountId::new),
                Some(0),
                &[],
            )?;
            Ok(cfg.into_value())
        }

        /// Load a schedule and its asset, failing closed if a token schedule's token program is not
        /// the canonical one pinned in `(C, V)`. Reads directly via RPC without syncing `WalletCore`.
        pub fn inspect_schedule(&self, id: ScheduleId) -> Result<(Schedule, Asset), BackendError> {
            let address = self.address_of(id)?;
            let chain = self
                .chain_state_rpc(address)?
                .ok_or(BackendError::NotFound(id))?;
            if let Asset::Token { program, .. } = chain.asset {
                self.verify_token_program_rpc(program)?;
            }
            let schedule = chain
                .schedule
                .ok_or_else(|| BackendError::Decode("schedule is being created".into()))?;
            Ok((schedule, chain.asset))
        }

        /// Check any locally pending schedule ids (from earlier timed-out creates) against the
        /// chain and promote any that now exist into `self.map.ids`, persisting the updated map.
        pub fn promote_pending(&mut self) -> usize {
            self.merge_disk_map();
            if self.map.pending.is_empty() {
                return 0;
            }
            let mut tracker = super::PendingScheduleTracker {
                next: self.map.next,
                ids: self.map.ids.clone(),
                pending: self.map.pending.clone(),
            };
            let promoted = tracker.promote_existing(|hex_addr| {
                let Ok(bytes) = hex::decode(hex_addr) else {
                    return false;
                };
                let Ok(arr): Result<[u8; 32], _> = bytes.try_into() else {
                    return false;
                };
                matches!(
                    self.chain_state_rpc(AccountId::new(arr)),
                    Ok(Some(chain)) if chain.schedule.is_some()
                )
            });
            if !promoted.is_empty() {
                self.map.next = tracker.next;
                self.map.ids = tracker.ids;
                self.map.pending = tracker.pending;
                let _ = self.persist();
            }
            promoted.len()
        }

        /// List known schedules, separating valid schedules from token schedules hidden because
        /// their token program is not canonical or `(C, V)` is uninitialized.
        /// Reads directly via JSON-RPC (no wallet sync) and uses JSON-RPC batches when supported.
        pub fn list_checked(
            &self,
        ) -> (
            Vec<(ScheduleId, Schedule, Asset)>,
            Vec<(ScheduleId, [u8; 32], String)>,
        ) {
            let mut valid = Vec::new();
            let mut hidden = Vec::new();
            let mut all_ids: Vec<ScheduleId> = self.map.ids.keys().copied().collect();
            for &id in self.map.pending.keys() {
                if !self.map.ids.contains_key(&id) {
                    all_ids.push(id);
                }
            }
            all_ids.sort_unstable();
            let entries: Vec<(ScheduleId, AccountId)> = all_ids
                .into_iter()
                .filter_map(|id| self.address_of(id).ok().map(|addr| (id, addr)))
                .collect();
            if entries.is_empty() {
                return (valid, hidden);
            }
            // Prefetch uncached entries in JSON-RPC batches of 10 when the endpoint supports it.
            let mut uncached: Vec<AccountId> = Vec::new();
            for &(_, address) in &entries {
                let fresh = self.reads.lock().ok().is_some_and(|reads| {
                    reads
                        .get(&address)
                        .is_some_and(|(at, _)| at.elapsed() < std::time::Duration::from_secs(3))
                });
                if !fresh {
                    uncached.push(address);
                }
            }
            if uncached.len() > 1 {
                let client = self.rpc_client();
                let prog_str = self.program.to_string();
                'batch: for chunk in uncached.chunks(10) {
                    let params: Vec<serde_json::Value> = chunk
                        .iter()
                        .map(|a| {
                            serde_json::json!([{
                                "account_id": a.to_string(),
                                "program_account_id": prog_str
                            }])
                        })
                        .collect();
                    match client.try_batch("getAccountView", &params) {
                        Ok(values) if values.len() == chunk.len() => {
                            let now = std::time::Instant::now();
                            for (addr, value) in chunk.iter().zip(values.iter()) {
                                let bytes =
                                    match logos_rpc::decode_actor_state_value(value, &prog_str) {
                                        Ok(b) => b,
                                        Err(e)
                                            if e.to_string()
                                                .contains("no state for the program") =>
                                        {
                                            Vec::new()
                                        }
                                        Err(_) => continue,
                                    };
                                if let (true, Ok(mut reads)) = (self.caching, self.reads.lock()) {
                                    reads.insert(*addr, (now, bytes));
                                }
                            }
                        }
                        _ => break 'batch,
                    }
                }
            }
            let mut cached_cfg: Option<Result<Option<ConfigState>, String>> = None;
            for (id, address) in entries {
                let Ok(Some(chain)) = self.chain_state_rpc(address) else {
                    continue;
                };
                let Some(schedule) = chain.schedule else {
                    continue;
                };
                if let Asset::Token { program, .. } = chain.asset {
                    let cfg_res = cached_cfg.get_or_insert_with(|| {
                        self.read_on_chain_config_rpc().map_err(|e| e.to_string())
                    });
                    match cfg_res {
                        Err(err) => {
                            hidden.push((
                                id,
                                address.into_value(),
                                format!("could not verify canonical token program: {err}"),
                            ));
                            continue;
                        }
                        Ok(None) => {
                            hidden.push((
                                id,
                                address.into_value(),
                                "Vest only accepts tokens made with the network's token program (config not initialized).".into(),
                            ));
                            continue;
                        }
                        Ok(Some(cfg)) => {
                            if cfg.token_program != program {
                                hidden.push((
                                    id,
                                    address.into_value(),
                                    format!(
                                        "Vest only accepts tokens made with the network's token program (schedule uses {}, canonical is {}).",
                                        program, cfg.token_program
                                    ),
                                ));
                                continue;
                            }
                            if let Some(configured) = self.token_program {
                                if configured != cfg.token_program {
                                    hidden.push((
                                        id,
                                        address.into_value(),
                                        format!(
                                            "on-chain canonical token program {} does not match configured token program {}.",
                                            cfg.token_program, configured
                                        ),
                                    ));
                                    continue;
                                }
                            }
                        }
                    }
                }
                valid.push((id, schedule, chain.asset));
            }
            (valid, hidden)
        }

        /// Snapshot of all `(local_id, account)` entries currently in this backend's id map (0 RPCs).
        pub fn id_map_entries(&self) -> Vec<(ScheduleId, [u8; 32])> {
            self.map
                .ids
                .keys()
                .filter_map(|&id| self.address_of(id).ok().map(|a| (id, a.into_value())))
                .collect()
        }

        /// Merge any externally persisted id-map entries from `self.map_path` into `self.map`
        /// so concurrent updates (e.g. a background send worker plus foreground `discover`) never
        /// lose entries.
        fn merge_disk_map(&mut self) {
            let Ok(bytes) = std::fs::read(&self.map_path) else {
                return;
            };
            let Ok(disk) = serde_json::from_slice::<IdMap>(&bytes) else {
                return;
            };
            if disk.next > self.map.next {
                self.map.next = disk.next;
            }
            for (id, hex_addr) in disk.ids {
                let already_known = self.map.ids.values().any(|v| v == &hex_addr);
                if !already_known && !self.map.ids.contains_key(&id) {
                    self.map.ids.insert(id, hex_addr.clone());
                }
                self.map.pending.remove(&id);
            }
            for (id, hex_addr) in disk.pending {
                let already_confirmed = self.map.ids.values().any(|v| v == &hex_addr);
                let already_pending = self.map.pending.values().any(|v| v == &hex_addr);
                if !already_confirmed
                    && !already_pending
                    && !self.map.ids.contains_key(&id)
                    && !self.map.pending.contains_key(&id)
                {
                    self.map.pending.insert(id, hex_addr);
                }
            }
            let max_id = self
                .map
                .ids
                .keys()
                .chain(self.map.pending.keys())
                .max()
                .copied();
            if let Some(max_id) = max_id {
                if self.map.next <= max_id {
                    self.map.next = max_id.saturating_add(1);
                }
            }
        }

        /// Assign local IDs to already-verified canonical schedule accounts from the chain scan
        /// with zero network reads, persisting the id map once if anything changed.
        pub fn register_known(&mut self, accounts: &[[u8; 32]]) -> Result<usize, BackendError> {
            self.merge_disk_map();
            let mut added = 0usize;
            for account in accounts {
                if self.id_of(account).is_some() {
                    continue;
                }
                let id = self.next_id();
                self.map.ids.insert(id, hex::encode(account));
                added += 1;
            }
            if added > 0 {
                self.persist()?;
            }
            Ok(added)
        }

        /// Record an existing schedule account under a local id (a beneficiary on another machine).
        /// An account already imported keeps its id; one that holds no schedule of this program
        /// (or a token schedule from a non-canonical token program) is refused before it gets one.
        /// Reads directly via JSON-RPC (no wallet sync).
        pub fn import(&mut self, account: [u8; 32]) -> Result<ScheduleId, BackendError> {
            self.import_with_state(account).map(|(id, _)| id)
        }

        /// Like [`Self::import`], also returning the decoded [`Schedule`] already read during
        /// import (zero extra RPC calls) when newly imported.
        pub fn import_with_state(
            &mut self,
            account: [u8; 32],
        ) -> Result<(ScheduleId, Option<Schedule>), BackendError> {
            self.merge_disk_map();
            let hex_addr = hex::encode(account);
            if let Some((&id, _)) = self.map.ids.iter().find(|(_, known)| **known == hex_addr) {
                return Ok((id, None));
            }
            let found = self.chain_state_rpc(AccountId::new(account))?;
            let Some(chain) = found.filter(|chain| chain.schedule.is_some()) else {
                return Err(BackendError::Io(format!(
                    "{} is not a schedule of this vesting program",
                    hex_addr
                )));
            };
            if let Asset::Token { program, .. } = chain.asset {
                self.verify_token_program_rpc(program)?;
            }
            let id = if let Some((&pending_id, _)) = self
                .map
                .pending
                .iter()
                .find(|(_, known)| **known == hex_addr)
            {
                self.map.pending.remove(&pending_id);
                pending_id
            } else {
                self.next_id()
            };
            self.map.ids.insert(id, hex_addr);
            if id >= self.map.next {
                self.map.next = id.saturating_add(1);
            }
            self.persist()?;
            Ok((id, chain.schedule))
        }

        /// The local id of an imported (or created, or pending) schedule account, when it has one.
        pub fn id_of(&self, account: &[u8; 32]) -> Option<ScheduleId> {
            let hex = hex::encode(account);
            self.map
                .ids
                .iter()
                .chain(self.map.pending.iter())
                .find(|(_, known)| **known == hex)
                .map(|(id, _)| *id)
        }

        fn storage_fingerprint(&self) -> (Option<u64>, Option<std::time::SystemTime>) {
            match std::fs::metadata(&self.wallet_storage) {
                Ok(meta) => (Some(meta.len()), meta.modified().ok()),
                Err(_) => (None, None),
            }
        }

        fn invalidate_wallet_cache(&self) {
            if let Ok(mut slot) = self.cached_wallet.lock() {
                *slot = None;
            }
        }

        fn wallet(&self) -> Result<WalletCore<SequencerClient>, BackendError> {
            self.invalidate_wallet_cache();
            let overrides = WalletConfigOverrides {
                sequencer: Some(SequencerConnectionData {
                    sequencer_addr: self.sequencer.clone(),
                    basic_auth: None,
                }),
                zone_id: Some(self.zone_id.map(sequencer_service_protocol::ZoneId)),
                gas_limit: self.gas_limit,
                seq_tx_poll_max_blocks: Some(SEQ_TX_POLL_MAX_BLOCKS),
                seq_poll_max_retries: Some(SEQ_POLL_MAX_RETRIES),
                ..WalletConfigOverrides::default()
            };
            let mut wallet = WalletCore::new_update_chain(
                self.wallet_config.clone(),
                self.wallet_storage.clone(),
                Some(overrides),
                &self.password,
            )
            .map_err(|error| BackendError::Io(error.to_string()))?;
            wallet.set_dry_run(self.dry_run);
            wallet.set_allow_revert(false);
            Ok(wallet)
        }

        /// Reuse a recently synced `WalletCore` handle for a read-only dry-run fee quote when the
        /// wallet was synced within `WALLET_SYNC_CACHE_TTL` and `storage.json` has not changed on
        /// disk; otherwise open and sync a fresh handle.
        fn wallet_for_dry_run(
            &self,
        ) -> Result<(WalletCore<SequencerClient>, super::WalletSyncStamp), BackendError> {
            let (len, mtime) = self.storage_fingerprint();
            let now = std::time::Instant::now();
            if self.caching {
                if let Ok(mut slot) = self.cached_wallet.lock() {
                    if let Some((stamp, mut wallet)) = slot.take() {
                        if stamp.is_fresh(
                            now,
                            super::WALLET_SYNC_CACHE_TTL,
                            self.gas_limit,
                            len,
                            mtime,
                        ) {
                            wallet.set_dry_run(self.dry_run);
                            wallet.set_allow_revert(false);
                            return Ok((wallet, stamp));
                        }
                    }
                }
            }
            let wallet = self.wallet()?;
            let (len_after, mtime_after) = self.storage_fingerprint();
            let stamp = super::WalletSyncStamp {
                synced_at: std::time::Instant::now(),
                gas_limit: self.gas_limit,
                storage_len: len_after,
                storage_mtime: mtime_after,
            };
            Ok((wallet, stamp))
        }

        fn return_dry_run_wallet(
            &self,
            wallet: WalletCore<SequencerClient>,
            stamp: super::WalletSyncStamp,
        ) {
            if !self.caching {
                return;
            }
            let (len, mtime) = self.storage_fingerprint();
            if !stamp.is_fresh(
                std::time::Instant::now(),
                super::WALLET_SYNC_CACHE_TTL,
                self.gas_limit,
                len,
                mtime,
            ) {
                return;
            }
            if let Ok(mut slot) = self.cached_wallet.lock() {
                *slot = Some((stamp, wallet));
            }
        }

        fn persist(&self) -> Result<(), BackendError> {
            let bytes = serde_json::to_vec_pretty(&self.map)
                .map_err(|e| BackendError::Decode(e.to_string()))?;
            if let Some(parent) = self.map_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| BackendError::Io(e.to_string()))?;
            }
            static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let tmp = self
                .map_path
                .with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
            std::fs::write(&tmp, bytes).map_err(|e| BackendError::Io(e.to_string()))?;
            std::fs::rename(&tmp, &self.map_path).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                BackendError::Io(e.to_string())
            })
        }

        fn nonce(&self, id: ScheduleId) -> [u8; 32] {
            let mut out = [0u8; 32];
            let tag = self.map.tag.as_deref().unwrap_or("sdk").as_bytes();
            let len = tag.len().min(24);
            out[..len].copy_from_slice(&tag[..len]);
            out[24..].copy_from_slice(&id.to_le_bytes());
            out
        }

        fn address_of(&self, id: ScheduleId) -> Result<AccountId, BackendError> {
            let hex = self
                .map
                .ids
                .get(&id)
                .or_else(|| self.map.pending.get(&id))
                .ok_or(BackendError::NotFound(id))?;
            let bytes: [u8; 32] = hex::decode(hex)
                .map_err(|e| BackendError::Decode(e.to_string()))?
                .try_into()
                .map_err(|_| BackendError::Decode("schedule address is not 32 bytes".into()))?;
            Ok(AccountId::new(bytes))
        }

        fn identity(wallet: &WalletCore<SequencerClient>, account: AccountId) -> AccountIdentity {
            if let Some(private) = wallet.resolve_private_account(account) {
                private
            } else if wallet.get_account_initial_key(account).is_some() {
                AccountIdentity::Public(account)
            } else {
                AccountIdentity::PublicNoSign(account)
            }
        }

        fn ensure_public_role(
            wallet: &WalletCore<SequencerClient>,
            account: AccountId,
            role: &str,
        ) -> Result<(), BackendError> {
            if wallet.resolve_private_account(account).is_some() {
                return Err(BackendError::Io(format!(
                    "{role}: a private account cannot hold a schedule role (clock-reading operations must be public); use a public address"
                )));
            }
            Ok(())
        }

        fn nosign(account: AccountId, program: AccountId) -> AccountMention {
            AccountIdentity::PublicNoSign(account).select_program_actor_state(program)
        }

        fn asset_of(&self, state: &Schedule) -> Result<Asset, BackendError> {
            if state.token == [0u8; 32] {
                return Ok(Asset::Native);
            }
            let program = self
                .token_program
                .ok_or_else(|| BackendError::Io("a token schedule needs --token-program".into()))?;
            Ok(Asset::Token {
                program,
                definition: AccountId::new(state.token),
            })
        }

        fn escrow_program(asset: Asset) -> AccountId {
            match asset {
                Asset::Native => NATIVE_TOKEN_PROGRAM_ID,
                Asset::Token { program, .. } => program,
            }
        }

        async fn public_state(
            wallet: &WalletCore<SequencerClient>,
            account: AccountId,
            program: AccountId,
        ) -> Result<Vec<u8>, BackendError> {
            let view = wallet
                .get_account_view(Actor::new(account, program))
                .await
                .map_err(|e| BackendError::Io(e.to_string()))?;
            Ok(view.map_or_else(Vec::new, |found| found.data.actor_state(program).to_vec()))
        }

        async fn public_native_balance(
            wallet: &WalletCore<SequencerClient>,
            account: AccountId,
        ) -> Option<u128> {
            if wallet.get_account_private(account).is_some() {
                return None;
            }
            let bytes = Self::public_state(wallet, account, NATIVE_TOKEN_PROGRAM_ID)
                .await
                .ok()?;
            if bytes.is_empty() {
                return Some(0);
            }
            lee_core::native_token::decode_balance(&bytes).ok()
        }

        fn chain_state_rpc(
            &self,
            address: AccountId,
        ) -> Result<Option<ScheduleState>, BackendError> {
            let fresh = self.reads.lock().ok().and_then(|reads| {
                reads
                    .get(&address)
                    .filter(|(at, _)| at.elapsed() < std::time::Duration::from_secs(3))
                    .map(|(_, bytes)| bytes.clone())
            });
            let bytes = match fresh {
                Some(bytes) => bytes,
                None => {
                    let bytes = self.public_state_rpc(address, self.program)?;
                    if let (true, Ok(mut reads)) = (self.caching, self.reads.lock()) {
                        reads.insert(address, (std::time::Instant::now(), bytes.clone()));
                    }
                    bytes
                }
            };
            if bytes.is_empty() {
                return Ok(None);
            }
            borsh::from_slice(&bytes)
                .map(Some)
                .map_err(|e| BackendError::Decode(format!("not a vesting schedule: {e}")))
        }

        fn chain_state(
            &self,
            _wallet: &WalletCore<SequencerClient>,
            address: AccountId,
        ) -> Result<Option<ScheduleState>, BackendError> {
            self.chain_state_rpc(address)
        }

        /// Process-wide 10-minute cache of deployed program ELFs keyed by `(sequencer, program_id)`
        /// so background send workers reuse ELFs already fetched by `pre_claim_summary` or earlier
        /// calls instead of re-downloading every ELF segment over RPC.
        fn shared_program_cache(
        ) -> &'static std::sync::Mutex<BTreeMap<(String, AccountId), (std::time::Instant, Program)>>
        {
            static CACHE: std::sync::OnceLock<
                std::sync::Mutex<BTreeMap<(String, AccountId), (std::time::Instant, Program)>>,
            > = std::sync::OnceLock::new();
            CACHE.get_or_init(Default::default)
        }

        async fn catalog(
            &self,
            wallet: &WalletCore<SequencerClient>,
            programs: &[AccountId],
        ) -> Result<ProgramCatalog, BackendError> {
            let seq_key = self.sequencer.to_string();
            let cached = |id: &AccountId| {
                let local = self.programs.lock().ok().and_then(|programs| {
                    programs
                        .get(id)
                        .filter(|(at, _)| at.elapsed() < std::time::Duration::from_secs(600))
                        .map(|(_, program)| program.clone())
                });
                if local.is_some() || !self.caching {
                    return local;
                }
                Self::shared_program_cache().lock().ok().and_then(|cache| {
                    cache
                        .get(&(seq_key.clone(), *id))
                        .filter(|(at, _)| at.elapsed() < std::time::Duration::from_secs(600))
                        .map(|(_, program)| program.clone())
                })
            };
            let keep = |id: AccountId, program: &Program| {
                if self.caching {
                    let now = std::time::Instant::now();
                    if let Ok(mut programs) = self.programs.lock() {
                        programs.insert(id, (now, program.clone()));
                    }
                    if let Ok(mut cache) = Self::shared_program_cache().lock() {
                        cache.insert((seq_key.clone(), id), (now, program.clone()));
                    }
                }
            };
            let mut entries = Vec::new();
            for program in programs {
                let deployed = match cached(program) {
                    Some(deployed) => deployed,
                    None => {
                        let deployed = ProgramLoader(wallet)
                            .program(*program)
                            .await
                            .map_err(|e| BackendError::Io(e.to_string()))?
                            .ok_or_else(|| {
                                BackendError::Io(format!("program {program} is not deployed"))
                            })?;
                        keep(*program, &deployed);
                        deployed
                    }
                };
                entries.push((*program, deployed));
            }
            // The clock is a builtin: a proven transaction that reaches it needs its ELF too.
            let clock_id = clock::clock_account_id();
            let clock_program = match cached(&clock_id) {
                Some(program) => Some(program),
                None => ProgramLoader(wallet)
                    .program(clock_id)
                    .await
                    .ok()
                    .flatten()
                    .inspect(|p| keep(clock_id, p)),
            };
            let clock_program = match clock_program {
                Some(program) => Some(program),
                None => match &self.clock_elf {
                    Some(path) => {
                        let bytes =
                            std::fs::read(path).map_err(|e| BackendError::Io(e.to_string()))?;
                        Some(
                            Program::new(bytes.into())
                                .map_err(|e| BackendError::Io(e.to_string()))?,
                        )
                    }
                    None => None,
                },
            };
            if let Some(program) = clock_program {
                entries.push((clock_id, program));
            }
            Ok(entries.into_iter().collect())
        }

        async fn send_with_wallet(
            &self,
            wallet: &mut WalletCore<SequencerClient>,
            accounts: Vec<AccountMention>,
            message: Vec<u8>,
            programs: Vec<AccountId>,
            fee_payer: Option<AccountId>,
            expected_non_fee_delta: Option<i128>,
            credits: &[super::CreditedActor],
        ) -> Result<Sent, BackendError> {
            self.verify_zone()?;
            let declared = declared_actors_from_mentions(&accounts);
            let credit_refusal = super::missing_declared_transfer_credits(&declared, credits);
            if !self.dry_run {
                super::check_declared_transfer_credits(&declared, credits)?;
            }
            wallet.set_dry_run(self.dry_run);
            wallet.set_allow_revert(false);
            let signer = accounts
                .iter()
                .find_map(|m| match m.identity {
                    AccountIdentity::Public(id) => Some(id),
                    _ => None,
                })
                .or(fee_payer);
            let payer_for_fee = fee_payer.or(signer);
            let balance_before = if !self.dry_run && expected_non_fee_delta.is_some() {
                match payer_for_fee {
                    Some(p) => Self::public_native_balance(wallet, p).await,
                    None => None,
                }
            } else {
                None
            };
            let nonce = if !self.dry_run {
                signer.and_then(|s| self.account_nonce_rpc(s))
            } else {
                None
            };
            let catalog = self.catalog(wallet, &programs).await?;
            let sent = wallet
                .send_tx_with_pre_check(
                    accounts,
                    0,
                    message,
                    &catalog,
                    None,
                    AsyncDelivery::default(),
                    fee_payer,
                    |_| Ok(()),
                )
                .await;
            let hash = match sent {
                Err(ExecutionFailureKind::DryRun(report)) => {
                    return Ok(Sent::DryRun(report, credit_refusal))
                }
                Err(error) => return Err(BackendError::Io(error.to_string())),
                Ok((hash, _)) => hash,
            };
            let hash_str = hash.to_string();
            eprintln!(
                "lez: tx {hash_str} submitted (signer {}, nonce {:?})",
                signer
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "private".into()),
                nonce
            );
            if let Some(cb) = &self.on_submitted {
                cb(SubmittedTx {
                    hash: hash_str.clone(),
                    signer: signer.map(AccountId::into_value),
                    nonce,
                });
            }
            let (transaction, block) = match wallet.poll_transaction(hash).await {
                Ok(found) => found,
                Err(_) if self.wait_forever => {
                    let rpc_url = self.sequencer.to_string();
                    let poll_hash = hash_str.clone();
                    eprintln!(
                        "lez: tx {hash_str} not yet included; polling indefinitely (backing off to every {}s)...",
                        TX_EXTRA_POLL_INTERVAL_SECS
                    );
                    tokio::task::spawn_blocking(move || {
                        poll_for_tx_forever(
                            || Self::fetch_tx_raw(&rpc_url, &poll_hash),
                            |secs| std::thread::sleep(std::time::Duration::from_secs(secs)),
                        )
                    })
                    .await
                    .map_err(|err| BackendError::Io(format!("tx poll task failed: {err}")))?
                    .map_err(BackendError::Io)?
                }
                Err(e) if is_inclusion_timeout_error(&e.to_string()) => {
                    let rpc_url = self.sequencer.to_string();
                    let poll_hash = hash_str.clone();
                    eprintln!(
                        "lez: tx {hash_str} not yet included; polling every {}s for up to {}s...",
                        TX_EXTRA_POLL_INTERVAL_SECS, TX_EXTRA_POLL_TIMEOUT_SECS
                    );
                    let found = tokio::task::spawn_blocking(move || {
                        poll_for_tx_until(
                            TX_EXTRA_POLL_ATTEMPTS,
                            || Self::fetch_tx_raw(&rpc_url, &poll_hash),
                            || {
                                std::thread::sleep(std::time::Duration::from_secs(
                                    TX_EXTRA_POLL_INTERVAL_SECS,
                                ))
                            },
                        )
                    })
                    .await
                    .map_err(|err| BackendError::Io(format!("tx poll task failed: {err}")))?
                    .map_err(BackendError::Io)?;
                    match found {
                        Some(pair) => pair,
                        None => {
                            return Err(BackendError::NotConfirmed { hash: hash_str });
                        }
                    }
                }
                Err(e) => return Err(BackendError::Io(format!("{hash_str} not included: {e}"))),
            };
            let block = wallet
                .get_block(block)
                .await
                .map_err(|e| BackendError::Io(e.to_string()))?
                .ok_or_else(|| BackendError::Io("block missing".into()))?;
            let position = block
                .body
                .transactions
                .iter()
                .position(|t| t.hash() == hash);
            let reverted = position.is_some_and(|p| block.body.is_reverted(p));
            if let common::transaction::LeeTransaction::PrivacyPreserving(tx) = &transaction {
                let mut index = wallet
                    .storage_mut()
                    .key_chain_mut()
                    .build_latest_nullifier_index();
                wallet.storage_mut().key_chain_mut().follow_transaction(
                    &tx.message,
                    reverted,
                    false,
                    &mut index,
                );
                wallet
                    .store_persistent_data()
                    .map_err(|e| BackendError::Io(e.to_string()))?;
            }
            if reverted {
                return Err(BackendError::Io(format!(
                    "transaction {hash_str} was included in block {} but reverted",
                    block.header.block_id
                )));
            }
            let balance_after = if balance_before.is_some() {
                match payer_for_fee {
                    Some(p) => Self::public_native_balance(wallet, p).await,
                    None => None,
                }
            } else {
                None
            };
            let fee_charged =
                super::compute_fee_charged(balance_before, balance_after, expected_non_fee_delta);
            eprintln!(
                "lez: tx {hash_str} applied in block {} (timestamp {}, fee_charged {:?})",
                block.header.block_id, block.header.timestamp, fee_charged
            );
            Ok(Sent::Applied(LastTx {
                hash: hash_str,
                block: block.header.block_id,
                timestamp: block.header.timestamp,
                fee_charged,
            }))
        }

        /// Best-effort single `getTransaction` poll during the extended 5-minute inclusion wait.
        /// Returns `Ok(None)` when not yet included (or on transient RPC error so polling keeps
        /// trying until the window expires), and `Ok(Some((tx, block)))` once found in a block.
        fn fetch_tx_raw(
            rpc: &str,
            hash: &str,
        ) -> Result<Option<(common::transaction::LeeTransaction, u64)>, String> {
            let request = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "getTransaction",
                "params": [hash]
            });
            let resp = match ureq::post(rpc)
                .set("Content-Type", "application/json")
                .send_string(&request.to_string())
            {
                Ok(resp) => resp,
                Err(_) => return Ok(None),
            };
            let Ok(text) = resp.into_string() else {
                return Ok(None);
            };
            let Ok(answer) = serde_json::from_str::<serde_json::Value>(&text) else {
                return Ok(None);
            };
            let Some(result) = answer.get("result").filter(|v| !v.is_null()) else {
                return Ok(None);
            };
            match serde_json::from_value::<(common::transaction::LeeTransaction, u64)>(
                result.clone(),
            ) {
                Ok(found) => Ok(Some(found)),
                Err(e) => Err(format!("getTransaction decode: {e}")),
            }
        }

        fn programs_for(&self, asset: Asset) -> Vec<AccountId> {
            match asset {
                Asset::Native => vec![self.program],
                Asset::Token { program, .. } => vec![self.program, program],
            }
        }

        fn new_schedule(
            &self,
            id: ScheduleId,
            state: &Schedule,
        ) -> Result<NewSchedule, BackendError> {
            let asset = self.asset_of(state)?;
            Ok(NewSchedule {
                nonce: self.nonce(id),
                beneficiary: AccountId::new(state.beneficiary),
                asset,
                total: state.total,
                kind: state.kind.clone(),
                cancelable: Some(state.cancelable),
                transferable: Some(state.transferable),
                cancel_authority: Some(AccountId::new(state.cancel_authority)),
                milestone_authority: Some(AccountId::new(state.milestone_authority)),
                sponsor: match asset {
                    Asset::Token { .. } => self.sponsor,
                    Asset::Native => None,
                },
            })
        }

        /// Simulate a transaction through an already-opened wallet (`dry_run = true`,
        /// `allow_revert = false`) without ever submitting it, returning the wallet's
        /// [`DryRunReport`]. Refuses before simulating if any credited transfer destination is not
        /// declared in `accounts`.
        async fn simulate_tx_with_wallet(
            &self,
            wallet: &mut WalletCore<SequencerClient>,
            accounts: Vec<AccountMention>,
            message: Vec<u8>,
            programs: Vec<AccountId>,
            fee_payer: Option<AccountId>,
            credits: &[super::CreditedActor],
        ) -> Result<Box<DryRunReport>, BackendError> {
            self.verify_zone()?;
            let declared = declared_actors_from_mentions(&accounts);
            super::check_declared_transfer_credits(&declared, credits)?;
            wallet.set_dry_run(true);
            wallet.set_allow_revert(false);
            let catalog = self.catalog(wallet, &programs).await?;
            let res = wallet
                .send_tx_with_pre_check(
                    accounts,
                    0,
                    message,
                    &catalog,
                    None,
                    AsyncDelivery::default(),
                    fee_payer,
                    |_| Ok(()),
                )
                .await;
            wallet.set_dry_run(self.dry_run);
            match res {
                Err(ExecutionFailureKind::DryRun(report)) => Ok(report),
                Err(error) => Err(BackendError::Io(error.to_string())),
                Ok(_) => Err(BackendError::Io(
                    "simulation unexpectedly did not return a dry-run report".into(),
                )),
            }
        }

        /// Build the accounts, serialized instruction, program list, and expected transfer credits
        /// for a Create transaction using an already-opened wallet handle.
        #[allow(clippy::type_complexity)]
        fn build_create_tx_with_wallet(
            &self,
            wallet: &WalletCore<SequencerClient>,
            items: &[(ScheduleId, Schedule)],
        ) -> Result<
            (
                Vec<AccountMention>,
                Vec<u8>,
                Vec<AccountId>,
                Vec<super::CreditedActor>,
            ),
            BackendError,
        > {
            let creator = AccountId::new(
                items
                    .first()
                    .ok_or_else(|| BackendError::Io("empty batch".into()))?
                    .1
                    .creator,
            );
            Self::ensure_public_role(wallet, creator, "creator")?;
            let mut schedules = Vec::new();
            let mut credit_specs = Vec::with_capacity(items.len());
            let mut accounts =
                vec![Self::identity(wallet, creator).select_program_actor_state(self.program)];
            let mut seen_escrows = Vec::new();
            let mut batch_token_program: Option<AccountId> = None;
            for (id, state) in items {
                if AccountId::new(state.creator) != creator {
                    return Err(BackendError::Io("a batch has one creator".into()));
                }
                Self::ensure_public_role(wallet, AccountId::new(state.beneficiary), "beneficiary")?;
                Self::ensure_public_role(
                    wallet,
                    AccountId::new(state.cancel_authority),
                    "cancel_authority",
                )?;
                Self::ensure_public_role(
                    wallet,
                    AccountId::new(state.milestone_authority),
                    "milestone_authority",
                )?;
                let n = self.new_schedule(*id, state)?;
                if let Asset::Token {
                    program,
                    definition,
                } = n.asset
                {
                    if definition == AccountId::default() {
                        return Err(BackendError::Io(
                            "Invalid token definition: a token schedule needs a non-zero token definition address."
                                .into(),
                        ));
                    }
                    match batch_token_program {
                        None => batch_token_program = Some(program),
                        Some(prev) if prev == program => {}
                        Some(_) => {
                            return Err(BackendError::Io(
                                "Vest only accepts tokens made with the network's token program (cannot mix token programs in one batch)."
                                    .into(),
                            ))
                        }
                    }
                }
                let address = schedule_address(&self.program, &creator, &n.nonce);
                let escrow = Self::escrow_program(n.asset);
                if !seen_escrows.contains(&n.asset) {
                    accounts
                        .push(Self::identity(wallet, creator).select_program_actor_state(escrow));
                    if let Asset::Token {
                        program,
                        definition,
                    } = n.asset
                    {
                        accounts.push(Self::nosign(definition, program));
                        if n.sponsor.is_some() {
                            accounts.push(
                                Self::identity(wallet, creator)
                                    .select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID),
                            );
                        }
                    }
                    seen_escrows.push(n.asset);
                }
                accounts.push(Self::nosign(address, self.program));
                accounts.push(Self::nosign(address, escrow));
                if n.sponsor.is_some() {
                    accounts.push(Self::nosign(address, NATIVE_TOKEN_PROGRAM_ID));
                }
                credit_specs.push((
                    address.into_value(),
                    credited_asset(n.asset),
                    n.total,
                    n.sponsor.map_or(0, |sp| sp.deposit),
                ));
                schedules.push(n);
            }
            if let Some(program) = batch_token_program {
                self.verify_token_program(wallet, program)?;
                accounts.push(Self::nosign(config_address(&self.program), self.program));
            }
            accounts.push(Self::nosign(
                clock::CLOCK_PROGRAM_ACCOUNT_ID,
                clock::clock_account_id(),
            ));
            let mut programs = vec![self.program];
            for asset in &seen_escrows {
                if let Asset::Token { program, .. } = asset {
                    if !programs.contains(program) {
                        programs.push(*program);
                    }
                }
            }
            // A native and a sponsored token schedule both mention the creator's native LEZ (two
            // definitions of one token program its holding): the wallet refuses a repeated actor.
            dedup_mentions(&mut accounts);
            let credits = super::credits_for_create(&credit_specs);
            let message = borsh::to_vec(&Instruction::Create { schedules }).expect("borsh");
            Ok((accounts, message, programs, credits))
        }

        /// Roll back any in-memory `self.map.next` increments for schedule ids that were never
        /// committed to `self.map.ids` (e.g., failed send, dry run, or unconfirmed timeout).
        fn rollback_uncommitted_ids(&mut self, items: &[(ScheduleId, Schedule)]) {
            if let Some(min_id) = items.iter().map(|(id, _)| *id).min() {
                if items.iter().all(|(id, _)| {
                    !self.map.ids.contains_key(id) && !self.map.pending.contains_key(id)
                }) {
                    let floor = self
                        .map
                        .ids
                        .keys()
                        .chain(self.map.pending.keys())
                        .max()
                        .map_or(0, |max| max + 1);
                    self.map.next = self.map.next.min(min_id.max(floor));
                }
            }
        }

        /// Known program and system accounts that must never be named as a schedule beneficiary (V-05).
        fn own_program_accounts(&self) -> Vec<[u8; 32]> {
            let mut accounts = vec![
                self.program.into_value(),
                config_address(&self.program).into_value(),
                NATIVE_TOKEN_PROGRAM_ID.into_value(),
                clock::CLOCK_PROGRAM_ACCOUNT_ID.into_value(),
                clock::clock_account_id().into_value(),
            ];
            if let Some(tp) = self.token_program {
                accounts.push(tp.into_value());
            }
            if let Some(ata) = self.ata_program {
                accounts.push(ata.into_value());
            }
            accounts
        }

        /// One Create transaction for every item (all from the same creator).
        ///
        /// When `preflight_batch` is true and not in `--dry-run` mode, simulates the batch first
        /// and refuses to send if the simulation reverts (preventing a ~80M fee burn on a reverted
        /// public batch). Reuses a single opened `WalletCore` handle throughout.
        fn send_create(
            &mut self,
            items: &[(ScheduleId, Schedule)],
            preflight_batch: bool,
        ) -> Result<(), BackendError> {
            let mut wallet_opt: Option<WalletCore<SequencerClient>> = None;
            self.send_create_with_opt_wallet(items, preflight_batch, &mut wallet_opt)
        }

        fn send_create_with_opt_wallet(
            &mut self,
            items: &[(ScheduleId, Schedule)],
            preflight_batch: bool,
            wallet_slot: &mut Option<WalletCore<SequencerClient>>,
        ) -> Result<(), BackendError> {
            let result = (|| -> Result<(), BackendError> {
                if items.len() > crate::MAX_TOKEN_BATCH
                    && items.iter().any(|(_, s)| s.token != [0u8; 32])
                {
                    return Err(BackendError::Io(crate::MAX_TOKEN_BATCH_MSG.into()));
                }
                // Catch an already-existing schedule on chain before simulating so a re-sent
                // create (after a timed-out send that landed) never triggers a raw program panic.
                let target_addrs: Vec<(AccountId, String)> = items
                    .iter()
                    .map(|(id, state)| {
                        let addr = schedule_address(
                            &self.program,
                            &AccountId::new(state.creator),
                            &self.nonce(*id),
                        );
                        (addr, addr.to_string())
                    })
                    .collect();
                let program_accounts = self.own_program_accounts();
                for ((_, state), (addr, _)) in items.iter().zip(target_addrs.iter()) {
                    super::check_sink_beneficiary(
                        state.beneficiary,
                        Some(addr.into_value()),
                        &program_accounts,
                    )?;
                }
                let addr_strings: Vec<String> =
                    target_addrs.iter().map(|(_, s)| s.clone()).collect();
                let mut idx = 0usize;
                super::check_create_schedules_not_on_chain(&addr_strings, |_| {
                    let (addr, _) = target_addrs[idx];
                    idx += 1;
                    let bytes = self.public_state_rpc(addr, self.program)?;
                    Ok(!bytes.is_empty())
                })?;
                if wallet_slot.is_none() {
                    *wallet_slot = Some(self.wallet()?);
                }
                let wallet = wallet_slot.as_mut().expect("wallet initialized above");
                if preflight_batch && !self.dry_run {
                    let (sim_accounts, sim_message, sim_programs, sim_credits) =
                        self.build_create_tx_with_wallet(wallet, items)?;
                    let report = self.runtime.block_on(self.simulate_tx_with_wallet(
                        wallet,
                        sim_accounts,
                        sim_message,
                        sim_programs,
                        None,
                        &sim_credits,
                    ))?;
                    let revert_reason = match report.as_ref() {
                        DryRunReport::Public { revert_reason, .. } => revert_reason.as_deref(),
                        DryRunReport::Private { .. } => None,
                    };
                    super::check_batch_simulation_revert(items.len(), revert_reason)?;
                    let estimate = self.fee_estimate_with_wallet(wallet, &report)?;
                    super::check_fee_reserve(&estimate)?;
                }
                let (accounts, message, programs, credits) =
                    self.build_create_tx_with_wallet(wallet, items)?;
                let mut native_spent: u128 = 0;
                let mut overflow = false;
                for (_, s) in items {
                    let add = if s.token == [0u8; 32] {
                        s.total
                    } else {
                        self.sponsor.map_or(0, |sp| sp.deposit)
                    };
                    match native_spent.checked_add(add) {
                        Some(v) => native_spent = v,
                        None => overflow = true,
                    }
                }
                let non_fee_delta = if overflow {
                    None
                } else {
                    i128::try_from(native_spent).ok().map(|v| -v)
                };
                self.runtime_send_with_wallet(
                    wallet,
                    accounts,
                    message,
                    programs,
                    None,
                    non_fee_delta,
                    &credits,
                )?;
                Ok(())
            })();
            if let Err(err) = result {
                let timed_out = matches!(err, BackendError::NotConfirmed { .. })
                    || super::is_inclusion_timeout_error(&err.to_string());
                if timed_out && !self.dry_run {
                    // The transaction was submitted and may still land on chain: record the
                    // schedule id(s) locally as pending so a later `list` picks them up once they
                    // exist and a subsequent `create` never reuses their nonce.
                    let pending_entries: Vec<(ScheduleId, String)> = items
                        .iter()
                        .map(|(id, state)| {
                            let address = schedule_address(
                                &self.program,
                                &AccountId::new(state.creator),
                                &self.nonce(*id),
                            );
                            (*id, hex::encode(address.value()))
                        })
                        .collect();
                    let mut tracker = super::PendingScheduleTracker {
                        next: self.map.next,
                        ids: self.map.ids.clone(),
                        pending: self.map.pending.clone(),
                    };
                    tracker.record_pending(&pending_entries);
                    self.map.next = tracker.next;
                    self.map.pending = tracker.pending;
                    let _ = self.persist();
                } else {
                    self.rollback_uncommitted_ids(items);
                }
                return Err(err);
            }
            if !self.dry_run {
                for (id, state) in items {
                    let address = schedule_address(
                        &self.program,
                        &AccountId::new(state.creator),
                        &self.nonce(*id),
                    );
                    self.map.ids.insert(*id, hex::encode(address.value()));
                    if *id >= self.map.next {
                        self.map.next = id.saturating_add(1);
                    }
                }
                self.persist()?;
            } else {
                self.rollback_uncommitted_ids(items);
            }
            Ok(())
        }

        fn runtime_send(
            &mut self,
            accounts: Vec<AccountMention>,
            message: Vec<u8>,
            programs: Vec<AccountId>,
            fee_payer: Option<AccountId>,
            expected_non_fee_delta: Option<i128>,
            credits: &[super::CreditedActor],
        ) -> Result<(), BackendError> {
            let mut wallet = self.wallet()?;
            self.runtime_send_with_wallet(
                &mut wallet,
                accounts,
                message,
                programs,
                fee_payer,
                expected_non_fee_delta,
                credits,
            )
        }

        #[allow(clippy::too_many_arguments)]
        fn runtime_send_with_wallet(
            &mut self,
            wallet: &mut WalletCore<SequencerClient>,
            accounts: Vec<AccountMention>,
            message: Vec<u8>,
            programs: Vec<AccountId>,
            fee_payer: Option<AccountId>,
            expected_non_fee_delta: Option<i128>,
            credits: &[super::CreditedActor],
        ) -> Result<(), BackendError> {
            let sent = self.runtime.block_on(self.send_with_wallet(
                wallet,
                accounts,
                message,
                programs,
                fee_payer,
                expected_non_fee_delta,
                credits,
            ))?;
            match sent {
                Sent::Applied(last) => {
                    self.last = Some(last);
                    self.invalidate_wallet_cache();
                    if let Ok(mut reads) = self.reads.lock() {
                        reads.clear();
                    }
                    Ok(())
                }
                // A dry run is not a write: return `BackendError::DryRun` so the CLI prints it
                // as a normal report (exit 0) instead of under "backend I/O error: dry run:".
                // Check both declared transfer credits (reproducing the LEZ executor's rule) and
                // the payer's balance against the fee reserve so `--dry-run` never says
                // `action: applies` when the chain would refuse or revert the transaction.
                Sent::DryRun(report, credit_refusal) => {
                    let mut estimate = self.fee_estimate_with_wallet(wallet, &report).ok();
                    let mut raw = report.to_string();
                    if let Some(ref reason) = credit_refusal {
                        if let Some(est) = estimate.as_mut() {
                            if est.revert_reason.is_none() {
                                est.revert_reason = Some(reason.clone());
                            }
                        }
                        raw = super::rewrite_dry_run_report_with_credit_refusal(&raw, reason);
                    }
                    let text = match &estimate {
                        Some(est) => super::annotate_dry_run_report(&raw, est),
                        None => raw,
                    };
                    self.dry_estimate = estimate;
                    self.dry_report = Some(report);
                    Err(BackendError::DryRun(text))
                }
            }
        }

        /// The fee estimate of a dry-run report using an already-opened wallet handle (0 extra
        /// wallet syncs): who pays, and their pre-existing native balance.
        fn fee_estimate_with_wallet(
            &self,
            wallet: &WalletCore<SequencerClient>,
            report: &DryRunReport,
        ) -> Result<FeeEstimate, BackendError> {
            match report {
                DryRunReport::Public {
                    fee,
                    fee_at_head,
                    reserve_at_head,
                    revert_reason,
                    ..
                } => Ok(FeeEstimate {
                    fee: *fee_at_head,
                    reserve: *reserve_at_head,
                    payer: FeePayer::Caller,
                    available: Some(self.balances_with_wallet(wallet, fee.payer, None)?.0),
                    revert_reason: revert_reason.clone(),
                }),
                DryRunReport::Private {
                    fee, fee_at_head, ..
                } => {
                    // LEZ v0.4.1: a private transaction's fee must come from a pre-existing
                    // balance of the fee payer chosen by WalletCore (either a pre-funded private
                    // account or the public beneficiary caller), never from what the claim brings.
                    let is_private_payer = wallet.get_account_private(fee.payer).is_some();
                    let held = self.balances_with_wallet(wallet, fee.payer, None)?.0;
                    Ok(FeeEstimate::for_private_claim(
                        *fee_at_head,
                        fee.reserve,
                        is_private_payer,
                        held,
                    ))
                }
            }
        }

        /// The transaction for a transition of an existing schedule.
        fn send_op(
            &mut self,
            id: ScheduleId,
            state: &Schedule,
            event: &Event,
        ) -> Result<(), BackendError> {
            let mut wallet_opt: Option<WalletCore<SequencerClient>> = None;
            self.send_op_with_opt_wallet(id, state, event, &mut wallet_opt)
        }

        fn send_op_with_opt_wallet(
            &mut self,
            id: ScheduleId,
            state: &Schedule,
            event: &Event,
            wallet_slot: &mut Option<WalletCore<SequencerClient>>,
        ) -> Result<(), BackendError> {
            let public_target = self.public_claim_target.take();
            let claim_target = self.claim_target.take();
            let claim_as_of = self.claim_as_of.take();
            let queued_caller = self.caller.take();
            let address = self.address_of(id)?;
            if let Event::Claimed {
                to_private: false, ..
            } = event
            {
                let planned_dest = public_target
                    .map(AccountId::into_value)
                    .unwrap_or(state.beneficiary);
                super::check_sink_claim_destination(planned_dest, Some(address.into_value()))?;
            }
            if let Event::BeneficiaryTransferred { new, .. } = event {
                let program_accounts = self.own_program_accounts();
                super::check_sink_beneficiary(*new, Some(address.into_value()), &program_accounts)?;
            }
            if wallet_slot.is_none() {
                *wallet_slot = Some(self.wallet()?);
            }
            let wallet = wallet_slot.as_mut().expect("wallet initialized above");
            let chain = self
                .chain_state(wallet, address)?
                .ok_or(BackendError::NotFound(id))?;
            let asset = chain.asset;
            let escrow = Self::escrow_program(asset);
            let caller = queued_caller
                .map(AccountId::new)
                .unwrap_or_else(|| AccountId::new(state.beneficiary));
            Self::ensure_public_role(wallet, caller, "caller")?;
            let mut accounts = vec![
                Self::identity(wallet, caller).select_program_actor_state(self.program),
                Self::nosign(address, self.program),
                Self::nosign(address, escrow),
            ];
            if matches!(event, Event::Claimed { .. } | Event::Cancelled { .. }) {
                if let Asset::Token { program, .. } = asset {
                    self.verify_token_program(wallet, program)?;
                    accounts.push(Self::nosign(config_address(&self.program), self.program));
                }
            }
            let clock_mention =
                Self::nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock::clock_account_id());
            let fee_payer = None;
            let instruction = match event {
                Event::Claimed { to_private, at, .. } => {
                    // The queued targets were already taken at the top of `send_op` so an early
                    // error can never leave a stale target behind. Private claims resolve via
                    // `resolve_claim_destination` (PR3); public claims go to `public_target`
                    // when explicitly set (e.g., a token's dedicated account), else the
                    // beneficiary's own account.
                    let (target, private) = super::resolve_claim_destination(
                        *to_private,
                        AccountId::new(state.beneficiary),
                        claim_target,
                        |t| wallet.resolve_private_account(t),
                    )?;
                    let destination = match private {
                        Some(identity) => {
                            let opening = random32()?;
                            let alias = target.blinded(&opening);
                            // A token claim initializes the alias's holding, which the account must
                            // authorize; a native claim only receives.
                            let authorizes = matches!(asset, Asset::Token { .. });
                            let mut mention = identity.clone().select_program_actor_state(escrow);
                            if !authorizes {
                                mention = mention.without_authorization();
                            }
                            mention.address_openings.insert(opening);
                            accounts.push(mention);
                            if let Asset::Token {
                                program,
                                definition,
                            } = asset
                            {
                                accounts.push(Self::nosign(definition, program));
                                let mut native =
                                    identity.select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID);
                                native.address_openings.insert(opening);
                                accounts.push(native);
                                accounts.push(Self::nosign(address, NATIVE_TOKEN_PROGRAM_ID));
                            }
                            // LEZ v0.4.1: a named private payer must hold the fee before the
                            // transaction (its public part can fail, so the fee must come from its
                            // note). Unnamed, the wallet takes a private account that holds it, or
                            // else the public signer (the beneficiary claiming) pays the fee: the
                            // wallet reads that payer's balance from its native actor, so the
                            // transaction names it.
                            let _ = target;
                            if wallet.resolve_private_account(caller).is_none() {
                                accounts.push(
                                    Self::identity(wallet, caller)
                                        .select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID),
                                );
                            }
                            alias
                        }
                        None => {
                            let dest = match public_target {
                                Some(dest) => {
                                    Self::ensure_public_role(wallet, dest, "destination")?;
                                    dest
                                }
                                None => target,
                            };
                            super::check_sink_claim_destination(
                                dest.into_value(),
                                Some(address.into_value()),
                            )?;
                            if dest == caller {
                                accounts.push(
                                    Self::identity(wallet, dest).select_program_actor_state(escrow),
                                );
                            } else {
                                accounts.push(Self::nosign(dest, escrow));
                            }
                            dest
                        }
                    };
                    let as_of = claim_as_of.map_or(*at, |now| now.min(*at));
                    Instruction::ClaimAsOf {
                        schedule: address,
                        to: destination,
                        to_private: *to_private,
                        as_of,
                    }
                }
                Event::Cancelled { .. } => {
                    let creator = AccountId::new(state.creator);
                    accounts
                        .push(Self::identity(wallet, creator).select_program_actor_state(escrow));
                    if chain.float > 0 {
                        accounts.push(Self::nosign(address, NATIVE_TOKEN_PROGRAM_ID));
                        accounts.push(
                            Self::identity(wallet, creator)
                                .select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID),
                        );
                    }
                    accounts.push(clock_mention);
                    Instruction::Cancel { schedule: address }
                }
                Event::MadeIrrevocable { .. } => {
                    accounts.push(clock_mention);
                    Instruction::MakeIrrevocable { schedule: address }
                }
                Event::MilestoneSignalled { index, .. } => {
                    accounts.push(clock_mention);
                    Instruction::SignalMilestone {
                        schedule: address,
                        index: u32::from(*index),
                    }
                }
                Event::BeneficiaryTransferred { new, .. } => {
                    Self::ensure_public_role(wallet, AccountId::new(*new), "new_beneficiary")?;
                    accounts.push(clock_mention);
                    Instruction::TransferBeneficiary {
                        schedule: address,
                        new_beneficiary: AccountId::new(*new),
                    }
                }
                Event::Created { .. } => unreachable!("created schedules go through send_create"),
                Event::FloatToppedUp { .. }
                | Event::FloatWithdrawn { .. }
                | Event::FloatDrawn { .. }
                | Event::FloatRefunded { .. } => {
                    unreachable!("float operations go through top_up_float / withdraw_float")
                }
            };
            // A claim that empties the schedule returns the unused float to the creator.
            if matches!(event, Event::Claimed { .. }) && chain.float > 0 {
                accounts.push(Self::nosign(address, NATIVE_TOKEN_PROGRAM_ID));
                let creator = AccountId::new(state.creator);
                accounts.push(
                    Self::identity(wallet, creator)
                        .without_signing()
                        .select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID),
                );
            }
            dedup_mentions(&mut accounts);
            let claimable_ever = state
                .cancelled
                .as_ref()
                .map_or(state.total, |c| c.vested_at_cancel);
            let will_empty_schedule = state.claimed >= claimable_ever;
            let credits = match (&instruction, event) {
                (
                    Instruction::ClaimAsOf { to, to_private, .. }
                    | Instruction::Claim { to, to_private, .. },
                    Event::Claimed { amount, .. },
                ) => super::credits_for_claim(
                    credited_asset(asset),
                    to.into_value(),
                    *to_private,
                    *amount,
                    state.creator,
                    chain.float,
                    chain.per_claim,
                    will_empty_schedule,
                ),
                (Instruction::Cancel { .. }, Event::Cancelled { refund, .. }) => {
                    super::credits_for_cancel(
                        credited_asset(asset),
                        state.creator,
                        *refund,
                        chain.float,
                        will_empty_schedule,
                    )
                }
                _ => Vec::new(),
            };
            let non_fee_delta = match (&instruction, event) {
                (Instruction::ClaimAsOf { to, to_private, .. }, Event::Claimed { amount, .. }) => {
                    if !*to_private && matches!(asset, Asset::Native) && *to == caller {
                        i128::try_from(*amount).ok()
                    } else if chain.float > 0 && state.creator == *caller.value() {
                        None
                    } else {
                        Some(0)
                    }
                }
                (Instruction::Cancel { .. }, _) => {
                    if matches!(asset, Asset::Native) || chain.float > 0 {
                        None
                    } else {
                        Some(0)
                    }
                }
                (
                    Instruction::MakeIrrevocable { .. }
                    | Instruction::SignalMilestone { .. }
                    | Instruction::TransferBeneficiary { .. },
                    _,
                ) => Some(0),
                _ => None,
            };
            let message = borsh::to_vec(&instruction).expect("borsh");
            let programs = self.programs_for(asset);
            self.runtime_send_with_wallet(
                wallet,
                accounts,
                message,
                programs,
                fee_payer,
                non_fee_delta,
                &credits,
            )
        }
    }

    impl LezBackend {
        /// Deploy a program ELF at a new header account of this wallet, paid by `payer`. Updatable
        /// (the header key, kept in this wallet, can replace it) unless `immutable`. Returns the
        /// program id and its image id.
        pub fn deploy(
            &mut self,
            elf: &[u8],
            payer: [u8; 32],
            immutable: bool,
        ) -> Result<([u8; 32], String), BackendError> {
            /// `program_loader_core::MAX_SEGMENT_DATA_LEN` (verify against LEZ v0.4.1).
            const MAX_SEGMENT_DATA_LEN: usize = 96 * 1024;
            self.verify_zone()?;
            let program = Program::new(elf.to_vec().into())
                .map_err(|e| BackendError::Io(format!("bad ELF: {e}")))?;
            let image: String = program
                .id()
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .map(|b| format!("{b:02x}"))
                .collect();
            let user_elf_len = risc0_binfmt::ProgramBinary::decode(elf)
                .map_err(|e| BackendError::Io(format!("not a RISC Zero program binary: {e}")))?
                .user_elf
                .len();
            let mut wallet = self.wallet()?;
            let header = wallet.create_new_account_public(None).0;
            let segments: Vec<AccountId> =
                std::iter::repeat_with(|| wallet.create_new_account_public(None).0)
                    .take(user_elf_len.div_ceil(MAX_SEGMENT_DATA_LEN))
                    .collect();
            wallet
                .store_persistent_data()
                .map_err(|e| BackendError::Io(e.to_string()))?;
            eprintln!("deploying {} bytes ({user_elf_len} user ELF) in {} segment(s) at {header}, image {image}", elf.len(), segments.len());
            self.runtime
                .block_on(ProgramLoader(&wallet).deploy(
                    header,
                    &segments,
                    elf.to_vec(),
                    immutable,
                    Some(AccountId::new(payer)),
                ))
                .map_err(|e| BackendError::Io(format!("deploy: {e}")))?;
            let deployed = self
                .runtime
                .block_on(ProgramLoader(&wallet).program(header))
                .map_err(|e| BackendError::Io(e.to_string()))?
                .ok_or_else(|| BackendError::Io("nothing deployed at the header".into()))?;
            if deployed.id() != program.id() {
                return Err(BackendError::Io(
                    "the deployed image differs from the ELF".into(),
                ));
            }
            Ok((header.into_value(), image))
        }

        /// Token program helper: a new definition whose whole `supply` goes to `holder` (signs; it
        /// must hold no holding of another token). Returns the definition account (new key in the
        /// wallet).
        pub fn token_new(
            &mut self,
            token_program: [u8; 32],
            holder: [u8; 32],
            supply: u128,
            name: &str,
        ) -> Result<[u8; 32], BackendError> {
            let token_program = AccountId::new(token_program);
            let holder = AccountId::new(holder);
            let mut wallet = self.wallet()?;
            let definition = wallet.create_new_account_public(None).0;
            wallet
                .store_persistent_data()
                .map_err(|e| BackendError::Io(e.to_string()))?;
            let accounts = vec![
                AccountIdentity::Public(definition).select_program_actor_state(token_program),
                Self::identity(&wallet, holder).select_program_actor_state(token_program),
            ];
            drop(wallet);
            let message = borsh::to_vec(&token_core::Message::NewDefinition {
                name: name.to_string(),
                total_supply: supply,
                mint_authority: None,
                holding: holder,
            })
            .expect("borsh");
            let credits = super::credits_for_token_new(
                holder.into_value(),
                supply,
                token_program.into_value(),
            );
            self.runtime_send(
                accounts,
                message,
                vec![token_program],
                None,
                Some(0),
                &credits,
            )?;
            Ok(definition.into_value())
        }

        /// Create one new public account in the wallet folder and persist it to `storage.json`.
        /// Returns the new account's 32-byte id.
        ///
        /// Note on labels: `WalletCore` (`wallet` crate in LEZ v0.4.1) stores only cryptographic
        /// keys in `KeyChain` (`storage.json`) and has no account-label field; Vest keeps labels
        /// in its own `NameBook` (`vesting-names.json`) and `settings.json` (`added_tokens`).
        pub fn create_public_account(&self) -> Result<[u8; 32], BackendError> {
            let mut wallet = self.wallet()?;
            let id = wallet.create_new_account_public(None).0;
            wallet
                .store_persistent_data()
                .map_err(|e| BackendError::Io(e.to_string()))?;
            Ok(id.into_value())
        }

        /// Send `amount` native LEZ (base units) from public account `from` (signing and paying
        /// the fee) to public account `to`.
        pub fn native_transfer(
            &mut self,
            from: [u8; 32],
            to: [u8; 32],
            amount: u128,
        ) -> Result<(), BackendError> {
            let from = AccountId::new(from);
            let to = AccountId::new(to);
            let wallet = self.wallet()?;
            Self::ensure_public_role(&wallet, from, "from")?;
            Self::ensure_public_role(&wallet, to, "to")?;
            let accounts = vec![
                Self::identity(&wallet, from).select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID),
                Self::nosign(to, NATIVE_TOKEN_PROGRAM_ID),
            ];
            drop(wallet);
            let message = borsh::to_vec(&lee_core::native_token::Message::Transfer { to, amount })
                .expect("borsh");
            let credits = super::credits_for_native_transfer(
                to.into_value(),
                amount,
                NATIVE_TOKEN_PROGRAM_ID.into_value(),
            );
            self.runtime_send(
                accounts,
                message,
                Vec::new(),
                None,
                i128::try_from(amount).ok().map(|v| -v),
                &credits,
            )
        }

        /// Token program helper: an empty holding of `definition` on `account` (a public signer, or
        /// a private account of the wallet, which then pays its own fee).
        pub fn token_init(
            &mut self,
            token_program: [u8; 32],
            definition: [u8; 32],
            account: [u8; 32],
        ) -> Result<(), BackendError> {
            let token_program = AccountId::new(token_program);
            let account = AccountId::new(account);
            let wallet = self.wallet()?;
            let who = Self::identity(&wallet, account);
            let fee_payer = who.is_private().then_some(account);
            let accounts = vec![
                who.select_program_actor_state(token_program),
                Self::nosign(AccountId::new(definition), token_program),
            ];
            drop(wallet);
            let message = borsh::to_vec(&token_core::Message::InitializeHolding {
                definition: AccountId::new(definition),
            })
            .expect("borsh");
            self.runtime_send(
                accounts,
                message,
                vec![token_program],
                fee_payer,
                Some(0),
                &[],
            )
        }

        /// Resolve the token-holding account for `(owner, definition)` under the single destination
        /// rule shared by the module, CLI `summary`, and CLI `claim`:
        /// (a) `owner` itself if it already holds `definition`,
        /// (b) the fixed ATA PDA under `ata_program` if it already exists on chain,
        /// (c) any other ordinary public account in the wallet that already holds `definition`,
        /// (d) else the fixed ATA PDA with `exists = false`.
        pub fn token_account_for(
            &self,
            owner: [u8; 32],
            definition: [u8; 32],
        ) -> Result<TokenAccount, BackendError> {
            let token_program = self.token_program.ok_or_else(|| {
                BackendError::Io(
                    "token_account_for needs --token-program (or network profile)".into(),
                )
            })?;
            let ata_program = self.ata_program.ok_or_else(|| {
                BackendError::Io(
                    "token_account_for needs --ata-program (or network profile programs.ata)"
                        .into(),
                )
            })?;
            let decode_holding = |bytes: &[u8]| match token_core::TokenState::decode(bytes) {
                Some(token_core::TokenState::Holding(h)) => {
                    Some((h.definition_id.into_value(), h.balance))
                }
                _ => None,
            };
            // Check owner and fixed ATA directly via RPC first (0 wallet syncs on the common path).
            let owner_state = self.public_state_rpc(AccountId::new(owner), token_program)?;
            let owner_holding = decode_holding(&owner_state);
            let (ata, _seed) = derive_token_account(
                ata_program.into_value(),
                token_program.into_value(),
                owner,
                definition,
            );
            if owner_holding.is_some_and(|(def, _)| def == definition) {
                return Ok(resolve_token_account(
                    owner,
                    definition,
                    owner_holding,
                    ata,
                    None,
                    &[],
                ));
            }
            let ata_state = self.public_state_rpc(AccountId::new(ata), token_program)?;
            let ata_holding = decode_holding(&ata_state);
            if ata_holding.is_some_and(|(def, _)| def == definition) {
                return Ok(resolve_token_account(
                    owner,
                    definition,
                    owner_holding,
                    ata,
                    ata_holding,
                    &[],
                ));
            }
            let wallet = self.wallet()?;
            let other_public: Vec<AccountId> = wallet
                .storage()
                .key_chain()
                .public_account_ids()
                .map(|(id, _)| id)
                .filter(|id| *id.value() != owner && *id.value() != ata)
                .collect();
            let mut wallet_holdings = Vec::new();
            for id in other_public {
                if let Ok(state) = self.public_state_rpc(id, token_program) {
                    if let Some((def, bal)) = decode_holding(&state) {
                        wallet_holdings.push((id.into_value(), def, bal));
                    }
                }
            }
            Ok(resolve_token_account(
                owner,
                definition,
                owner_holding,
                ata,
                ata_holding,
                &wallet_holdings,
            ))
        }

        fn build_create_token_account_tx_with_wallet(
            &self,
            wallet: &WalletCore<SequencerClient>,
            owner: [u8; 32],
            definition: [u8; 32],
            fee_payer: [u8; 32],
        ) -> Result<([u8; 32], Vec<AccountMention>, Vec<u8>, Vec<AccountId>), BackendError>
        {
            let token_program = self.token_program.ok_or_else(|| {
                BackendError::Io(
                    "create_token_account needs --token-program (or network profile)".into(),
                )
            })?;
            let ata_program = self.ata_program.ok_or_else(|| {
                BackendError::Io(
                    "create_token_account needs --ata-program (or network profile programs.ata)"
                        .into(),
                )
            })?;
            let owner_id = AccountId::new(owner);
            let def_id = AccountId::new(definition);
            let payer_id = AccountId::new(fee_payer);
            Self::ensure_public_role(wallet, owner_id, "owner")?;
            Self::ensure_public_role(wallet, payer_id, "fee_payer")?;
            let (ata, _seed) = derive_token_account(
                ata_program.into_value(),
                token_program.into_value(),
                owner,
                definition,
            );
            let mut accounts = vec![
                Self::identity(wallet, payer_id).select_program_actor_state(ata_program),
                Self::nosign(AccountId::new(ata), token_program),
                Self::nosign(def_id, token_program),
            ];
            dedup_mentions(&mut accounts);
            let message = encode_ata_create(token_program.into_value(), owner, definition);
            let programs = vec![ata_program, token_program];
            Ok((ata, accounts, message, programs))
        }

        /// Simulate `ata_core::Message::Create` for `(owner, definition)` paid by `fee_payer` and
        /// return its fee estimate without submitting anything (reuses a recent wallet sync when
        /// fresh within `WALLET_SYNC_CACHE_TTL`).
        pub fn estimate_create_token_account_fee(
            &mut self,
            owner: [u8; 32],
            definition: [u8; 32],
            fee_payer: [u8; 32],
        ) -> Result<FeeEstimate, BackendError> {
            let (mut wallet, stamp) = self.wallet_for_dry_run()?;
            let (_ata, accounts, message, programs) = self
                .build_create_token_account_tx_with_wallet(&wallet, owner, definition, fee_payer)?;
            let report = self.runtime.block_on(self.simulate_tx_with_wallet(
                &mut wallet,
                accounts,
                message,
                programs,
                None,
                &[],
            ))?;
            let est = self.fee_estimate_with_wallet(&wallet, &report)?;
            self.return_dry_run_wallet(wallet, stamp);
            Ok(est)
        }

        /// Create the fixed token account (ATA) for `(owner, definition)` via
        /// `ata_core::Message::Create`. Anyone may create it; `fee_payer` signs and pays the fee.
        pub fn create_token_account(
            &mut self,
            owner: [u8; 32],
            definition: [u8; 32],
            fee_payer: [u8; 32],
        ) -> Result<[u8; 32], BackendError> {
            let mut wallet = self.wallet()?;
            let (ata, accounts, message, programs) = self
                .build_create_token_account_tx_with_wallet(&wallet, owner, definition, fee_payer)?;
            self.runtime_send_with_wallet(
                &mut wallet,
                accounts,
                message,
                programs,
                None,
                Some(0),
                &[],
            )?;
            Ok(ata)
        }

        /// The wallet's accounts: `(account, private, native balance)`. Public accounts are the
        /// ones it can sign for; private ones are those it holds the keys of. A balance that
        /// cannot be read is reported as 0. Reuses one opened wallet handle across all accounts
        /// instead of re-opening `WalletCore::new_update_chain` per account.
        pub fn wallet_accounts(&self) -> Result<Vec<([u8; 32], bool, u128)>, BackendError> {
            let wallet = self.wallet()?;
            let (storage_len, storage_mtime) = self.storage_fingerprint();
            let stamp = super::WalletSyncStamp {
                synced_at: std::time::Instant::now(),
                gas_limit: self.gas_limit,
                storage_len,
                storage_mtime,
            };
            let chain = wallet.storage().key_chain();
            let mut public: Vec<AccountId> = chain.public_account_ids().map(|(id, _)| id).collect();
            let mut private: Vec<AccountId> =
                chain.private_account_ids().map(|(id, _)| id).collect();
            // Sort deterministically so HashMap iteration order in KeyChain never shuffles the
            // wallet's default account across refreshes ("Acting for …").
            public.sort_by_key(|a| *a.value());
            private.sort_by_key(|a| *a.value());
            let mut out = Vec::with_capacity(public.len() + private.len());
            for (ids, is_private) in [(public, false), (private, true)] {
                for id in ids {
                    let native = self
                        .balances_with_wallet(&wallet, id, None)
                        .map_or(0, |(n, _)| n);
                    out.push((id.into_value(), is_private, native));
                }
            }
            self.return_dry_run_wallet(wallet, stamp);
            Ok(out)
        }

        fn balances_with_wallet(
            &self,
            wallet: &WalletCore<SequencerClient>,
            account: AccountId,
            token_program: Option<[u8; 32]>,
        ) -> Result<(u128, Option<u128>), BackendError> {
            let token = |bytes: &[u8]| match token_core::TokenState::decode(bytes) {
                Some(token_core::TokenState::Holding(h)) => h.balance,
                _ => 0,
            };
            if let Some(private) = wallet.get_account_private(account) {
                let native = private
                    .data
                    .native_balance()
                    .map_err(|e| BackendError::Decode(e.to_string()))?;
                let t = token_program.map(|t| token(private.data.actor_state(AccountId::new(t))));
                return Ok((native, t));
            }
            let native_state = self.runtime.block_on(Self::public_state(
                wallet,
                account,
                NATIVE_TOKEN_PROGRAM_ID,
            ))?;
            let native = lee_core::native_token::decode_balance(&native_state)
                .map_err(|e| BackendError::Decode(e.to_string()))?;
            let t = match token_program {
                Some(t) => Some(token(&self.runtime.block_on(Self::public_state(
                    wallet,
                    account,
                    AccountId::new(t),
                ))?)),
                None => None,
            };
            Ok((native, t))
        }

        /// Native and token balances of a public account, or of a private account of the wallet.
        pub fn balances(
            &self,
            account: [u8; 32],
            token_program: Option<[u8; 32]>,
        ) -> Result<(u128, Option<u128>), BackendError> {
            let wallet = self.wallet()?;
            self.balances_with_wallet(&wallet, AccountId::new(account), token_program)
        }

        /// Build the deduplicated actor list for `Instruction::TopUpFloat`, always declaring
        /// `(schedule, NATIVE_TOKEN_PROGRAM_ID)` so the native transfer credit applies atomically.
        pub(crate) fn build_top_up_float_mentions(
            program: AccountId,
            payer_identity: AccountIdentity,
            schedule: AccountId,
        ) -> Vec<AccountMention> {
            let mut accounts = vec![
                payer_identity.clone().select_program_actor_state(program),
                payer_identity.select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID),
                Self::nosign(schedule, program),
                Self::nosign(schedule, NATIVE_TOKEN_PROGRAM_ID),
                Self::nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock::clock_account_id()),
            ];
            dedup_mentions(&mut accounts);
            accounts
        }

        /// Build the deduplicated actor list for `Instruction::WithdrawFloat`, always declaring
        /// both `(schedule, NATIVE_TOKEN_PROGRAM_ID)` and `(creator, NATIVE_TOKEN_PROGRAM_ID)` so
        /// the custody transfer applies atomically.
        pub(crate) fn build_withdraw_float_mentions(
            program: AccountId,
            caller_identity: AccountIdentity,
            creator: AccountId,
            schedule: AccountId,
        ) -> Vec<AccountMention> {
            let mut accounts = vec![
                caller_identity.select_program_actor_state(program),
                Self::nosign(schedule, program),
                Self::nosign(schedule, NATIVE_TOKEN_PROGRAM_ID),
                Self::nosign(creator, NATIVE_TOKEN_PROGRAM_ID),
                Self::nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock::clock_account_id()),
            ];
            dedup_mentions(&mut accounts);
            accounts
        }

        /// Add `amount` native LEZ (`>= per_claim`) to an active sponsored token schedule's fee
        /// float (`per_claim > 0`), funded and signed by `payer`. Reads the chain clock to refuse
        /// cancelled, fully claimed, or already-withdrawable schedules before building. Respects
        /// `self.dry_run` (returning `BackendError::DryRun` with the annotated simulation report
        /// without sending). Returns the new float balance.
        pub fn top_up_float(
            &mut self,
            id: ScheduleId,
            payer: [u8; 32],
            amount: u128,
        ) -> Result<u128, BackendError> {
            let address = self.address_of(id)?;
            let now = self.try_now()?;
            let mut wallet = self.wallet()?;
            let payer_id = AccountId::new(payer);
            Self::ensure_public_role(&wallet, payer_id, "payer")?;
            let chain = self
                .chain_state(&wallet, address)?
                .ok_or(BackendError::NotFound(id))?;
            if !matches!(chain.asset, Asset::Token { .. }) {
                return Err(BackendError::Io(
                    vesting_core::VestingError::NoFloatSponsor.to_string(),
                ));
            }
            let schedule = chain
                .schedule
                .ok_or_else(|| BackendError::Decode("schedule is being created".into()))?;
            let (new_float, _) = vesting_core::top_up_float(
                &schedule,
                payer,
                chain.float,
                chain.per_claim,
                amount,
                now,
            )
            .map_err(|e| BackendError::Io(format!("vesting error {}: {e}", e.code())))?;
            let accounts = Self::build_top_up_float_mentions(
                self.program,
                Self::identity(&wallet, payer_id),
                address,
            );
            let credits = super::credits_for_top_up_float(
                address.into_value(),
                amount,
                NATIVE_TOKEN_PROGRAM_ID.into_value(),
            );
            let message = borsh::to_vec(&Instruction::TopUpFloat {
                schedule: address,
                amount,
            })
            .expect("borsh");
            let programs = vec![self.program];
            self.runtime_send_with_wallet(
                &mut wallet,
                accounts,
                message,
                programs,
                None,
                i128::try_from(amount).ok().map(|v| -v),
                &credits,
            )?;
            Ok(new_float)
        }

        /// Withdraw the whole remaining fee float of schedule `id` to its creator (`caller` must
        /// be `schedule.creator`). Note that the final claim already refunds any remaining float
        /// automatically; `WithdrawFloat` exists for tokens left unclaimed more than 365 days past
        /// `end` or `cancel.at` (or, for uncancelled milestones, more than 365 days after
        /// `last_time`). Respects `self.dry_run` (returning `BackendError::DryRun` without
        /// sending). Returns the withdrawn native LEZ amount.
        pub fn withdraw_float(
            &mut self,
            id: ScheduleId,
            caller: [u8; 32],
        ) -> Result<u128, BackendError> {
            let address = self.address_of(id)?;
            let now = self.try_now()?;
            let mut wallet = self.wallet()?;
            let caller_id = AccountId::new(caller);
            Self::ensure_public_role(&wallet, caller_id, "caller")?;
            let chain = self
                .chain_state(&wallet, address)?
                .ok_or(BackendError::NotFound(id))?;
            if !matches!(chain.asset, Asset::Token { .. }) {
                return Err(BackendError::Io(
                    vesting_core::VestingError::NoFloatToWithdraw.to_string(),
                ));
            }
            let schedule = chain
                .schedule
                .ok_or_else(|| BackendError::Decode("schedule is being created".into()))?;
            let (amount, _) = vesting_core::withdraw_float(&schedule, caller, chain.float, now)
                .map_err(|e| BackendError::Io(format!("vesting error {}: {e}", e.code())))?;
            let creator_id = AccountId::new(schedule.creator);
            let accounts = Self::build_withdraw_float_mentions(
                self.program,
                Self::identity(&wallet, caller_id),
                creator_id,
                address,
            );
            let credits = super::credits_for_withdraw_float(
                creator_id.into_value(),
                amount,
                NATIVE_TOKEN_PROGRAM_ID.into_value(),
            );
            let message =
                borsh::to_vec(&Instruction::WithdrawFloat { schedule: address }).expect("borsh");
            let programs = vec![self.program];
            self.runtime_send_with_wallet(
                &mut wallet,
                accounts,
                message,
                programs,
                None,
                i128::try_from(amount).ok(),
                &credits,
            )?;
            Ok(amount)
        }
    }

    fn prompt_new_wallet_password() -> Result<String, String> {
        use std::io::Write as _;
        print!("New wallet password (required): ");
        std::io::stdout().flush().map_err(|e| e.to_string())?;
        let mut first = String::new();
        std::io::stdin()
            .read_line(&mut first)
            .map_err(|e| e.to_string())?;
        let first = first.trim_end_matches(&['\r', '\n'][..]).to_string();
        if first.is_empty() {
            return Err("empty password is not allowed without --allow-empty-password".into());
        }
        print!("Confirm password: ");
        std::io::stdout().flush().map_err(|e| e.to_string())?;
        let mut second = String::new();
        std::io::stdin()
            .read_line(&mut second)
            .map_err(|e| e.to_string())?;
        let second = second.trim_end_matches(&['\r', '\n'][..]);
        if first != second {
            return Err("passwords did not match; wallet was not created".into());
        }
        Ok(first)
    }

    /// The LEZ wallet's own command line (accounts, transfers, `program-loader deploy`, ...), on the
    /// wallet in `LEE_WALLET_HOME_DIR`, against `sequencer` (with optional pinned `zone_id`).
    ///
    /// Never creates a wallet implicitly (V-09): if no wallet exists, returns an error naming the
    /// explicit `wallet init` command, which prints the recovery phrase once with a warning and
    /// requires a password unless `--allow-empty-password` is passed.
    pub fn wallet_cli(
        sequencer: &str,
        zone_id: Option<[u8; 32]>,
        args: Vec<String>,
    ) -> Result<(), String> {
        use clap::Parser as _;
        use std::io::IsTerminal as _;
        use wallet::cli::{execute_subcommand, Args};
        use wallet::utils::{fetch_config_path, fetch_persistent_storage_path};
        let config_path = fetch_config_path().map_err(|e| e.to_string())?;
        let storage_path = fetch_persistent_storage_path().map_err(|e| e.to_string())?;
        let wallet_dir = storage_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        if let super::WalletInitArgs::Init {
            allow_empty_password,
        } = super::parse_wallet_init_args(&args)?
        {
            if storage_path.exists() {
                return Err(format!(
                    "a wallet already exists at {}; refusing to overwrite it",
                    wallet_dir.display()
                ));
            }
            let password = super::resolve_new_wallet_password(
                allow_empty_password,
                std::env::var(wallet::PASSWORD_ENV_VAR).ok(),
                std::io::stdin().is_terminal(),
                prompt_new_wallet_password,
            )?;
            if let Some(expected) = zone_id {
                let served = super::fetch_zone_id(sequencer)?;
                if served != expected {
                    return Err(format!(
                        "{sequencer} serves zone {}, not {}: refusing to run on the wrong zone",
                        hex::encode(served),
                        hex::encode(expected)
                    ));
                }
            }
            if let Some(parent) = config_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            return runtime.block_on(async move {
                let overrides = WalletConfigOverrides {
                    sequencer: Some(SequencerConnectionData {
                        sequencer_addr: url::Url::parse(sequencer).map_err(|e| e.to_string())?,
                        basic_auth: None,
                    }),
                    zone_id: Some(zone_id.map(sequencer_service_protocol::ZoneId)),
                    seq_tx_poll_max_blocks: Some(SEQ_TX_POLL_MAX_BLOCKS),
                    seq_poll_max_retries: Some(SEQ_POLL_MAX_RETRIES),
                    ..WalletConfigOverrides::default()
                };
                let (mut wallet, mnemonic) = WalletCore::new_init_storage(
                    config_path,
                    storage_path,
                    Some(overrides),
                    &password,
                )
                .map_err(|e| e.to_string())?;
                wallet.start_at_chain_tip().await.ok();
                wallet.store_persistent_data().map_err(|e| e.to_string())?;
                println!(
                    "{}",
                    super::format_wallet_init_notice(
                        &mnemonic.to_string(),
                        &wallet_dir,
                        !password.is_empty(),
                    )
                );
                Ok(())
            });
        }

        if !storage_path.exists() {
            return Err(super::missing_wallet_message(&wallet_dir, sequencer));
        }
        if let Some(expected) = zone_id {
            let served = super::fetch_zone_id(sequencer)?;
            if served != expected {
                return Err(format!(
                    "{sequencer} serves zone {}, not {}: refusing to run on the wrong zone",
                    hex::encode(served),
                    hex::encode(expected)
                ));
            }
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        runtime.block_on(async move {
            let overrides = WalletConfigOverrides {
                sequencer: Some(SequencerConnectionData {
                    sequencer_addr: url::Url::parse(sequencer).map_err(|e| e.to_string())?,
                    basic_auth: None,
                }),
                zone_id: Some(zone_id.map(sequencer_service_protocol::ZoneId)),
                seq_tx_poll_max_blocks: Some(SEQ_TX_POLL_MAX_BLOCKS),
                seq_poll_max_retries: Some(SEQ_POLL_MAX_RETRIES),
                ..WalletConfigOverrides::default()
            };
            let Args {
                command,
                dry_run,
                allow_revert,
                gas_limit,
                max_fee,
                tip,
                fee_headroom,
                fee_payer,
                refund_to,
                ..
            } = Args::parse_from(std::iter::once("vesting wallet".to_owned()).chain(args));
            let command = command.ok_or("give a wallet command")?;
            let password = read_password(&storage_path).map_err(|e| e.to_string())?;
            let mut wallet =
                WalletCore::new_update_chain(config_path, storage_path, Some(overrides), &password)
                    .map_err(|e| e.to_string())?;
            wallet.set_dry_run(dry_run);
            wallet.set_allow_revert(allow_revert);
            wallet.set_fee_params(wallet::FeeParams {
                gas_limit,
                max_fee,
                tip,
                headroom_blocks: fee_headroom,
                payer: fee_payer,
                refund_to,
            });
            match execute_subcommand(&mut wallet, command).await {
                Err(error) => match error.root_cause().downcast_ref() {
                    Some(ExecutionFailureKind::DryRun(report)) => {
                        println!("{report}");
                        Ok(())
                    }
                    _ => Err(format!("{error:#}")),
                },
                Ok(_) => Ok(()),
            }
        })
    }

    /// The wallet refuses an actor mentioned twice; keep the first mention of each actor.
    fn dedup_mentions(accounts: &mut Vec<AccountMention>) {
        let mut seen = Vec::new();
        accounts.retain(|m| {
            let key = (m.identity.account_id(), m.program_account_id);
            if seen.contains(&key) {
                false
            } else {
                seen.push(key);
                true
            }
        });
    }

    fn random32() -> Result<[u8; 32], BackendError> {
        use std::io::Read as _;
        let mut out = [0u8; 32];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(&mut out))
            .map_err(|e| BackendError::Io(e.to_string()))?;
        Ok(out)
    }

    impl Backend for LezBackend {
        /// The chain's clock (the last block's timestamp), failing explicitly on RPC/decode error.
        /// Reads directly via RPC without syncing `WalletCore`.
        fn try_now(&self) -> Result<Timestamp, BackendError> {
            let state = self
                .public_state_rpc(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock::clock_account_id())
                .map_err(|e| BackendError::Io(format!("could not read the chain's clock: {e}")))?;
            let (_, timestamp): (u64, u64) = borsh::from_slice(&state).map_err(|e| {
                BackendError::Decode(format!("could not read the chain's clock: {e}"))
            })?;
            if timestamp == 0 {
                return Err(BackendError::Io("could not read the chain's clock".into()));
            }
            Ok(timestamp)
        }

        /// The chain's clock (the last block's timestamp).
        fn now(&self) -> Timestamp {
            self.try_now().unwrap_or_default()
        }

        fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
            let address = self.address_of(id)?;
            let chain = self
                .chain_state_rpc(address)?
                .ok_or(BackendError::NotFound(id))?;
            if let Asset::Token { program, .. } = chain.asset {
                self.verify_token_program_rpc(program)?;
            }
            chain
                .schedule
                .ok_or_else(|| BackendError::Decode("schedule is being created".into()))
        }

        fn store(&mut self, id: ScheduleId, state: &Schedule) -> Result<(), BackendError> {
            self.pending = Some((id, state.clone()));
            Ok(())
        }

        fn next_id(&mut self) -> ScheduleId {
            let id = self.map.next;
            self.map.next += 1;
            id
        }

        fn list(&self) -> Vec<(ScheduleId, Schedule)> {
            let mut ids: Vec<ScheduleId> = self.map.ids.keys().copied().collect();
            for &id in self.map.pending.keys() {
                if !self.map.ids.contains_key(&id) {
                    ids.push(id);
                }
            }
            ids.sort_unstable();
            ids.into_iter()
                .filter_map(|id| self.load(id).ok().map(|state| (id, state)))
                .collect()
        }

        fn set_claim_target(&mut self, target: [u8; 32]) {
            self.claim_target = Some(AccountId::new(target));
        }

        fn clear_claim_target(&mut self) {
            self.claim_target = None;
        }

        fn set_public_claim_target(&mut self, target: [u8; 32]) {
            self.public_claim_target = Some(AccountId::new(target));
        }

        fn clear_public_claim_target(&mut self) {
            self.public_claim_target = None;
        }

        fn set_claim_as_of(&mut self, as_of: Timestamp) {
            self.claim_as_of = Some(as_of);
        }

        fn set_caller(&mut self, caller: [u8; 32]) {
            self.caller = Some(caller);
        }

        fn submit(&mut self, event: &Event) -> Result<(), BackendError> {
            let (id, state) = self
                .pending
                .take()
                .ok_or_else(|| BackendError::Io("store() must precede submit()".into()))?;
            match event {
                Event::Created { .. } => self.send_create(&[(id, state)], false),
                _ => self.send_op(id, &state, event),
            }
        }

        fn submit_batch(
            &mut self,
            items: &[(ScheduleId, Schedule, Event)],
        ) -> Result<(), BackendError> {
            let creates: Vec<(ScheduleId, Schedule)> =
                items.iter().map(|(id, s, _)| (*id, s.clone())).collect();
            self.send_create(&creates, true)
        }

        /// The wallet's dry run of the transaction `submit` would send (the same accounts, the
        /// same instruction, simulated at the head fee state; nothing is proven or sent).
        /// Reuses a recently synced `WalletCore` handle when fresh within `WALLET_SYNC_CACHE_TTL`
        /// so `Check claim` skips repeating `WalletCore::new_update_chain`.
        fn estimate_fee(
            &mut self,
            id: ScheduleId,
            state: &Schedule,
            event: &Event,
        ) -> Result<Option<FeeEstimate>, BackendError> {
            struct EstimateFeeGuard<'a> {
                backend: &'a mut LezBackend,
                was_dry_run: bool,
            }
            impl Drop for EstimateFeeGuard<'_> {
                fn drop(&mut self) {
                    self.backend.dry_run = self.was_dry_run;
                    self.backend.public_claim_target = None;
                    self.backend.claim_target = None;
                    self.backend.claim_as_of = None;
                    self.backend.caller = None;
                    self.backend.dry_report = None;
                    self.backend.dry_estimate = None;
                }
            }

            let was = self.dry_run;
            self.dry_run = true;
            self.dry_report = None;
            self.dry_estimate = None;
            let mut guard = EstimateFeeGuard {
                backend: self,
                was_dry_run: was,
            };
            let (wallet, stamp) = guard.backend.wallet_for_dry_run()?;
            let mut wallet_opt: Option<WalletCore<SequencerClient>> = Some(wallet);
            let sent = match event {
                Event::Created { .. } => guard.backend.send_create_with_opt_wallet(
                    &[(id, state.clone())],
                    false,
                    &mut wallet_opt,
                ),
                _ => guard
                    .backend
                    .send_op_with_opt_wallet(id, state, event, &mut wallet_opt),
            };
            guard.backend.dry_run = guard.was_dry_run;
            let report = match (guard.backend.dry_report.take(), sent) {
                (Some(report), _) => report,
                (None, Err(error)) => return Err(error),
                (None, Ok(())) => {
                    return Err(BackendError::Io("the dry run reported nothing".into()))
                }
            };
            let wallet = match wallet_opt {
                Some(wallet) => wallet,
                None => guard.backend.wallet()?,
            };
            let est = match guard.backend.dry_estimate.take() {
                Some(est) => est,
                None => guard.backend.fee_estimate_with_wallet(&wallet, &report)?,
            };
            guard.backend.return_dry_run_wallet(wallet, stamp);
            Ok(Some(est))
        }

        fn token_account_for(
            &self,
            owner: [u8; 32],
            definition: [u8; 32],
        ) -> Result<Option<TokenAccount>, BackendError> {
            if self.token_program.is_none() || self.ata_program.is_none() {
                return Ok(None);
            }
            LezBackend::token_account_for(self, owner, definition).map(Some)
        }

        fn estimate_create_token_account_fee(
            &mut self,
            owner: [u8; 32],
            definition: [u8; 32],
            fee_payer: [u8; 32],
        ) -> Result<Option<FeeEstimate>, BackendError> {
            LezBackend::estimate_create_token_account_fee(self, owner, definition, fee_payer)
                .map(Some)
        }

        fn create_token_account(
            &mut self,
            owner: [u8; 32],
            definition: [u8; 32],
            fee_payer: [u8; 32],
        ) -> Result<[u8; 32], BackendError> {
            LezBackend::create_token_account(self, owner, definition, fee_payer)
        }

        fn top_up_float(
            &mut self,
            id: ScheduleId,
            payer: [u8; 32],
            amount: u128,
        ) -> Result<u128, BackendError> {
            LezBackend::top_up_float(self, id, payer, amount)
        }

        fn withdraw_float(
            &mut self,
            id: ScheduleId,
            caller: [u8; 32],
        ) -> Result<u128, BackendError> {
            LezBackend::withdraw_float(self, id, caller)
        }
    }

    #[cfg(test)]
    mod lez_tests {
        use super::*;
        use vesting_core::{CreateParams, ScheduleKind};

        fn temp_lez_backend(tag: &str) -> (LezBackend, PathBuf) {
            let dir = std::env::temp_dir().join(format!(
                "vest-sdk-lez-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("storage.json"), b"{}").unwrap();
            let map_path = dir.join("map.json");
            let backend = LezBackend::open_with_password(
                "http://127.0.0.1:9",
                &dir,
                [0xAA; 32],
                None,
                &map_path,
                Some(String::new()),
            )
            .unwrap();
            (backend, dir)
        }

        fn dummy_schedule(token: [u8; 32]) -> Schedule {
            let (state, _) = vesting_core::create(
                CreateParams {
                    creator: [0x01; 32],
                    beneficiary: [0x02; 32],
                    token,
                    total: 1_000,
                    kind: ScheduleKind::Linear {
                        start: 0,
                        end: 1_000,
                    },
                    cancelable: Some(true),
                    transferable: Some(false),
                    cancel_authority: None,
                    milestone_authority: None,
                },
                500,
            )
            .unwrap();
            state
        }

        #[test]
        fn send_op_takes_claim_targets_and_as_of_before_first_error() {
            let (mut backend, dir) = temp_lez_backend("send-op-take");
            let state = dummy_schedule([0; 32]);
            let event = Event::Claimed {
                amount: 500,
                claimed_total: 500,
                at: 500,
                to_private: false,
            };

            backend.set_public_claim_target([0x33; 32]);
            backend.set_claim_target([0x44; 32]);
            backend.set_claim_as_of(500);
            assert!(backend.public_claim_target.is_some());
            assert!(backend.claim_target.is_some());
            assert!(backend.claim_as_of.is_some());

            // Schedule id 999 is absent from the map, so `self.address_of(id)?` fails immediately.
            let err = backend.send_op(999, &state, &event).unwrap_err();
            assert!(matches!(err, BackendError::NotFound(999)), "{err:?}");
            assert!(
                backend.public_claim_target.is_none(),
                "public_claim_target must be taken before the first `?`"
            );
            assert!(
                backend.claim_target.is_none(),
                "claim_target must be taken before the first `?`"
            );
            assert!(
                backend.claim_as_of.is_none(),
                "claim_as_of must be taken before the first `?`"
            );

            // `clear_public_claim_target` clears a queued public destination directly.
            backend.set_public_claim_target([0x55; 32]);
            assert!(backend.public_claim_target.is_some());
            backend.clear_public_claim_target();
            assert!(backend.public_claim_target.is_none());

            let _ = std::fs::remove_dir_all(dir);
        }

        #[test]
        fn estimate_fee_error_resets_dry_run_and_clears_queued_targets() {
            let (mut backend, dir) = temp_lez_backend("estimate-fee-guard");
            let state = dummy_schedule([0; 32]);
            let event = Event::Claimed {
                amount: 500,
                claimed_total: 500,
                at: 500,
                to_private: false,
            };

            backend.dry_run = false;
            backend.set_public_claim_target([0x33; 32]);
            backend.set_claim_target([0x44; 32]);
            backend.set_claim_as_of(500);
            backend.set_caller([0x02; 32]);

            // `storage.json` is `{}` so `wallet_for_dry_run` fails before `send_op` runs.
            let err = backend.estimate_fee(1, &state, &event).unwrap_err();
            assert!(matches!(err, BackendError::Io(_)), "{err:?}");
            assert!(
                !backend.dry_run,
                "dry_run must be restored when estimate_fee exits early"
            );
            assert!(
                backend.public_claim_target.is_none(),
                "public_claim_target must be cleared on estimate_fee error"
            );
            assert!(
                backend.claim_target.is_none(),
                "claim_target must be cleared on estimate_fee error"
            );
            assert!(
                backend.claim_as_of.is_none(),
                "claim_as_of must be cleared on estimate_fee error"
            );
            assert!(
                backend.caller.is_none(),
                "caller must be cleared on estimate_fee error"
            );

            let _ = std::fs::remove_dir_all(dir);
        }

        #[test]
        fn send_create_statically_refuses_token_batch_over_60() {
            let (mut backend, dir) = temp_lez_backend("token-batch");
            let tok = dummy_schedule([0x77; 32]);
            let items: Vec<(ScheduleId, Schedule)> = (0..61).map(|i| (i, tok.clone())).collect();
            let err = backend.send_create(&items, true).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!("backend I/O error: {}", crate::MAX_TOKEN_BATCH_MSG)
            );
            let _ = std::fs::remove_dir_all(dir);
        }

        #[test]
        fn wallet_cli_never_creates_wallet_implicitly() {
            let dir = std::env::temp_dir().join(format!(
                "vest-sdk-v09-missing-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let prev = std::env::var_os("LEE_WALLET_HOME_DIR");
            std::env::set_var("LEE_WALLET_HOME_DIR", &dir);
            let res = wallet_cli(
                "http://127.0.0.1:9",
                None,
                vec!["account".into(), "list".into()],
            );
            match prev {
                Some(v) => std::env::set_var("LEE_WALLET_HOME_DIR", v),
                None => std::env::remove_var("LEE_WALLET_HOME_DIR"),
            }
            let err = res.unwrap_err();
            assert!(
                err.contains("will not create a wallet implicitly") && err.contains("wallet init"),
                "{err}"
            );
            assert!(
                !dir.join("storage.json").exists(),
                "storage.json must not be created implicitly"
            );
            let _ = std::fs::remove_dir_all(dir);
        }

        #[test]
        fn v05_send_create_refuses_beneficiary_equal_to_schedule_or_program_accounts() {
            let (mut backend, dir) = temp_lez_backend("v05-create-sink");
            backend.set_token_program([0xBB; 32]);
            backend.set_ata_program([0xCC; 32]);

            // Beneficiary == schedule's own derived PDA.
            let mut sched_self = dummy_schedule([0; 32]);
            let schedule_pda = schedule_address(
                &backend.program,
                &AccountId::new(sched_self.creator),
                &backend.nonce(0),
            );
            sched_self.beneficiary = schedule_pda.into_value();
            let err = backend.send_create(&[(0, sched_self)], false).unwrap_err();
            assert!(err.to_string().contains("schedule's own account"), "{err}");

            // Beneficiary == program id, config PDA, token program, ATA program, or zero.
            let bad_beneficiaries = [
                [0u8; 32],
                backend.program.into_value(),
                config_address(&backend.program).into_value(),
                [0xBB; 32],
                [0xCC; 32],
            ];
            for bad in bad_beneficiaries {
                let mut s = dummy_schedule([0; 32]);
                s.beneficiary = bad;
                let err = backend.send_create(&[(0, s)], false).unwrap_err();
                assert!(
                    err.to_string().contains("locked permanently"),
                    "bad beneficiary {bad:?}: {err}"
                );
            }

            let _ = std::fs::remove_dir_all(dir);
        }

        #[test]
        fn v05_send_op_refuses_claim_to_schedule_own_account() {
            let (mut backend, dir) = temp_lez_backend("v05-claim-sink");
            let state = dummy_schedule([0; 32]);
            let sched_addr = [0x99u8; 32];
            backend.map.ids.insert(0, hex::encode(sched_addr));
            let claim_event = Event::Claimed {
                amount: 500,
                claimed_total: 500,
                at: 500,
                to_private: false,
            };

            backend.set_public_claim_target(sched_addr);
            let err = backend.send_op(0, &state, &claim_event).unwrap_err();
            assert!(err.to_string().contains("schedule's own account"), "{err}");

            let _ = std::fs::remove_dir_all(dir);
        }

        #[test]
        fn float_builders_always_declare_schedule_and_creator_native_accounts_and_credit_check_catches_omission(
        ) {
            let program = AccountId::new([0xAA; 32]);
            let payer = AccountId::new([0x04; 32]);
            let creator = AccountId::new([0x01; 32]);
            let schedule = AccountId::new([0x11; 32]);
            let native_prog = NATIVE_TOKEN_PROGRAM_ID.into_value();

            // TopUpFloat builder always declares `(schedule, NATIVE_TOKEN_PROGRAM_ID)`.
            let top_up_mentions = LezBackend::build_top_up_float_mentions(
                program,
                AccountIdentity::Public(payer),
                schedule,
            );
            let top_up_declared = declared_actors_from_mentions(&top_up_mentions);
            assert!(
                top_up_declared.contains(&(schedule.into_value(), native_prog)),
                "TopUpFloat builder must declare (schedule, native): {top_up_declared:?}"
            );
            let top_up_credits = crate::lez::credits_for_top_up_float(
                schedule.into_value(),
                10_000_000,
                native_prog,
            );
            assert!(
                crate::lez::check_declared_transfer_credits(&top_up_declared, &top_up_credits)
                    .is_ok()
            );

            // Rehearsal finding 3 (tx 03684d41…): omitting `(schedule, native)` makes both the
            // pre-send check and the dry-run report refuse with a plain message.
            let malformed_top_up: Vec<AccountMention> = top_up_mentions
                .into_iter()
                .filter(|m| {
                    !(m.identity.account_id() == schedule
                        && m.program_account_id == NATIVE_TOKEN_PROGRAM_ID)
                })
                .collect();
            let malformed_declared = declared_actors_from_mentions(&malformed_top_up);
            let pre_send_err =
                crate::lez::check_declared_transfer_credits(&malformed_declared, &top_up_credits)
                    .unwrap_err()
                    .to_string();
            assert!(
                pre_send_err.contains("undeclared")
                    && pre_send_err.contains("fee float top-up")
                    && pre_send_err.contains("nothing was submitted"),
                "{pre_send_err}"
            );
            let raw_report = "metered cycles:   86965\nwire bytes:       684\nfee at head:      701192\naction:           applies";
            let (dry_report, reason) = crate::lez::annotate_dry_run_credit_check(
                raw_report,
                &malformed_declared,
                &top_up_credits,
            );
            assert!(reason.is_some());
            assert!(!dry_report.contains("applies"), "{dry_report}");
            assert!(
                dry_report.contains("action: refused")
                    && dry_report.contains("credit check: REFUSED"),
                "{dry_report}"
            );

            // WithdrawFloat builder always declares both `(schedule, native)` and `(creator, native)`.
            let withdraw_mentions = LezBackend::build_withdraw_float_mentions(
                program,
                AccountIdentity::Public(creator),
                creator,
                schedule,
            );
            let withdraw_declared = declared_actors_from_mentions(&withdraw_mentions);
            assert!(
                withdraw_declared.contains(&(schedule.into_value(), native_prog)),
                "WithdrawFloat builder must declare (schedule, native): {withdraw_declared:?}"
            );
            assert!(
                withdraw_declared.contains(&(creator.into_value(), native_prog)),
                "WithdrawFloat builder must declare (creator, native): {withdraw_declared:?}"
            );
            let withdraw_credits = crate::lez::credits_for_withdraw_float(
                creator.into_value(),
                30_000_000,
                native_prog,
            );
            assert!(crate::lez::check_declared_transfer_credits(
                &withdraw_declared,
                &withdraw_credits
            )
            .is_ok());

            // Omitting `(creator, native)` from WithdrawFloat is refused by both pre-send and dry run.
            let malformed_withdraw: Vec<AccountMention> = withdraw_mentions
                .into_iter()
                .filter(|m| {
                    !(m.identity.account_id() == creator
                        && m.program_account_id == NATIVE_TOKEN_PROGRAM_ID)
                })
                .collect();
            let malformed_withdraw_declared = declared_actors_from_mentions(&malformed_withdraw);
            let (withdraw_dry, withdraw_reason) = crate::lez::annotate_dry_run_credit_check(
                raw_report,
                &malformed_withdraw_declared,
                &withdraw_credits,
            );
            assert!(withdraw_reason.is_some());
            assert!(!withdraw_dry.contains("applies"), "{withdraw_dry}");
            assert!(
                withdraw_dry.contains("fee float withdrawal"),
                "{withdraw_dry}"
            );
        }

        #[test]
        fn declared_actors_from_mentions_expands_blinded_private_openings() {
            let target = AccountId::new([0x22; 32]);
            let opening = [0x55; 32];
            let alias = target.blinded(&opening);
            let mut mention = AccountIdentity::PublicNoSign(target)
                .select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID);
            mention.address_openings.insert(opening);
            let declared = declared_actors_from_mentions(&[mention]);
            assert!(declared.contains(&(alias.into_value(), NATIVE_TOKEN_PROGRAM_ID.into_value())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{check_batch_simulation_revert, resolve_claim_destination};
    use crate::BackendError;

    #[test]
    fn batch_simulation_revert_refuses_submission_with_clear_message() {
        // Non-reverting simulation is allowed to proceed.
        assert!(check_batch_simulation_revert(120, None).is_ok());

        // Reverting simulation refuses with batch size, reason, and clear non-submission notice.
        let err = check_batch_simulation_revert(130, Some("Execution exceeded its cycle budget"))
            .unwrap_err();
        match err {
            BackendError::Io(msg) => {
                assert!(msg.contains("130"), "expected batch size in: {msg}");
                assert!(
                    msg.contains("Execution exceeded its cycle budget"),
                    "expected revert reason in: {msg}"
                );
                assert!(
                    msg.contains("refusing to send") && msg.contains("nothing was submitted"),
                    "expected clear refusal in: {msg}"
                );
            }
            other => panic!("expected BackendError::Io, got {other:?}"),
        }

        // Empty revert string still refuses rather than sending.
        let empty_err = check_batch_simulation_revert(50, Some("   ")).unwrap_err();
        assert!(empty_err.to_string().contains("refusing to send"));
    }

    #[cfg(feature = "names")]
    #[test]
    fn get_actor_state_request_builds_actor_struct_not_bare_string() {
        use logos_rpc::{json, Client, MockRpc};
        use std::sync::Arc;

        let rpc = Arc::new(MockRpc::new());
        let cfg_acct = "3AZ2rjYYexampleConfigAccount";
        let program = "Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE";
        rpc.push_ok("getAccountView", json!(null));
        let client = Client::new(rpc.clone());
        assert_eq!(
            client.get_actor_state(cfg_acct, program).unwrap(),
            Vec::<u8>::new()
        );

        let calls = rpc.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].method, "getAccountView");
        assert_eq!(
            calls[0].params,
            json!([{ "account_id": cfg_acct, "program_account_id": program }])
        );
        assert!(
            !calls[0].params[0].is_string(),
            "getAccountView must never send a bare string account param"
        );
    }

    #[cfg(all(feature = "lez", feature = "guard"))]
    #[test]
    fn fetch_on_chain_config_uses_actor_struct_and_fails_closed() {
        use logos_rpc::{json, Client, MockRpc, RpcError};
        use std::sync::Arc;

        let program = [0x11u8; 32];
        let token_program = [0x22u8; 32];
        let program_id = lee_core::account::AccountId::new(program);
        let cfg_id = vesting_program::config_address(&program_id);
        let cfg_state = vesting_program::ConfigState {
            tag: vesting_program::CONFIG_STATE_TAG,
            version: vesting_program::CONFIG_VERSION,
            token_program: lee_core::account::AccountId::new(token_program),
        };
        let encoded = borsh::to_vec(&cfg_state).unwrap();

        let rpc = Arc::new(MockRpc::new());
        // 1. Valid initialized config.
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program_id.to_string(): encoded } } }),
        );
        // 2. Uninitialized account (null).
        rpc.push_ok("getAccountView", json!(null));
        // 3. Uninitialized actor state (program absent in actor_states).
        rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
        // 4. Corrupt borsh bytes -> fail closed.
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program_id.to_string(): [1, 2, 3] } } }),
        );
        // 5. RPC error -> fail closed.
        rpc.push(
            "getAccountView",
            Err(RpcError::Server {
                code: -32602,
                message: "invalid params".into(),
            }),
        );

        let client = Client::new(rpc.clone());
        let got = super::fetch_on_chain_config_with_client(&client, program).unwrap();
        assert_eq!(got, Some(cfg_state));
        assert_eq!(
            super::fetch_on_chain_config_with_client(&client, program).unwrap(),
            None
        );
        assert_eq!(
            super::fetch_on_chain_config_with_client(&client, program).unwrap(),
            None
        );
        assert!(super::fetch_on_chain_config_with_client(&client, program).is_err());
        assert!(super::fetch_on_chain_config_with_client(&client, program).is_err());

        // Every request must send the Actor struct `{ account_id, program_account_id }`, never a bare string.
        let calls = rpc.calls();
        assert_eq!(calls.len(), 5);
        for call in calls {
            assert_eq!(call.method, "getAccountView");
            let arr = call.params.as_array().expect("params must be an array");
            assert_eq!(arr.len(), 1);
            assert!(
                !arr[0].is_string(),
                "getAccountView must never send a bare string account param"
            );
            assert_eq!(
                arr[0],
                json!({
                    "account_id": cfg_id.to_string(),
                    "program_account_id": program_id.to_string(),
                })
            );
        }
    }

    #[test]
    fn pr3_lez_rejects_private_claim_target_not_in_wallet_private_accounts() {
        let beneficiary = [1u8; 32];
        let public_account = [2u8; 32];
        let private_account = [3u8; 32];

        let resolve = |id: [u8; 32]| (id == private_account).then_some("priv-identity");

        // Target is a public (or unknown) account: rejected before building any tx.
        let err = resolve_claim_destination(true, beneficiary, Some(public_account), resolve)
            .unwrap_err();
        match err {
            BackendError::Io(msg) => {
                assert_eq!(
                    msg,
                    "the claim target is not a private account of this wallet"
                );
            }
            other => panic!("expected BackendError::Io, got {other:?}"),
        }

        // No queued target falls back to the (public) beneficiary: also rejected.
        let fallback_err = resolve_claim_destination(true, beneficiary, None, resolve).unwrap_err();
        assert!(fallback_err
            .to_string()
            .contains("not a private account of this wallet"));

        // A real private account of the wallet is accepted.
        let ok =
            resolve_claim_destination(true, beneficiary, Some(private_account), resolve).unwrap();
        assert_eq!(ok, (private_account, Some("priv-identity")));

        // A public claim ignores any stale queued target and never requires a private account.
        let pub_ok = resolve_claim_destination(
            false,
            beneficiary,
            Some(private_account),
            |_| -> Option<&str> { panic!("public claim must not resolve private accounts") },
        )
        .unwrap();
        assert_eq!(pub_ok, (beneficiary, None));
    }

    #[test]
    fn pr3_lez_client_claim_private_refuses_public_target_via_wallet_lookup() {
        use crate::{AccountRef, Backend, Client, ScheduleId};
        use std::collections::BTreeMap;
        use vesting_core::{CreateParams, Event, Schedule, Timestamp};

        struct WalletLookupBackend {
            now: Timestamp,
            next: ScheduleId,
            schedules: BTreeMap<ScheduleId, Schedule>,
            pending: Option<(ScheduleId, Schedule)>,
            claim_target: Option<[u8; 32]>,
            private_accounts: Vec<[u8; 32]>,
            submitted_txs: usize,
        }

        impl Backend for WalletLookupBackend {
            fn now(&self) -> Timestamp {
                self.now
            }
            fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
                self.schedules
                    .get(&id)
                    .cloned()
                    .ok_or(BackendError::NotFound(id))
            }
            fn store(&mut self, id: ScheduleId, state: &Schedule) -> Result<(), BackendError> {
                self.pending = Some((id, state.clone()));
                Ok(())
            }
            fn next_id(&mut self) -> ScheduleId {
                let id = self.next;
                self.next += 1;
                id
            }
            fn list(&self) -> Vec<(ScheduleId, Schedule)> {
                self.schedules
                    .iter()
                    .map(|(&id, s)| (id, s.clone()))
                    .collect()
            }
            fn set_claim_target(&mut self, target: [u8; 32]) {
                self.claim_target = Some(target);
            }
            fn submit(&mut self, event: &Event) -> Result<(), BackendError> {
                let (id, state) = self.pending.take().unwrap();
                let target = self.claim_target.take();
                if let Event::Claimed { to_private, .. } = event {
                    let private_accounts = &self.private_accounts;
                    resolve_claim_destination(*to_private, state.beneficiary, target, |t| {
                        private_accounts.contains(&t).then_some(t)
                    })?;
                }
                self.submitted_txs += 1;
                self.schedules.insert(id, state);
                Ok(())
            }
            fn estimate_fee(
                &mut self,
                _id: ScheduleId,
                state: &Schedule,
                event: &Event,
            ) -> Result<Option<crate::FeeEstimate>, BackendError> {
                let target = self.claim_target.take();
                if let Event::Claimed { to_private, .. } = event {
                    let private_accounts = &self.private_accounts;
                    resolve_claim_destination(*to_private, state.beneficiary, target, |t| {
                        private_accounts.contains(&t).then_some(t)
                    })?;
                }
                Ok(None)
            }
        }

        let creator = [0x01; 32];
        let beneficiary_public = [0x02; 32];
        let other_public = [0x03; 32];
        let private_acct = [0x04; 32];

        let backend = WalletLookupBackend {
            now: 500,
            next: 0,
            schedules: BTreeMap::new(),
            pending: None,
            claim_target: None,
            private_accounts: vec![private_acct],
            submitted_txs: 0,
        };
        let mut client = Client::new(backend);
        let (id, _, _) = client
            .create(CreateParams::linear(
                creator,
                beneficiary_public,
                [0u8; 32],
                1_000,
                0,
                1_000,
            ))
            .unwrap();
        assert_eq!(client.backend().submitted_txs, 1);

        // Even when CLI `claim --to-private <public>` wraps a PUBLIC account in AccountRef::private,
        // the LEZ wallet lookup refuses both `pre_claim_summary` and `claim_private` before submit.
        let sum_err = client
            .pre_claim_summary(id, beneficiary_public, AccountRef::private(other_public))
            .unwrap_err();
        assert!(
            sum_err
                .to_string()
                .contains("not a private account of this wallet"),
            "{sum_err}"
        );
        let claim_err = client
            .claim_private(id, beneficiary_public, AccountRef::private(other_public))
            .unwrap_err();
        assert!(
            claim_err
                .to_string()
                .contains("not a private account of this wallet"),
            "{claim_err}"
        );
        assert_eq!(client.backend().submitted_txs, 1);
        assert_eq!(client.backend().load(id).unwrap().claimed, 0);

        // A real private account known to the wallet succeeds.
        let (_, amount, _) = client
            .claim_private(id, beneficiary_public, AccountRef::private(private_acct))
            .unwrap();
        assert_eq!(amount, 500);
        assert_eq!(client.backend().submitted_txs, 2);
        assert_eq!(client.backend().load(id).unwrap().claimed, 500);
    }

    #[test]
    fn resolve_token_account_uses_owner_else_ata_else_wallet_holding_else_fixed_ata() {
        let owner = [0x11; 32];
        let def = [0x22; 32];
        let other_def = [0x33; 32];
        let ata = [0x44; 32];
        let other_acct_small = [0x55; 32];
        let other_acct_big = [0x66; 32];

        // (a) Owner holds this token -> returns owner (even if ATA and other accounts also exist).
        let got = super::resolve_token_account(
            owner,
            def,
            Some((def, 500)),
            ata,
            Some((def, 100)),
            &[(other_acct_big, def, 9_000)],
        );
        assert_eq!(
            got,
            crate::TokenAccount {
                account: owner,
                exists: true,
                balance: 500,
                is_ata: false,
            }
        );

        // (b) Owner holds another token, ATA exists -> returns ATA with its balance.
        let got = super::resolve_token_account(
            owner,
            def,
            Some((other_def, 999)),
            ata,
            Some((def, 250)),
            &[(other_acct_big, def, 9_000)],
        );
        assert_eq!(
            got,
            crate::TokenAccount {
                account: ata,
                exists: true,
                balance: 250,
                is_ata: true,
            }
        );

        // (c) Neither owner nor ATA holds this token, but another wallet account holds it ->
        // picks the wallet's ordinary holding with the largest balance (`is_ata: false`).
        let got = super::resolve_token_account(
            owner,
            def,
            Some((other_def, 999)),
            ata,
            None,
            &[
                (other_acct_small, def, 100),
                (other_acct_big, def, 750),
                ([0x77; 32], other_def, 99_999),
            ],
        );
        assert_eq!(
            got,
            crate::TokenAccount {
                account: other_acct_big,
                exists: true,
                balance: 750,
                is_ata: false,
            }
        );

        // (d) No account in the wallet holds this token -> returns fixed ATA with exists = false.
        let got = super::resolve_token_account(
            owner,
            def,
            None,
            ata,
            None,
            &[([0x77; 32], other_def, 99_999)],
        );
        assert_eq!(
            got,
            crate::TokenAccount {
                account: ata,
                exists: false,
                balance: 0,
                is_ata: true,
            }
        );
    }

    #[test]
    fn extended_tx_poll_detects_timeout_finds_late_tx_and_stops_after_window() {
        assert!(super::is_inclusion_timeout_error(
            "Transaction not found in preconfigured amount of blocks"
        ));
        assert!(super::is_inclusion_timeout_error(
            "abcd not included: Transaction not found in preconfigured amount of blocks"
        ));
        assert!(!super::is_inclusion_timeout_error("insufficient balance"));
        assert_eq!(super::TX_EXTRA_POLL_TIMEOUT_SECS, 300);
        assert_eq!(super::TX_EXTRA_POLL_INTERVAL_SECS, 15);
        assert_eq!(super::TX_EXTRA_POLL_ATTEMPTS, 20);

        // Found on the 3rd retry (after 3 sleeps): returns Some.
        let mut checks = 0usize;
        let mut sleeps = 0usize;
        let found: Option<u64> = super::poll_for_tx_until::<u64, String, _, _>(
            5,
            || {
                checks += 1;
                Ok((checks == 4).then_some(16311))
            },
            || sleeps += 1,
        )
        .unwrap();
        assert_eq!(found, Some(16311));
        assert_eq!(checks, 4);
        assert_eq!(sleeps, 3);

        // Never found: sleeps exactly `retries` times and returns None.
        let mut checks = 0usize;
        let mut sleeps = 0usize;
        let missing: Option<u64> = super::poll_for_tx_until::<u64, String, _, _>(
            3,
            || {
                checks += 1;
                Ok(None)
            },
            || sleeps += 1,
        )
        .unwrap();
        assert_eq!(missing, None);
        assert_eq!(checks, 4);
        assert_eq!(sleeps, 3);
    }

    #[test]
    fn poll_for_tx_forever_backs_off_to_15s_and_never_gives_up() {
        assert_eq!(super::poll_delay_secs(0), 5);
        assert_eq!(super::poll_delay_secs(1), 10);
        assert_eq!(super::poll_delay_secs(2), 15);
        assert_eq!(super::poll_delay_secs(50), 15);

        let mut checks = 0usize;
        let mut delays = Vec::new();
        let found: u64 = super::poll_for_tx_forever::<u64, String, _, _>(
            || {
                checks += 1;
                Ok((checks == 25).then_some(42_000))
            },
            |secs| delays.push(secs),
        )
        .unwrap();
        assert_eq!(found, 42_000);
        assert_eq!(checks, 25);
        assert_eq!(delays.len(), 24);
        assert_eq!(&delays[..4], &[5, 10, 15, 15]);
        assert!(delays[2..].iter().all(|&d| d == 15));
    }

    #[test]
    fn poll_for_tx_finality_handles_included_gone_re_included_and_final_at_6_blocks() {
        use super::{
            is_tx_final, poll_for_tx_finality, tx_confirmations, FinalizedTx, TxChainObservation,
            TxCheckOutcome, TX_FINALITY_DEPTH,
        };

        assert_eq!(TX_FINALITY_DEPTH, 6);
        assert_eq!(tx_confirmations(16_812, 16_812), 0);
        assert_eq!(tx_confirmations(16_812, 16_817), 5);
        assert!(!is_tx_final(16_812, 16_817));
        assert!(is_tx_final(16_812, 16_818));

        let script = vec![
            // First included in block 16812 (not final yet).
            TxCheckOutcome::InBlock {
                block: 16_812,
                tip: 16_812,
                reverted: Some(false),
            },
            TxCheckOutcome::InBlock {
                block: 16_812,
                tip: 16_815,
                reverted: Some(false),
            },
            // Transient RPC error must NOT falsely flip back to Pending.
            TxCheckOutcome::TransientError,
            // Network un-does block 16812: transaction is in no block yet.
            TxCheckOutcome::NotInBlock,
            TxCheckOutcome::NotInBlock,
            // Re-included in block 16827, still not final at depth 5.
            TxCheckOutcome::InBlock {
                block: 16_827,
                tip: 16_827,
                reverted: Some(false),
            },
            TxCheckOutcome::InBlock {
                block: 16_827,
                tip: 16_832,
                reverted: Some(false),
            },
            // 6 blocks deep -> final!
            TxCheckOutcome::InBlock {
                block: 16_827,
                tip: 16_833,
                reverted: Some(false),
            },
        ];
        let mut idx = 0usize;
        let mut seen = Vec::new();
        let mut sleeps = Vec::new();
        let finalized: FinalizedTx = poll_for_tx_finality::<String, _, _, _>(
            TX_FINALITY_DEPTH,
            || {
                let item = script[idx].clone();
                idx += 1;
                Ok(item)
            },
            |obs| seen.push(obs.clone()),
            |secs| sleeps.push(secs),
        )
        .unwrap();

        assert_eq!(
            finalized,
            FinalizedTx {
                block: 16_827,
                tip: 16_833,
                reverted: Some(false),
            }
        );
        assert_eq!(
            seen,
            vec![
                TxChainObservation::Included {
                    block: 16_812,
                    tip: 16_812,
                    confirmations: 0,
                    reverted: Some(false),
                },
                TxChainObservation::Included {
                    block: 16_812,
                    tip: 16_815,
                    confirmations: 3,
                    reverted: Some(false),
                },
                TxChainObservation::Pending,
                TxChainObservation::Included {
                    block: 16_827,
                    tip: 16_827,
                    confirmations: 0,
                    reverted: Some(false),
                },
                TxChainObservation::Included {
                    block: 16_827,
                    tip: 16_832,
                    confirmations: 5,
                    reverted: Some(false),
                },
                TxChainObservation::Included {
                    block: 16_827,
                    tip: 16_833,
                    confirmations: 6,
                    reverted: Some(false),
                },
            ]
        );
        assert_eq!(sleeps.len(), 7);
    }

    #[test]
    fn compute_fee_charged_handles_token_claim_native_claim_create_and_concurrent_credit() {
        use super::compute_fee_charged;

        // Public token claim where execution base fee moved 8 -> 9:
        // balance dropped by exactly 866,016 LEZ with 0 non-fee native delta.
        assert_eq!(
            compute_fee_charged(Some(10_000_000), Some(9_133_984), Some(0)),
            Some(866_016)
        );
        // Public native claim to self (claimed 500,000 LEZ, paid 466,192 LEZ fee):
        // net balance increased by 33,808 LEZ; fee = (10,000,000 + 500,000) - 10,033,808.
        assert_eq!(
            compute_fee_charged(Some(10_000_000), Some(10_033_808), Some(500_000)),
            Some(466_192)
        );
        // Native create depositing 1,000,000 LEZ and paying 734,968 LEZ fee:
        assert_eq!(
            compute_fee_charged(Some(10_000_000), Some(8_265_032), Some(-1_000_000)),
            Some(734_968)
        );
        // Unrelated incoming transfer in the same block exceeds fee -> None (never bogus/negative).
        assert_eq!(
            compute_fee_charged(Some(10_000_000), Some(15_000_000), Some(0)),
            None
        );
        // Unknown balance or unknown non-fee delta -> None.
        assert_eq!(compute_fee_charged(None, Some(9_000_000), Some(0)), None);
        assert_eq!(compute_fee_charged(Some(10_000_000), None, Some(0)), None);
        assert_eq!(
            compute_fee_charged(Some(10_000_000), Some(9_000_000), None),
            None
        );
    }

    #[test]
    fn wallet_sync_stamp_reuses_within_ttl_and_invalidates_on_age_gas_or_storage_change() {
        use super::{WalletSyncStamp, WALLET_SYNC_CACHE_TTL};
        use std::time::{Duration, Instant, SystemTime};

        let t0 = Instant::now();
        let mtime = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        let stamp = WalletSyncStamp {
            synced_at: t0,
            gas_limit: None,
            storage_len: Some(4096),
            storage_mtime: mtime,
        };
        // Fresh within TTL and unchanged gas_limit/storage -> skip wallet sync.
        assert!(stamp.is_fresh(
            t0 + Duration::from_secs(5),
            WALLET_SYNC_CACHE_TTL,
            None,
            Some(4096),
            mtime,
        ));
        // Past TTL -> re-sync.
        assert!(!stamp.is_fresh(
            t0 + WALLET_SYNC_CACHE_TTL,
            WALLET_SYNC_CACHE_TTL,
            None,
            Some(4096),
            mtime,
        ));
        // Gas limit changed -> re-sync.
        assert!(!stamp.is_fresh(
            t0 + Duration::from_secs(2),
            WALLET_SYNC_CACHE_TTL,
            Some(500_000),
            Some(4096),
            mtime,
        ));
        // Storage size changed -> re-sync.
        assert!(!stamp.is_fresh(
            t0 + Duration::from_secs(2),
            WALLET_SYNC_CACHE_TTL,
            None,
            Some(4200),
            mtime,
        ));
        // Storage mtime changed -> re-sync.
        assert!(!stamp.is_fresh(
            t0 + Duration::from_secs(2),
            WALLET_SYNC_CACHE_TTL,
            None,
            Some(4096),
            Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_005)),
        ));
    }

    #[test]
    fn dry_run_and_sdk_fee_check_compare_payer_balance_with_fee_reserve() {
        use super::{annotate_dry_run_report, check_fee_reserve};
        use crate::{FeeEstimate, FeePayer};

        // Exact figures from the 2026-12-14 batch of 74: payer held MORE than the fee
        // (46,642,631 > 45,780,760) but LESS than the fee reserve (57,180,552).
        let short_est = FeeEstimate {
            fee: 45_780_760,
            reserve: 57_180_552,
            payer: FeePayer::Caller,
            available: Some(46_642_631),
            revert_reason: None,
        };
        assert_eq!(short_est.needed(), 57_180_552);
        assert_eq!(short_est.covered(), Some(false));
        assert_eq!(short_est.shortfall(), Some(10_537_921));

        // SDK preflight check refuses before sending and prints exact shortfall in plain words.
        let err = check_fee_reserve(&short_est).unwrap_err().to_string();
        assert!(err.contains("46642631"), "{err}");
        assert!(err.contains("57180552"), "{err}");
        assert!(err.contains("10537921"), "{err}");
        assert!(err.contains("short"), "{err}");
        assert!(err.contains("nothing was submitted"), "{err}");

        // Dry-run report must NOT say `action: applies` when payer cannot cover the reserve.
        let raw = "metered cycles: 5699894\nwire bytes: 22701\nfee at head: 45780760\nreserve at head: 57180552\naction: applies";
        let annotated = annotate_dry_run_report(raw, &short_est);
        assert!(
            !annotated.contains("action: applies"),
            "dry run must not say applies when reserve is short:\n{annotated}"
        );
        assert!(annotated.contains("action: refused"), "{annotated}");
        assert!(annotated.contains("fee check: NOT ENOUGH"), "{annotated}");
        assert!(annotated.contains("46642631"), "{annotated}");
        assert!(annotated.contains("57180552"), "{annotated}");
        assert!(annotated.contains("10537921 LEZ short"), "{annotated}");

        // Once payer holds the full reserve, both check and dry-run report pass cleanly.
        let ok_est = FeeEstimate {
            available: Some(57_180_552),
            ..short_est.clone()
        };
        assert_eq!(ok_est.covered(), Some(true));
        assert_eq!(ok_est.shortfall(), None);
        assert!(check_fee_reserve(&ok_est).is_ok());
        let ok_annotated = annotate_dry_run_report(raw, &ok_est);
        assert!(ok_annotated.contains("action: applies"), "{ok_annotated}");
        assert!(ok_annotated.contains("fee check: ok"), "{ok_annotated}");

        // A reverting dry run keeps its revert text untouched.
        let rev_est = FeeEstimate {
            revert_reason: Some("Execution exceeded its cycle budget".into()),
            ..short_est
        };
        let rev_raw = "action: REVERTS (Execution exceeded its cycle budget)";
        assert_eq!(annotate_dry_run_report(rev_raw, &rev_est), rev_raw);
    }

    #[test]
    fn timeout_create_formats_show_tx_hint_and_tracks_pending_schedule_for_list() {
        use super::{
            extract_tx_id_from_not_included, format_timeout_submit_error, PendingScheduleTracker,
        };

        let tx_id = "de0fdd4937709cdaf7d077fedee4a40dd87538f5e3c9768ef94666d18a6a20ce";
        let raw_timeout = BackendError::Io(format!(
            "{tx_id} not included: Transaction not found in preconfigured amount of blocks"
        ));
        assert_eq!(
            extract_tx_id_from_not_included(&raw_timeout.to_string()),
            Some(tx_id)
        );
        let msg = format_timeout_submit_error(&raw_timeout).expect("timeout hint");
        assert!(
            msg.contains("not included: Transaction not found in preconfigured amount of blocks"),
            "{msg}"
        );
        assert!(msg.contains(tx_id), "{msg}");
        assert!(
            msg.contains(&format!(
                "It may still be included. Check with `vesting show-tx {tx_id}` before sending again."
            )),
            "{msg}"
        );

        let not_confirmed = BackendError::NotConfirmed { hash: tx_id.into() };
        let msg2 = format_timeout_submit_error(&not_confirmed).expect("not confirmed hint");
        assert!(msg2.contains(tx_id), "{msg2}");
        assert!(
            msg2.contains(&format!(
                "It may still be included. Check with `vesting show-tx {tx_id}` before sending again."
            )),
            "{msg2}"
        );

        // Unrelated errors return None.
        assert_eq!(
            format_timeout_submit_error(&BackendError::Io("insufficient funds".into())),
            None
        );

        // Pending schedule tracker: timed-out create is stored as pending (next advances),
        // stays pending while absent from chain, and is promoted into `ids` once it exists.
        let mut tracker = PendingScheduleTracker::default();
        let addr_hex = "ab".repeat(32);
        tracker.record_pending(&[(0, addr_hex.clone())]);
        assert_eq!(tracker.next, 1);
        assert!(tracker.ids.is_empty());
        assert_eq!(tracker.pending.get(&0), Some(&addr_hex));

        // Not yet on chain -> remains pending.
        assert!(tracker.promote_existing(|_| false).is_empty());
        assert!(tracker.ids.is_empty());
        assert!(tracker.pending.contains_key(&0));

        // Once on chain -> promoted into `ids` so `list` picks it up.
        let promoted = tracker.promote_existing(|a| a == addr_hex);
        assert_eq!(promoted, vec![(0, addr_hex.clone())]);
        assert_eq!(tracker.ids.get(&0), Some(&addr_hex));
        assert!(tracker.pending.is_empty());
    }

    #[test]
    fn existing_schedule_on_chain_is_caught_before_simulating_with_import_hint() {
        use super::check_create_schedules_not_on_chain;

        let existing = "9HVNt1zShUwxMutJArTowr2d9Z1NLrfJmsjLD9v9g62q".to_string();
        let fresh = "2v6o6r2R8NwZ6rANAypvAPMdb5XyZMCt2FyznJciBEA2".to_string();

        // Fresh schedule passes cleanly.
        assert!(check_create_schedules_not_on_chain(&[fresh.clone()], |_| Ok(false)).is_ok());

        // Existing schedule is refused before simulating with the exact import hint.
        let err = check_create_schedules_not_on_chain(&[fresh, existing.clone()], |addr| {
            Ok(addr == existing)
        })
        .unwrap_err();
        assert!(
            matches!(err, BackendError::AlreadyExists { ref address } if address == &existing),
            "{err:?}"
        );
        assert_eq!(
            err.to_string(),
            format!(
                "That schedule already exists on the chain (an earlier send landed). Run `vesting import {existing}` to add it to your list."
            )
        );
    }

    #[test]
    fn dry_run_error_does_not_prefix_backend_io_error() {
        let err = BackendError::DryRun("cycles: 50000\nfee: 400000".into());
        let text = err.to_string();
        assert!(text.starts_with("dry run:\n"), "{text}");
        assert!(!text.contains("backend I/O error"), "{text}");
    }

    #[cfg(feature = "guard")]
    #[test]
    fn parse_get_transaction_result_handles_null_and_block_pair() {
        assert_eq!(
            super::parse_get_transaction_result(&serde_json::Value::Null).unwrap(),
            None
        );
        let pair = serde_json::json!([{"Public": {}}, 16311]);
        let (_, block) = super::parse_get_transaction_result(&pair)
            .unwrap()
            .expect("found");
        assert_eq!(block, 16311);
    }

    #[cfg(feature = "names")]
    #[test]
    fn derive_token_account_is_deterministic_and_encodes_ata_create() {
        let profile = crate::network::default_profile();
        let ata_prog = profile
            .ata
            .expect("built-in testnet profile has programs.ata");
        let tok_prog = profile
            .token
            .expect("built-in testnet profile has programs.token");
        let owner = crate::names::parse_address("C9AWKV37TC5Nq9LJp961Yv31qY6qBxhyZQsbutsa7aQm")
            .expect("owner base58");
        let def = crate::names::parse_address("HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb")
            .expect("TKNA base58");

        let (ata1, seed1) = super::derive_token_account(ata_prog, tok_prog, owner, def);
        let (ata2, seed2) = super::derive_token_account(ata_prog, tok_prog, owner, def);
        assert_eq!(ata1, ata2);
        assert_eq!(seed1, seed2);
        assert_ne!(ata1, owner);
        assert_ne!(ata1, def);

        // Matches logos_accounts::derive_pda(&ata_prog, &seed1).
        let pda = logos_accounts::derive_pda(&logos_accounts::AccountId::new(ata_prog), &seed1);
        assert_eq!(ata1, pda.into_value());

        // Different owner or different definition yields a different fixed account.
        let (ata_other_owner, _) = super::derive_token_account(ata_prog, tok_prog, [0x99; 32], def);
        assert_ne!(ata1, ata_other_owner);

        // Borsh encoding of ata_core::Message::Create roundtrips cleanly.
        let bytes = super::encode_ata_create(tok_prog, owner, def);
        assert_eq!(bytes.len(), 1 + 32 + 32 + 32);
        let decoded: ata_core::Message = borsh::from_slice(&bytes).expect("decode ata Create");
        assert_eq!(
            decoded,
            ata_core::Message::Create {
                token_program_id: lee_core::account::AccountId::new(tok_prog),
                owner: lee_core::account::AccountId::new(owner),
                definition: lee_core::account::AccountId::new(def),
            }
        );
    }

    #[test]
    fn v09_wallet_init_policy_refuses_implicit_creation_and_empty_password_without_flag() {
        use super::{
            format_wallet_init_notice, missing_wallet_message, parse_wallet_init_args,
            resolve_new_wallet_password, WalletInitArgs,
        };
        use std::path::Path;

        // Missing wallet message refuses implicit creation and names `wallet init`.
        let msg =
            missing_wallet_message(Path::new("/tmp/my-wallet"), "https://testnet.lez.logos.co");
        assert!(msg.contains("will not create a wallet implicitly"), "{msg}");
        assert!(msg.contains("wallet init"), "{msg}");
        assert!(msg.contains("--allow-empty-password"), "{msg}");

        // Parsing `wallet init` args.
        assert_eq!(
            parse_wallet_init_args(&["account".into(), "new".into()]).unwrap(),
            WalletInitArgs::Forward
        );
        assert_eq!(
            parse_wallet_init_args(&["init".into()]).unwrap(),
            WalletInitArgs::Init {
                allow_empty_password: false
            }
        );
        assert_eq!(
            parse_wallet_init_args(&["init".into(), "--allow-empty-password".into()]).unwrap(),
            WalletInitArgs::Init {
                allow_empty_password: true
            }
        );
        assert!(parse_wallet_init_args(&["init".into(), "--bogus".into()]).is_err());

        // Empty password via env or prompt is refused without --allow-empty-password.
        let err = resolve_new_wallet_password(false, Some(String::new()), false, || {
            panic!("must not prompt")
        })
        .unwrap_err();
        assert!(err.contains("--allow-empty-password"), "{err}");

        let err = resolve_new_wallet_password(false, None, false, || panic!("no tty")).unwrap_err();
        assert!(err.contains("--allow-empty-password"), "{err}");

        let err = resolve_new_wallet_password(false, None, true, || Ok(String::new())).unwrap_err();
        assert!(err.contains("--allow-empty-password"), "{err}");

        // Non-empty password from prompt or env succeeds.
        assert_eq!(
            resolve_new_wallet_password(false, Some("s3cr3t".into()), false, || {
                panic!("env overrides prompt")
            })
            .unwrap(),
            "s3cr3t"
        );
        assert_eq!(
            resolve_new_wallet_password(false, None, true, || Ok("typed-pw".into())).unwrap(),
            "typed-pw"
        );

        // Empty password succeeds ONLY when --allow-empty-password is set.
        assert_eq!(
            resolve_new_wallet_password(true, Some(String::new()), false, || {
                panic!("must not prompt")
            })
            .unwrap(),
            ""
        );
        assert_eq!(
            resolve_new_wallet_password(true, None, false, || panic!("must not prompt")).unwrap(),
            ""
        );

        // Recovery phrase notice prints the phrase once with a clear write-it-down warning.
        let phrase = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu";
        let enc = format_wallet_init_notice(phrase, Path::new("/tmp/w"), true);
        assert!(enc.contains(phrase), "{enc}");
        assert!(
            enc.contains("ONLY ONCE") && enc.contains("Write down"),
            "{enc}"
        );
        assert!(enc.contains("enabled"), "{enc}");

        let unenc = format_wallet_init_notice(phrase, Path::new("/tmp/w"), false);
        assert!(unenc.contains(phrase), "{unenc}");
        assert!(unenc.contains("--allow-empty-password"), "{unenc}");
    }

    #[test]
    fn v05_sink_checks_refuse_zero_schedule_and_program_accounts() {
        use super::{check_sink_beneficiary, check_sink_claim_destination};

        let prog = [0xAA; 32];
        let cfg = [0xAB; 32];
        let sched = [0xCC; 32];
        let normal = [0x22; 32];

        // Zero beneficiary refused.
        let err = check_sink_beneficiary([0u8; 32], Some(sched), &[prog, cfg]).unwrap_err();
        assert!(err.to_string().contains("zero address"), "{err}");

        // Beneficiary == schedule account refused.
        let err = check_sink_beneficiary(sched, Some(sched), &[prog, cfg]).unwrap_err();
        assert!(err.to_string().contains("schedule's own account"), "{err}");

        // Beneficiary == program or config account refused.
        let err = check_sink_beneficiary(prog, Some(sched), &[prog, cfg]).unwrap_err();
        assert!(err.to_string().contains("program's own accounts"), "{err}");
        let err = check_sink_beneficiary(cfg, Some(sched), &[prog, cfg]).unwrap_err();
        assert!(err.to_string().contains("program's own accounts"), "{err}");

        // Normal beneficiary accepted.
        assert!(check_sink_beneficiary(normal, Some(sched), &[prog, cfg]).is_ok());

        // Claim destination == schedule account or zero refused; normal accepted.
        let err = check_sink_claim_destination(sched, Some(sched)).unwrap_err();
        assert!(err.to_string().contains("schedule's own account"), "{err}");
        let err = check_sink_claim_destination([0u8; 32], Some(sched)).unwrap_err();
        assert!(err.to_string().contains("zero address"), "{err}");
        assert!(check_sink_claim_destination(normal, Some(sched)).is_ok());
    }

    #[test]
    fn dry_run_and_pre_send_refuse_undeclared_credited_accounts_for_every_transfer_instruction() {
        use super::{
            annotate_dry_run_credit_check, annotate_dry_run_report,
            check_declared_transfer_credits, credits_for_cancel, credits_for_claim,
            credits_for_create, credits_for_native_transfer, credits_for_top_up_float,
            credits_for_withdraw_float, CreditedAsset,
        };
        use crate::{FeeEstimate, FeePayer};

        let native = [0x00; 32];
        let token_prog = [0xBB; 32];
        let vest_prog = [0xAA; 32];
        let creator = [0x01; 32];
        let bene = [0x02; 32];
        let alias = [0x22; 32];
        let payer = [0x04; 32];
        let sched = [0x11; 32];

        // Exact padded format printed by WalletCore's DryRunReport (rehearsal step 5e).
        let raw_padded = "metered cycles:   86965\nwire bytes:       684\nfee at head:      701192\naction:           applies";

        // 1. TopUpFloat omitting `(sched, native)` (rehearsal tx 03684d41…): refused in dry run & pre-send.
        let top_up_credits = credits_for_top_up_float(sched, 10_000_000, native);
        let declared_missing_sched_native =
            vec![(payer, vest_prog), (payer, native), (sched, vest_prog)];
        let err = check_declared_transfer_credits(&declared_missing_sched_native, &top_up_credits)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("fee float top-up")
                && err.contains(&hex::encode(sched))
                && err.contains("nothing was submitted"),
            "{err}"
        );
        let (dry, reason) = annotate_dry_run_credit_check(
            raw_padded,
            &declared_missing_sched_native,
            &top_up_credits,
        );
        assert!(reason.is_some());
        assert!(!dry.contains("applies"), "{dry}");
        assert!(
            dry.contains("action: refused") && dry.contains("credit check: REFUSED"),
            "{dry}"
        );
        // Once `revert_reason` is populated from the credit check, `annotate_dry_run_report` keeps
        // the credit refusal and never appends `fee check: ok`.
        let est = FeeEstimate {
            fee: 701_192,
            reserve: 80_005_472,
            payer: FeePayer::Caller,
            available: Some(1_000_000_000),
            revert_reason: reason,
        };
        let final_report = annotate_dry_run_report(&dry, &est);
        assert!(!final_report.contains("fee check: ok"), "{final_report}");
        assert!(
            final_report.contains("credit check: REFUSED"),
            "{final_report}"
        );
        // With `(sched, native)` declared: passes cleanly.
        let mut declared_ok = declared_missing_sched_native.clone();
        declared_ok.push((sched, native));
        assert!(check_declared_transfer_credits(&declared_ok, &top_up_credits).is_ok());
        assert_eq!(
            annotate_dry_run_credit_check(raw_padded, &declared_ok, &top_up_credits).1,
            None
        );

        // 2. WithdrawFloat omitting `(creator, native)`: refused.
        let withdraw_credits = credits_for_withdraw_float(creator, 30_000_000, native);
        let withdraw_missing_creator =
            vec![(creator, vest_prog), (sched, vest_prog), (sched, native)];
        let (dry, reason) =
            annotate_dry_run_credit_check(raw_padded, &withdraw_missing_creator, &withdraw_credits);
        assert!(reason.unwrap().contains("fee float withdrawal"));
        assert!(!dry.contains("applies"), "{dry}");
        assert!(check_declared_transfer_credits(
            &[
                (creator, vest_prog),
                (sched, vest_prog),
                (sched, native),
                (creator, native),
            ],
            &withdraw_credits
        )
        .is_ok());

        // 3. Private token claim: token payout `(alias, token_prog)`, fee reimbursement
        //    `(alias, native)`, AND automatic float refund `(creator, native)` on final claim.
        let tok_asset = CreditedAsset::Token {
            token_program: token_prog,
            native_program: native,
        };
        let priv_claim_credits = credits_for_claim(
            tok_asset, alias, true, 500_000, creator, 30_000_000, 10_000_000, true,
        );
        assert_eq!(priv_claim_credits.len(), 3);
        // Omitting `(alias, native)` (claim reimbursement) refuses dry run.
        let missing_reimb = vec![(alias, token_prog), (creator, native)];
        let (dry, reason) =
            annotate_dry_run_credit_check(raw_padded, &missing_reimb, &priv_claim_credits);
        assert!(reason.unwrap().contains("private claim fee reimbursement"));
        assert!(!dry.contains("applies"), "{dry}");
        // Omitting `(creator, native)` (automatic float refund on final claim) refuses dry run.
        let missing_auto_refund = vec![(alias, token_prog), (alias, native)];
        let (dry, reason) =
            annotate_dry_run_credit_check(raw_padded, &missing_auto_refund, &priv_claim_credits);
        assert!(reason.unwrap().contains("automatic fee float refund"));
        assert!(!dry.contains("applies"), "{dry}");
        // Omitting `(alias, token_prog)` (token payout) refuses dry run.
        let missing_token_payout = vec![(alias, native), (creator, native)];
        let (dry, reason) =
            annotate_dry_run_credit_check(raw_padded, &missing_token_payout, &priv_claim_credits);
        assert!(reason.unwrap().contains("token claim payout"));
        assert!(!dry.contains("applies"), "{dry}");
        // All three declared -> passes.
        assert!(check_declared_transfer_credits(
            &[(alias, token_prog), (alias, native), (creator, native)],
            &priv_claim_credits
        )
        .is_ok());

        // 4. Native claim omitting `(bene, native)`: refused.
        let nat_claim_credits = credits_for_claim(
            CreditedAsset::Native {
                native_program: native,
            },
            bene,
            false,
            1_000,
            creator,
            0,
            0,
            false,
        );
        let (dry, reason) = annotate_dry_run_credit_check(raw_padded, &[], &nat_claim_credits);
        assert!(reason.unwrap().contains("native claim payout"));
        assert!(!dry.contains("applies"), "{dry}");

        // 5. Cancel: native refund omitting `(creator, native)`, token refund omitting
        //    `(creator, token_prog)`, and zero-vested cancel auto-refund omitting `(creator, native)`.
        let nat_cancel_credits = credits_for_cancel(
            CreditedAsset::Native {
                native_program: native,
            },
            creator,
            900_000,
            0,
            false,
        );
        let (dry, reason) = annotate_dry_run_credit_check(raw_padded, &[], &nat_cancel_credits);
        assert!(reason.unwrap().contains("cancel refund"));
        assert!(!dry.contains("applies"), "{dry}");

        let tok_cancel_credits =
            credits_for_cancel(tok_asset, creator, 1_000_000, 30_000_000, true);
        assert_eq!(tok_cancel_credits.len(), 2);
        let (_, r1) =
            annotate_dry_run_credit_check(raw_padded, &[(creator, native)], &tok_cancel_credits);
        assert!(r1.unwrap().contains("cancel refund to creator's token"));
        let (_, r2) = annotate_dry_run_credit_check(
            raw_padded,
            &[(creator, token_prog)],
            &tok_cancel_credits,
        );
        assert!(r2.unwrap().contains("automatic fee float refund"));
        assert!(check_declared_transfer_credits(
            &[(creator, token_prog), (creator, native)],
            &tok_cancel_credits
        )
        .is_ok());

        // 6. Create (sponsored token): omits `(sched, native)` -> refused; omits `(sched, token_prog)` -> refused.
        let create_credits = credits_for_create(&[(sched, tok_asset, 1_000_000, 30_000_000)]);
        assert_eq!(create_credits.len(), 2);
        let (_, r_float) =
            annotate_dry_run_credit_check(raw_padded, &[(sched, token_prog)], &create_credits);
        assert!(r_float.unwrap().contains("fee float deposit"));
        let (_, r_escrow) =
            annotate_dry_run_credit_check(raw_padded, &[(sched, native)], &create_credits);
        assert!(r_escrow.unwrap().contains("token escrow deposit"));

        // 7. Direct native transfer omitting `(bene, native)`: refused.
        let xfer_credits = credits_for_native_transfer(bene, 500, native);
        let (dry, reason) =
            annotate_dry_run_credit_check(raw_padded, &[(payer, native)], &xfer_credits);
        assert!(reason.unwrap().contains("native LEZ transfer"));
        assert!(!dry.contains("applies"), "{dry}");
    }
}
