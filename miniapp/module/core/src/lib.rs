//! The Vest Basecamp module, as plain Rust: every call takes and returns JSON text.
//!
//! `../rust-lib` is the Logos module itself (the `VestingModule` trait the builder turns into
//! a Basecamp plugin); each of its methods is one call of [`Module`] here, so everything the
//! mini-app does is tested in this crate without Basecamp.
//!
//! Each schedule call is one `vesting_sdk::Client` call. The acting account is never taken from
//! the view: it is the schedule's own beneficiary (claim, transfer), cancel authority (cancel,
//! make irrevocable) or milestone authority (signal), and the LEZ wallet must hold its key.
//! Accounts may be typed as hex, base58 or an LNS name; names are resolved through the LNS
//! registry of the network (as the CLI does) and the answer says what each name resolved to.
//!
//! Answers are `{"ok":true,...}` or `{"ok":false,"error":"...","code":<n>?}` with the SDK's own
//! message and code. Amounts are decimal strings with a ready `*_display` string next to them.
//!
//! Two deployments: new schedules go to the network's Vest program (`programs.vesting`); an
//! earlier deployment (`programs.vesting_legacy`) keeps its schedules, which are listed, found,
//! claimed and cancelled with that program and its own token program. Its schedules have ids
//! from [`EARLIER_ID_BASE`] up (see there), so every call that takes an id reaches the right one.

mod backend;
pub mod discover;
pub mod display;
mod names_backend;
pub mod network;
pub mod pending_send;
mod wire;

pub use backend::{ModuleBackend, WalletAccount};

use network::Network;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use vesting_core::{AccountId, Schedule};
use vesting_sdk::names::{self, NameBook, RpcClient};
use vesting_sdk::{AccountKind, AccountRef, Client, FeePayer, PreClaimSummary, SdkError};

pub use names_backend::NOT_YET as NAMES_NOT_YET;

/// Who signs: the person's Names Wallet (the default in the app), or a wallet folder this module
/// opens itself (Settings, Advanced; the JSON test ledger in builds without `lez`).
pub enum AppBackend {
    #[cfg(feature = "lez")]
    Wallet(vesting_sdk::LezBackend),
    #[cfg(not(feature = "lez"))]
    Wallet(backend::JsonFileBackend),
    Names(names_backend::NamesBackend),
}

macro_rules! each {
    ($self:expr, $b:ident => $e:expr) => {
        match $self {
            AppBackend::Wallet($b) => $e,
            AppBackend::Names($b) => $e,
        }
    };
}

impl vesting_sdk::Backend for AppBackend {
    fn now(&self) -> vesting_core::Timestamp {
        each!(self, b => b.now())
    }
    fn try_now(&self) -> Result<vesting_core::Timestamp, vesting_sdk::BackendError> {
        each!(self, b => b.try_now())
    }
    fn load(&self, id: u64) -> Result<Schedule, vesting_sdk::BackendError> {
        each!(self, b => b.load(id))
    }
    fn store(&mut self, id: u64, s: &Schedule) -> Result<(), vesting_sdk::BackendError> {
        each!(self, b => b.store(id, s))
    }
    fn next_id(&mut self) -> u64 {
        each!(self, b => b.next_id())
    }
    fn list(&self) -> Vec<(u64, Schedule)> {
        each!(self, b => b.list())
    }
    fn submit(&mut self, e: &vesting_core::Event) -> Result<(), vesting_sdk::BackendError> {
        each!(self, b => b.submit(e))
    }
    fn set_claim_target(&mut self, t: [u8; 32]) {
        each!(self, b => b.set_claim_target(t))
    }
    fn set_public_claim_target(&mut self, t: [u8; 32]) {
        each!(self, b => b.set_public_claim_target(t))
    }
    fn clear_public_claim_target(&mut self) {
        each!(self, b => b.clear_public_claim_target())
    }
    fn set_claim_as_of(&mut self, as_of: vesting_core::Timestamp) {
        each!(self, b => b.set_claim_as_of(as_of))
    }
    fn set_caller(&mut self, c: [u8; 32]) {
        each!(self, b => b.set_caller(c))
    }
    fn estimate_fee(
        &mut self,
        id: u64,
        s: &Schedule,
        e: &vesting_core::Event,
    ) -> Result<Option<vesting_sdk::FeeEstimate>, vesting_sdk::BackendError> {
        each!(self, b => b.estimate_fee(id, s, e))
    }
    fn submit_batch(
        &mut self,
        items: &[(u64, Schedule, vesting_core::Event)],
    ) -> Result<(), vesting_sdk::BackendError> {
        each!(self, b => b.submit_batch(items))
    }
    fn token_account_for(
        &self,
        owner: AccountId,
        definition: AccountId,
    ) -> Result<Option<vesting_sdk::TokenAccount>, vesting_sdk::BackendError> {
        each!(self, b => vesting_sdk::Backend::token_account_for(b, owner, definition))
    }
    fn estimate_create_token_account_fee(
        &mut self,
        owner: AccountId,
        definition: AccountId,
        fee_payer: AccountId,
    ) -> Result<Option<vesting_sdk::FeeEstimate>, vesting_sdk::BackendError> {
        each!(self, b => vesting_sdk::Backend::estimate_create_token_account_fee(b, owner, definition, fee_payer))
    }
    fn create_token_account(
        &mut self,
        owner: AccountId,
        definition: AccountId,
        fee_payer: AccountId,
    ) -> Result<AccountId, vesting_sdk::BackendError> {
        each!(self, b => vesting_sdk::Backend::create_token_account(b, owner, definition, fee_payer))
    }
}

impl ModuleBackend for AppBackend {
    fn accounts(&self) -> Result<Vec<WalletAccount>, String> {
        each!(self, b => b.accounts())
    }
    fn import_account(&mut self, a: AccountId) -> Result<u64, String> {
        each!(self, b => b.import_account(a))
    }
    fn import_account_with_state(
        &mut self,
        a: AccountId,
    ) -> Result<(u64, Option<Schedule>), String> {
        each!(self, b => b.import_account_with_state(a))
    }
    fn register_known_accounts(&mut self, accounts: &[AccountId]) -> Result<usize, String> {
        each!(self, b => b.register_known_accounts(accounts))
    }
    fn id_map_entries(&self) -> Vec<(u64, AccountId)> {
        each!(self, b => b.id_map_entries())
    }
    fn schedule_address(&self, id: u64) -> Option<AccountId> {
        each!(self, b => b.schedule_address(id))
    }
    fn schedule_chain_id(&self, id: u64) -> Option<u64> {
        each!(self, b => b.schedule_chain_id(id))
    }
    fn schedule_id(&self, a: &AccountId) -> Option<u64> {
        each!(self, b => b.schedule_id(a))
    }
    fn knows(&self, a: &AccountId) -> bool {
        each!(self, b => b.knows(a))
    }
}

/// Ids of an earlier deployment's schedules: `EARLIER_ID_BASE * n + local`, where `n` (1, 2, …)
/// is the deployment's place in `programs.vesting_legacy` and `local` its own id map's id. Below
/// 2^53 (a JSON number QML keeps exact), and far above any id a deployment's own map reaches.
pub const EARLIER_ID_BASE: u64 = 1_000_000_000;

/// The id the interface gives schedule `local` of the earlier deployment at `slot` (0-based).
pub fn earlier_id(slot: usize, local: u64) -> u64 {
    EARLIER_ID_BASE * (slot as u64 + 1) + local
}

/// Why a private account can't be a beneficiary or an authority.
const PRIVATE_ROLE: &str = "a private account can't receive or manage a schedule (it could never sign the claim or the change); use a public address";

/// Plain refusal when a signer/folder/network change is requested while a private claim proves.
const PROVING_IN_PROGRESS: &str =
    "A private claim is still proving. Wait for it to finish, then try again.";

/// Plain refusal when a signer/folder/network change is requested while a wallet-folder send runs.
const SEND_IN_PROGRESS: &str =
    "A transaction is still being sent. Wait for it to finish, then try again.";

/// Plain refusal when a second wallet-folder send or private claim is started while a send runs.
const SEND_ALREADY_RUNNING: &str =
    "Vest is still sending the last transaction. Wait for it to finish.";

/// The signer when the settings name none: Names Wallet in the app; the JSON ledger in tests.
#[cfg(feature = "lez")]
const DEFAULT_SIGNER: &str = "names";
#[cfg(not(feature = "lez"))]
const DEFAULT_SIGNER: &str = "wallet";

/// Settings, saved as `settings.json` in the module's data folder. Empty strings mean "use
/// the network's value" (or "none"). The wallet password is never saved.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    /// Who signs: "names" (Names Wallet) or "wallet" (the wallet folder below). Empty: the default.
    pub signer: String,
    /// A LEZ v0.4.1 wallet folder (`wallet_config.json` + `storage.json`), for signer "wallet".
    pub wallet_dir: String,
    /// A network profile JSON file; empty: the built-in profile (official LEZ v0.4.1 testnet).
    pub network_file: String,
    /// Overrides of single network fields.
    pub rpc: String,
    pub chain_id: String,
    pub zone_id: String,
    pub program: String,
    pub token_program: String,
    pub lns_registry: String,
    /// The clock program's ELF, if the chain doesn't serve it (private claims need it).
    pub clock_elf: String,
    pub decimals: Option<u8>,
    /// Token schedules: the creator's fee float for private claims (decimal strings).
    pub sponsor_deposit: String,
    pub sponsor_per_claim: String,
    /// The accounts (Names Wallet's `Public/<id>`) whose person has finished the first-run
    /// guide: the app folds its guides away for them.
    pub guide_done: Vec<String>,
    /// An open private-claim request kept across a reopen (JSON string, empty when none).
    pub pending_private_claim: String,
    /// An open Names Wallet request kept across a restart (JSON string, empty when none).
    pub pending_names_request: String,
    /// Tokens remembered by "Add token" (persisted across restarts so they show in Paying out and
    /// Receiving even at zero balance, and in wallet-folder mode keep the token's dedicated
    /// account so setup is resumable and never makes a second account).
    pub added_tokens: Vec<AddedToken>,
    /// Tests only (the JSON backend): ledger file, fixed clock and the "wallet" accounts.
    pub state_path: String,
    pub now: Option<u64>,
    pub accounts: Vec<TestAccount>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// One token remembered by "Add token" in `settings.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AddedToken {
    /// Base58 token definition address (32 bytes).
    pub definition: String,
    /// Cleaned on-chain token name (or empty).
    pub name: String,
    /// Profile symbol (when listed) or empty.
    pub symbol: String,
    /// Decimals (from profile when known, else `None` -> unknown / base units).
    #[serde(default)]
    pub decimals: Option<u8>,
    /// Total supply in base units as decimal text (when read from chain).
    pub total_supply: String,
    /// Token program base58 this token belongs to.
    pub token_program: String,
    /// Wallet-folder mode: the dedicated public account (base58) created for this token, saved
    /// before Step 1 / Step 2 so setup resumes without creating a second account.
    pub account: String,
    /// True when the user removed the token from the UI list while it still has a saved
    /// pending/dedicated account; hidden from lists but preserved so re-adding reuses `account`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TestAccount {
    pub id: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub balance: String,
}

enum PrivateClaimState {
    Running {
        tx_hash: Option<String>,
        signer: Option<String>,
        nonce: Option<u64>,
        submitted_at: Option<u64>,
        included_block: Option<u64>,
        confirmations: Option<u64>,
        reorged_from: Option<u64>,
        needs_chain_refresh: bool,
    },
    Done(Value),
    Failed {
        error: String,
        code: Option<u32>,
        detail: Option<String>,
    },
}

struct PrivateClaimJob {
    schedule_id: u64,
    started_ms: u64,
    state: std::sync::Arc<std::sync::Mutex<PrivateClaimState>>,
    refreshed_parent: bool,
    detached: bool,
    detached_delivered: bool,
}

enum WalletSendState {
    Running {
        step: Option<u32>,
        steps: Option<u32>,
        step_label: Option<String>,
        tx_hash: Option<String>,
        signer: Option<String>,
        nonce: Option<u64>,
        submitted_at: Option<u64>,
        included_block: Option<u64>,
        confirmations: Option<u64>,
        reorged_from: Option<u64>,
        needs_chain_refresh: bool,
    },
    Done(Value),
    Failed(Value),
}

struct WalletSendJob {
    kind: String,
    schedule_id: Option<u64>,
    action_key: String,
    signer: Option<String>,
    definition: Option<String>,
    owner: Option<String>,
    account: Option<String>,
    token_label: Option<String>,
    started_ms: u64,
    state: std::sync::Arc<std::sync::Mutex<WalletSendState>>,
    refreshed_parent: bool,
    detached: bool,
    detached_delivered: bool,
}

enum WalletSendPlan {
    Create {
        payload: String,
    },
    Claim {
        id: u64,
        to: Option<String>,
    },
    Cancel {
        id: u64,
    },
    MakeIrrevocable {
        id: u64,
    },
    SignalMilestone {
        id: u64,
        index: u64,
    },
    Transfer {
        id: u64,
        new_beneficiary: String,
    },
    AddToken {
        definition: String,
        owner: Option<String>,
    },
}

enum OpenError {
    /// Network, RPC, chain/zone, or Names backend error (never rewritten as a wallet error).
    Network(String),
    /// Wallet-folder open/decrypt error (plain English; triggers read-only fallback in `configure`).
    Wallet { message: String, locked: bool },
}

impl OpenError {
    fn into_message(self) -> String {
        match self {
            OpenError::Network(message) | OpenError::Wallet { message, .. } => message,
        }
    }
}

pub struct Module {
    dir: PathBuf,
    settings: Settings,
    password: Option<String>,
    network: Option<Network>,
    client: Option<Client<AppBackend>>,
    /// Why the backend is not open, when it isn't.
    status: String,
    /// True when `signer == "wallet"` and the wallet backend is unlocked and open.
    wallet_open: bool,
    /// True when `signer == "wallet"` has a saved encrypted folder waiting for its password.
    wallet_locked: bool,
    /// Tests (`#[cfg(not(feature = "lez"))]`): simulate an encrypted wallet folder requiring this password.
    #[cfg(not(feature = "lez"))]
    expected_wallet_password: Option<String>,
    /// Tests: RPC client for wallet-folder token reads (`check_token`, `token_holdings`).
    wallet_rpc: Option<std::sync::Arc<RpcClient>>,
    /// Running or finished background private-claim jobs (`claim_private_start` / `_status`).
    private_claim_seq: u64,
    private_claim_jobs: std::collections::BTreeMap<String, PrivateClaimJob>,
    /// Running or finished background wallet-folder send jobs (`wallet_send_start` / `_status`).
    wallet_send_seq: u64,
    wallet_send_jobs: std::collections::BTreeMap<String, WalletSendJob>,
    /// True inside a background worker thread so opening its backend never spawns recursive
    /// resume pollers.
    is_worker: bool,
    /// Last known wallet accounts (used to answer reads without opening the wallet during a job).
    last_accounts: Vec<WalletAccount>,
    /// Last chain clock timestamp read (used to render immediate rows without an extra clock RPC).
    last_chain_now: Option<u64>,
    book: NameBook,
    /// LNS lookups; tests put a mock here.
    lns_client: Option<RpcClient>,
    /// The local relay in front of a public RPC: pacing, retries, plain errors.
    guard: Option<vesting_sdk::rpc_guard::RpcGuard>,
    /// The wallet's accounts as last read, kept a few seconds so one refresh reads them once.
    accounts_cache: Option<(std::time::Instant, Vec<WalletAccount>)>,
    /// Tests: put the relay in front of a local RPC too, with this policy.
    guard_local: Option<vesting_sdk::rpc_guard::Policy>,
    caching: bool,
    /// The accounts Names Wallet gave this app (`granted_accounts` + `account_balances`).
    names_accounts: Vec<WalletAccount>,
    /// Tests: the chain reads of the Names signer go here instead of the network.
    chain_client: Option<RpcClient>,
    /// Tests: `discover` reads the chain through this client instead of the network.
    scan_client: Option<std::sync::Arc<RpcClient>>,
    /// `discover`'s pacing between RPC calls and its wall-time budget per call.
    scan_gap: std::time::Duration,
    scan_budget: std::time::Duration,
    /// Cached `(rpc_url, checked_at, served_chain_id, served_zone_id)` for live scans so
    /// immutable chain/zone checks do not burn 2 RPCs on every 4 s chunk.
    scan_chain_cache: Option<(String, std::time::Instant, String, String)>,
    /// Whether the scan RPC endpoint supports JSON-RPC batching (`None` = not probed yet).
    scan_batch_supported: Option<bool>,
    /// Cached on-chain token definition names (`definition` -> cleaned name), learned from
    /// `token_holdings`, `create_call`, and on-demand definition reads so `list()` and summaries
    /// label token schedules with their name.
    token_names: std::collections::BTreeMap<AccountId, String>,
    /// Schedule accounts modified by a local write since the last live read, so `list()` refreshes
    /// them directly from the chain even when serving a large wallet from `ScanState`.
    dirty_schedules: std::collections::BTreeSet<AccountId>,
    /// Schedule addresses (base58) newly decoded from the chain (or newly transferred to the open
    /// signer) during this session. Only these may populate `discover`'s `"new"` banner list —
    /// schedules already on disk when a signer opens or restarts are imported silently without
    /// flashing a `"New:"` banner.
    session_discovered: std::collections::BTreeSet<String>,
    /// Open clients of the earlier deployments (`programs.vesting_legacy`), by Vest program.
    earlier: std::collections::BTreeMap<AccountId, Client<AppBackend>>,
    /// Tests: the Names signer of an earlier deployment reads the chain through this client.
    earlier_chain_client: Option<RpcClient>,
    /// Tests: fail the next simulated `wallet_token_init` (Step 2) once to test retry resume.
    #[cfg(test)]
    test_fail_next_token_init: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Tests: count simulated Step 1 transfers across parent and worker threads.
    #[cfg(test)]
    test_setup_transfers: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Tests: override finality polling delay (milliseconds) so reorg tests run quickly.
    #[cfg(test)]
    finality_poll_ms: Option<u64>,
    /// Tests: removes `self.dir` when the owning `Module` drops (even on panic).
    #[cfg(test)]
    temp_dir_guard: Option<std::sync::Arc<TempDirGuard>>,
}

#[cfg(test)]
pub(crate) struct TempDirGuard(pub(crate) PathBuf);

#[cfg(test)]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
pub(crate) fn make_temp_dir(prefix: &str) -> (PathBuf, TempDirGuard) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}-{seq}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let guard = TempDirGuard(dir.clone());
    (dir, guard)
}

fn ok(mut value: Value) -> String {
    value["ok"] = json!(true);
    value.to_string()
}

/// A failure answer in plain words: the RPC relay's words when a network problem is behind it
/// (busy, unreachable), never a response body; raw `"nonce … already pending"` mempool refusals
/// are mapped cleanly to the plain waiting notice; the raw detail (status and at most 200
/// characters, tags removed) goes in `detail`, for Technical details.
fn fail(message: impl Into<String>) -> String {
    let raw = message.into();
    if let Some(info) = pending_send::parse_already_pending(&raw, None) {
        let mut answer = json!({
            "ok": false,
            "already_pending": true,
            "error": info.message,
        });
        if let Some(acct) = info.account {
            answer["pending_account"] = json!(acct);
        }
        if let Some(nonce) = info.nonce {
            answer["pending_nonce"] = json!(nonce);
        }
        return answer.to_string();
    }
    let (words, detail) = vesting_sdk::rpc_guard::plain_error(&raw);
    let mut answer = json!({ "ok": false, "error": words });
    if let Some(detail) = detail {
        answer["detail"] = json!(detail);
    }
    answer.to_string()
}

fn sdk_fail(error: SdkError) -> String {
    let mut answer: Value = serde_json::from_str(&fail(error.message())).unwrap_or_default();
    answer["code"] = json!(error.code());
    answer.to_string()
}

fn b58(account: &AccountId) -> String {
    names::base58(account)
}

/// Attach 6-block claim-finality fallback fields to a schedule row from the block at which the
/// module first saw the current `claimed` amount and the latest known chain tip.
fn attach_claim_finality_fallback(
    row: &mut Value,
    schedule: &Schedule,
    claimed_block: Option<u64>,
    tip: u64,
) {
    let depth = vesting_sdk::lez::TX_FINALITY_DEPTH;
    if let Some(seen) = claimed_block.filter(|&b| b > 0) {
        row["claimed_block"] = json!(seen);
        if tip > 0 {
            row["chain_tip"] = json!(tip);
            let conf = tip.saturating_sub(seen);
            let not_final = schedule.claimed > 0 && (tip < seen || conf < depth);
            row["claim_confirmations"] = json!(conf);
            row["claim_finality_depth"] = json!(depth);
            row["claim_not_final"] = json!(not_final);
        }
    }
}

/// `abcdef…wxyz` for a schedule code or base58 address, matching `logic.mjs` `short()`.
fn short_code(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 14 {
        text.to_string()
    } else {
        let head: String = chars[..6].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}…{tail}")
    }
}

/// A schedule id or tranche index as the module's interface takes it: decimal text (Basecamp's
/// call checker refuses a QML number for an integer parameter, so every id travels as a string).
pub fn parse_index(field: &str, text: &str) -> Result<u64, String> {
    text.trim()
        .parse::<u64>()
        .map_err(|_| format!("{field} must be a whole number, got '{text}'"))
}

fn parse_json_index(obj: &Value, field: &str) -> Result<u64, String> {
    match obj.get(field) {
        Some(Value::String(s)) => parse_index(field, s),
        Some(Value::Number(n)) => n
            .as_u64()
            .ok_or_else(|| format!("{field} must be a whole number, got '{n}'")),
        Some(other) => Err(format!("{field} must be a whole number, got '{other}'")),
        None => Err(format!("missing {field}")),
    }
}

/// The failure answer for input the module refused before any call.
pub fn bad_input(message: impl Into<String>) -> String {
    fail(message)
}

/// Run `body`, turning an `Err(text)` into a failure answer.
fn answer(body: impl FnOnce() -> Result<String, String>) -> String {
    body().unwrap_or_else(fail)
}

/// Expand a leading `~` or `~/` using `HOME` (for wallet folder paths like `~/.lee/wallet`).
#[allow(dead_code)]
pub(crate) fn expand_home(path: &str) -> PathBuf {
    let trimmed = path.trim();
    if trimmed == "~" {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// Remove `password` from any error text before it leaves the module.
#[allow(dead_code)]
pub(crate) fn scrub_password(raw: &str, password: Option<&str>) -> String {
    match password {
        Some(pw) if !pw.is_empty() => raw.replace(pw, "[redacted]"),
        _ => raw.to_string(),
    }
}

/// Whether `raw` says the wallet folder is encrypted and needs a password.
#[allow(dead_code)]
pub(crate) fn is_encrypted_wallet_error(raw: &str) -> bool {
    let lower = raw.to_lowercase();
    lower.contains("the wallet is encrypted") || lower.contains("give its password")
}

/// Turn a wallet-folder open/decrypt error into one plain sentence, never echoing `password`.
/// Called only for wallet-folder open failures (never for network/RPC/zone checks or Names mode).
#[allow(dead_code)]
pub(crate) fn classify_wallet_error(raw: &str, password: Option<&str>) -> String {
    let scrubbed = scrub_password(raw, password);
    let lower = scrubbed.to_lowercase();
    if is_encrypted_wallet_error(&scrubbed) {
        return "This wallet folder is locked. Enter its password to open it.".into();
    }
    if lower.contains("decrypt")
        || lower.contains("aead")
        || lower.contains("cipher")
        || lower.contains("invalid tag")
        || lower.contains("wrong key")
        || lower.contains("wrong password")
        || lower.contains("incorrect password")
        || lower.contains("invalid password")
        || lower.contains("bad password")
        || lower.contains("failed to load storage")
    {
        return "Wrong password for this wallet folder.".into();
    }
    scrubbed
}

/// Classify a failure from the wallet decryption step (`ModuleBackend::accounts`).
#[allow(dead_code)]
pub(crate) fn classify_wallet_decrypt_error(
    raw: &str,
    password: Option<&str>,
    encrypted: bool,
) -> String {
    let scrubbed = scrub_password(raw, password);
    let classified = classify_wallet_error(raw, password);
    if classified != scrubbed {
        return classified;
    }
    if encrypted {
        let lower = scrubbed.to_lowercase();
        if !lower.contains("wallet_config")
            && !lower.contains("http://")
            && !lower.contains("https://")
        {
            return "Wrong password for this wallet folder.".into();
        }
    }
    scrubbed
}

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl Module {
    /// A module keeping its settings, id map and name book in `dir` (Basecamp's persistence
    /// folder for this module). Nothing is opened until the first call that needs the chain.
    pub fn new(dir: &Path) -> Self {
        let settings = std::fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let book = NameBook::open(&dir.join("vesting-names.json")).unwrap_or_default();
        Self {
            dir: dir.to_path_buf(),
            settings,
            password: None,
            network: None,
            client: None,
            status: "not opened yet".into(),
            wallet_open: false,
            wallet_locked: false,
            #[cfg(not(feature = "lez"))]
            expected_wallet_password: None,
            wallet_rpc: None,
            private_claim_seq: 0,
            private_claim_jobs: std::collections::BTreeMap::new(),
            wallet_send_seq: 0,
            wallet_send_jobs: std::collections::BTreeMap::new(),
            is_worker: false,
            last_accounts: Vec::new(),
            last_chain_now: None,
            book,
            lns_client: None,
            guard: None,
            accounts_cache: None,
            guard_local: None,
            caching: true,
            names_accounts: Vec::new(),
            chain_client: None,
            scan_client: None,
            scan_gap: discover::GAP,
            scan_budget: discover::BUDGET,
            scan_chain_cache: None,
            scan_batch_supported: None,
            token_names: std::collections::BTreeMap::new(),
            dirty_schedules: std::collections::BTreeSet::new(),
            session_discovered: std::collections::BTreeSet::new(),
            earlier: std::collections::BTreeMap::new(),
            earlier_chain_client: None,
            #[cfg(test)]
            test_fail_next_token_init: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
                false,
            )),
            #[cfg(test)]
            test_setup_transfers: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            #[cfg(test)]
            finality_poll_ms: None,
            #[cfg(test)]
            temp_dir_guard: None,
        }
    }

    /// Tests: override the finality polling sleep interval in milliseconds.
    #[cfg(test)]
    pub fn set_finality_poll_ms(&mut self, ms: u64) {
        self.finality_poll_ms = Some(ms);
    }

    /// Tests: RPC client for wallet-folder token reads (`check_token`, `token_holdings`).
    pub fn set_wallet_rpc(&mut self, client: RpcClient) {
        self.wallet_rpc = Some(std::sync::Arc::new(client));
    }

    /// Tests: require this password to open the JSON test backend in wallet-folder mode.
    #[cfg(not(feature = "lez"))]
    pub fn set_expected_wallet_password(&mut self, password: Option<&str>) {
        self.expected_wallet_password = password.map(str::to_string);
    }

    /// Tests: `discover` reads the chain through this client.
    pub fn set_scan_client(&mut self, client: RpcClient) {
        self.scan_client = Some(std::sync::Arc::new(client));
    }

    /// Tests and measurements: `discover`'s gap between RPC calls and its time budget per call.
    pub fn set_scan_pacing(&mut self, gap: std::time::Duration, budget: std::time::Duration) {
        self.scan_gap = gap;
        self.scan_budget = budget;
    }

    /// Measurements: turn the module's and the backend's read caches off (`false`) or on.
    #[doc(hidden)]
    pub fn set_caching(&mut self, on: bool) {
        self.caching = on;
        self.accounts_cache = None;
        #[cfg(feature = "lez")]
        if let Some(AppBackend::Wallet(backend)) = self.client.as_mut().map(|c| c.backend_mut()) {
            backend.set_caching(on);
        }
    }

    /// Measurements: what the relay sent, per method, and how many were refused.
    #[doc(hidden)]
    pub fn network_requests(&self) -> Option<(std::collections::BTreeMap<String, u64>, u64)> {
        self.guard.as_ref().map(|g| g.stats())
    }

    /// Tests: the Names signer reads the chain through this client (used at the next open).
    pub fn set_chain_client(&mut self, client: RpcClient) {
        self.chain_client = Some(client);
    }

    /// Tests: the Names signer of the next earlier deployment opened reads through this client.
    pub fn set_earlier_chain_client(&mut self, client: RpcClient) {
        self.earlier_chain_client = Some(client);
    }

    /// Tests: route even a local RPC through the relay, with `policy`.
    pub fn guard_local_rpc(&mut self, policy: vesting_sdk::rpc_guard::Policy) {
        self.guard_local = Some(policy);
    }

    /// Tests: answer LNS lookups from this client instead of the network's RPC.
    pub fn set_lns_client(&mut self, client: RpcClient) {
        self.lns_client = Some(client);
    }

    fn effective_network(&self) -> Result<Network, String> {
        let s = &self.settings;
        let mut net = if s.network_file.trim().is_empty() {
            network::built_in()
        } else {
            let path = s.network_file.trim();
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            network::parse(&text, path)?
        };
        let id = |text: &str, field: &str| -> Result<Option<AccountId>, String> {
            if text.trim().is_empty() {
                return Ok(None);
            }
            names::parse_address(text)
                .map(Some)
                .ok_or_else(|| format!("{field}: '{text}' is not a 32-byte account"))
        };
        if !s.rpc.trim().is_empty() {
            let new_rpc = s.rpc.trim().to_string();
            let same_rpc = new_rpc
                .trim_end_matches('/')
                .eq_ignore_ascii_case(net.rpc.trim().trim_end_matches('/'));
            net.rpc = new_rpc;
            if !same_rpc {
                // Another RPC is another chain unless a chain id / zone id says otherwise.
                net.chain_id = String::new();
                net.zone_id = String::new();
                // ... and the file's first Vest block is not known for it, nor its earlier
                // deployments.
                net.vesting_floor = None;
                net.legacy = Vec::new();
                net.tokens = Vec::new();
                if network::is_official_testnet(&net.rpc) {
                    let official = network::built_in();
                    net.token_program = official.token_program;
                    net.token_program_pinned = official.token_program.is_some();
                    net.legacy = official.legacy;
                    net.tokens = official.tokens;
                } else {
                    net.token_program_pinned = false;
                }
            }
        }
        if network::is_official_testnet(&net.rpc) && net.token_program.is_some() {
            net.token_program_pinned = true;
        }
        if !s.chain_id.trim().is_empty() {
            net.chain_id = s
                .chain_id
                .trim()
                .trim_start_matches("0x")
                .trim_start_matches("0X")
                .to_lowercase();
        }
        if !s.zone_id.trim().is_empty() {
            net.zone_id = s
                .zone_id
                .trim()
                .trim_start_matches("0x")
                .trim_start_matches("0X")
                .to_lowercase();
        }
        if let Some(program) = id(&s.program, "program")? {
            if let Some(earlier) = net.earlier(&program) {
                // An earlier deployment chosen in Settings: its token program and first block,
                // and no new schedule there (create names the network's own program).
                net = earlier;
            } else if net.program != Some(program) {
                net.vesting_floor = None;
                // Another program than the file's: its earlier deployments are the file's
                // program's, not this one's.
                net.legacy = Vec::new();
            }
            net.program = Some(program);
        }
        if let Some(program) = id(&s.token_program, "token_program")? {
            if net.token_program_pinned {
                if net.token_program != Some(program) {
                    return Err(format!(
                        "{} (cannot override token_program on a pinned network; expected {})",
                        names_backend::NON_CANONICAL_TOKEN_MSG,
                        net.token_program.map(|p| b58(&p)).unwrap_or_default()
                    ));
                }
            } else {
                net.token_program = Some(program);
            }
        }
        if let Some(program) = id(&s.lns_registry, "lns_registry")? {
            net.lns_registry = Some(program);
        }
        Ok(net)
    }

    /// Where requests for `rpc` go: through the relay for a public RPC (started once per RPC),
    /// straight to a local one.
    fn rpc_url(&mut self, rpc: &str) -> Result<String, String> {
        if network::is_loopback(rpc) && self.guard_local.is_none() {
            return Ok(rpc.to_string());
        }
        if let Some(guard) = &self.guard {
            if guard.upstream() == rpc {
                return Ok(guard.url().to_string());
            }
        }
        #[cfg(feature = "lez")]
        let hook = Some(vesting_sdk::lez::tx_hash_hook());
        #[cfg(not(feature = "lez"))]
        let hook = None;
        let guard = vesting_sdk::rpc_guard::RpcGuard::start(
            rpc,
            self.guard_local.unwrap_or_default(),
            hook,
        )
        .map_err(|e| format!("could not start the network relay: {e}"))?;
        let url = guard.url().to_string();
        self.guard = Some(guard);
        Ok(url)
    }

    /// "names" or "wallet".
    pub fn signer(&self) -> &str {
        match self.settings.signer.trim() {
            "" => DEFAULT_SIGNER,
            other => other,
        }
    }

    fn names_mode(&self) -> bool {
        self.signer() == "names"
    }

    /// The chain check: the RPC must serve the network's chain and zone (a local RPC may go
    /// unchecked when neither id is pinned).
    fn check_chain(&mut self, net: &Network) -> Result<(), String> {
        if net.rpc.is_empty() {
            return Err("no RPC: set one, or a network file".into());
        }
        if net.chain_id.is_empty() && net.zone_id.is_empty() {
            if !network::is_loopback(&net.rpc) {
                return Err(format!(
                    "{} is not a local RPC: give its chain id or zone id (or a network file)",
                    net.rpc
                ));
            }
            return Ok(());
        }
        let via = self.rpc_url(&net.rpc)?;
        let client = names::http_client(&via);
        if !net.chain_id.is_empty() {
            let served = network::channel_id(&client)?;
            if served != net.chain_id {
                return Err(format!(
                    "{} serves chain {served}, not {}: check the RPC and the network",
                    net.rpc, net.chain_id
                ));
            }
        }
        if !net.zone_id.is_empty() {
            let served_zone = network::zone_id(&client)?;
            if served_zone != net.zone_id {
                return Err(format!(
                    "{} serves zone {served_zone}, not {}: check the RPC and the network",
                    net.rpc, net.zone_id
                ));
            }
        }
        Ok(())
    }

    /// Deterministic per-(zone_id, chain_id, program) path for a local schedule ID map, so
    /// switching networks or upgrading programs never leaks dead schedule IDs into `list()`.
    fn id_map_path(&self, kind: &str, net: &Network, program: &AccountId) -> PathBuf {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for part in [
            net.zone_id.as_bytes(),
            b"|",
            net.chain_id.as_bytes(),
            b"|",
            program.as_slice(),
        ] {
            for &byte in part {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        self.dir
            .join(format!("vesting-{kind}-ids-{hash:016x}.json"))
    }

    /// Open the backend from the settings (the chain check first).
    fn open(&mut self) -> Result<(), String> {
        self.open_inner(true).map_err(OpenError::into_message)
    }

    /// Open the backend. When `allow_locked_readonly` is true and a saved LEZ wallet folder is
    /// locked (no password in memory after a restart) or missing, fall back to a read-only
    /// chain client so schedules can still be read while the wallet stays locked.
    fn open_inner(&mut self, allow_locked_readonly: bool) -> Result<(), OpenError> {
        let net = self.effective_network().map_err(OpenError::Network)?;
        display::set_decimals(self.settings.decimals.unwrap_or(net.native_decimals));
        display::set_tokens(&net.tokens);
        if self.names_mode() || cfg!(feature = "lez") {
            self.check_chain(&net).map_err(OpenError::Network)?;
        }
        let client = self.open_client_inner(&net, false, allow_locked_readonly)?;
        self.network = Some(net);
        self.client = Some(client);
        if self.names_mode() || self.wallet_open {
            self.status = "ready".into();
        }
        if self.wallet_open && !self.is_worker {
            self.resume_persisted_pending_sends();
        }
        Ok(())
    }

    fn open_names_client(
        &mut self,
        net: &Network,
        earlier: bool,
        accounts: Vec<WalletAccount>,
    ) -> Result<Client<AppBackend>, String> {
        let program = net
            .program
            .ok_or("this network names no vesting program: set one in Settings")?;
        let hook = if earlier {
            self.earlier_chain_client.take()
        } else {
            self.chain_client.take()
        };
        let reads = match hook {
            Some(client) => client,
            None => names::http_client(&self.rpc_url(&net.rpc)?),
        };
        let map_path = self.id_map_path("names", net, &program);
        let mut backend = names_backend::NamesBackend::open(
            reads,
            program,
            net.token_program,
            &map_path,
            accounts,
        )
        .map_err(|e| e.to_string())?;
        backend.set_ata_program(net.ata_program);
        Ok(Client::new(AppBackend::Names(backend)))
    }

    /// A client of `net`'s Vest program (`earlier`: one of the network's earlier deployments,
    /// whose chain the network's own open already checked). Its id map is the program's own.
    fn open_client(&mut self, net: &Network, earlier: bool) -> Result<Client<AppBackend>, String> {
        self.open_client_inner(net, earlier, true)
            .map_err(OpenError::into_message)
    }

    fn open_client_inner(
        &mut self,
        net: &Network,
        earlier: bool,
        allow_locked_readonly: bool,
    ) -> Result<Client<AppBackend>, OpenError> {
        if self.names_mode() {
            if !earlier {
                self.wallet_open = false;
                self.wallet_locked = false;
            }
            let accounts = self.names_accounts.clone();
            return self
                .open_names_client(net, earlier, accounts)
                .map_err(OpenError::Network);
        }
        #[cfg(feature = "lez")]
        let client = {
            let wallet_dir = self.settings.wallet_dir.trim().to_string();
            if wallet_dir.is_empty() {
                if !earlier {
                    self.wallet_open = false;
                    self.wallet_locked = false;
                }
                if allow_locked_readonly {
                    if !earlier {
                        self.status = "no signer".into();
                    }
                    return self
                        .open_names_client(net, earlier, Vec::new())
                        .map_err(OpenError::Network);
                }
                return Err(OpenError::Wallet {
                    message: "Enter a LEZ wallet folder path (for example, ~/.lee/wallet).".into(),
                    locked: false,
                });
            }
            let wallet_path = expand_home(&wallet_dir);
            if !wallet_path.join("storage.json").exists() {
                if !earlier {
                    self.wallet_open = false;
                    self.wallet_locked = false;
                }
                if allow_locked_readonly {
                    if !earlier {
                        self.status = "wallet folder missing".into();
                    }
                    return self
                        .open_names_client(net, earlier, Vec::new())
                        .map_err(OpenError::Network);
                }
                return Err(OpenError::Wallet {
                    message: "No LEZ wallet folder found at that path.".into(),
                    locked: false,
                });
            }
            let program = net.program.ok_or_else(|| {
                OpenError::Network(
                    "this network names no vesting program: set one in Settings".into(),
                )
            })?;
            let clock_elf = Some(self.settings.clock_elf.trim())
                .filter(|p| !p.is_empty())
                .map(PathBuf::from);
            let via = self.rpc_url(&net.rpc).map_err(OpenError::Network)?;
            let map_path = self.id_map_path("lez", net, &program);
            // Check encryption before opening so the module never prompts on stdin (even from a TTY).
            let encrypted = match vesting_sdk::LezBackend::wallet_is_encrypted(&wallet_path) {
                Ok(v) => v,
                Err(error) => {
                    let msg = scrub_password(&error.to_string(), self.password.as_deref());
                    if !earlier {
                        self.wallet_open = false;
                        self.wallet_locked = false;
                        self.password = None;
                    }
                    return Err(OpenError::Wallet {
                        message: msg,
                        locked: false,
                    });
                }
            };
            if encrypted && self.password.is_none() {
                if !earlier {
                    self.wallet_open = false;
                    self.wallet_locked = true;
                }
                if allow_locked_readonly {
                    if !earlier {
                        self.status = "wallet locked".into();
                    }
                    return self
                        .open_names_client(net, earlier, Vec::new())
                        .map_err(OpenError::Network);
                }
                return Err(OpenError::Wallet {
                    message: "This wallet folder is locked. Enter its password to open it.".into(),
                    locked: true,
                });
            }
            let pw_for_open = Some(self.password.clone().unwrap_or_default());
            let mut backend = match vesting_sdk::LezBackend::open_with_password(
                &via,
                &wallet_path,
                program,
                clock_elf,
                &map_path,
                pw_for_open,
            ) {
                Ok(backend) => backend,
                Err(error) => {
                    let raw = error.to_string();
                    let msg = classify_wallet_error(&raw, self.password.as_deref());
                    if !earlier {
                        self.wallet_open = false;
                        self.wallet_locked = encrypted;
                        self.password = None;
                    }
                    return Err(OpenError::Wallet {
                        message: msg,
                        locked: encrypted,
                    });
                }
            };
            if !net.zone_id.is_empty() {
                let zone = vesting_sdk::network::parse_hex32(&net.zone_id, "zone_id")
                    .map_err(OpenError::Network)?;
                backend.set_zone_id(zone);
            }
            if let Some(token_program) = net.token_program {
                backend.set_token_program(token_program);
            }
            if let Some(ata_program) = net.ata_program {
                backend.set_ata_program(ata_program);
            }
            if !earlier {
                // Verify decryption immediately so a wrong password fails on Open, never later.
                match ModuleBackend::accounts(&backend) {
                    Ok(accts) => {
                        self.last_accounts = accts.clone();
                        if self.caching {
                            self.accounts_cache = Some((std::time::Instant::now(), accts));
                        }
                        self.wallet_open = true;
                        self.wallet_locked = false;
                    }
                    Err(error) => {
                        let msg = classify_wallet_decrypt_error(
                            &error,
                            self.password.as_deref(),
                            encrypted,
                        );
                        self.wallet_open = false;
                        self.wallet_locked = encrypted;
                        self.password = None;
                        return Err(OpenError::Wallet {
                            message: msg,
                            locked: encrypted,
                        });
                    }
                }
            }
            Client::new(AppBackend::Wallet(backend))
        };
        #[cfg(not(feature = "lez"))]
        let client = {
            // The JSON test ledger has one deployment only (see `earlier_networks`).
            if let Some(expected) = self.expected_wallet_password.clone() {
                match self.password.as_deref() {
                    None => {
                        if !earlier {
                            self.wallet_open = false;
                            self.wallet_locked = true;
                        }
                        if allow_locked_readonly {
                            if !earlier {
                                self.status = "wallet locked".into();
                            }
                            return self
                                .open_names_client(net, earlier, Vec::new())
                                .map_err(OpenError::Network);
                        }
                        return Err(OpenError::Wallet {
                            message: "This wallet folder is locked. Enter its password to open it."
                                .into(),
                            locked: true,
                        });
                    }
                    Some(given) if given != expected => {
                        if !earlier {
                            self.wallet_open = false;
                            self.wallet_locked = true;
                            self.password = None;
                        }
                        return Err(OpenError::Wallet {
                            message: "Wrong password for this wallet folder.".into(),
                            locked: true,
                        });
                    }
                    Some(_) => {}
                }
            }
            let path = if self.settings.state_path.trim().is_empty() {
                self.dir.join("vesting-state.json")
            } else {
                PathBuf::from(self.settings.state_path.trim())
            };
            let mut accounts = Vec::new();
            for account in &self.settings.accounts {
                accounts.push(WalletAccount {
                    id: names::parse_address(&account.id).ok_or_else(|| {
                        OpenError::Network(format!("accounts: '{}' is not an account", account.id))
                    })?,
                    private: account.private,
                    balance: account.balance.trim().parse::<u128>().ok(),
                });
            }
            if !earlier {
                self.last_accounts = accounts.clone();
                if self.caching {
                    self.accounts_cache = Some((std::time::Instant::now(), accounts.clone()));
                }
                self.wallet_open = true;
                self.wallet_locked = false;
            }
            Client::new(AppBackend::Wallet(
                backend::JsonFileBackend::open(&path, self.settings.now, accounts)
                    .map_err(|e| OpenError::Network(e.to_string()))?,
            ))
        };
        Ok(client)
    }

    fn default_sponsor(&self) -> Option<(u128, u128)> {
        let amount = |text: &str| text.trim().parse::<u128>().ok();
        match (
            amount(&self.settings.sponsor_deposit),
            amount(&self.settings.sponsor_per_claim),
        ) {
            (Some(deposit), Some(per_claim)) => Some((deposit, per_claim)),
            _ => None,
        }
    }

    fn set_wallet_sponsor(&mut self, sponsor: Option<(u128, u128)>) {
        if let Some(AppBackend::Wallet(backend)) = self.client.as_mut().map(|c| c.backend_mut()) {
            match sponsor {
                Some((deposit, per_claim)) => backend.set_sponsor(deposit, per_claim),
                None => backend.clear_sponsor(),
            }
        }
    }

    fn private_claim_running(&self) -> bool {
        self.private_claim_jobs.values().any(|job| {
            !job.detached
                && job
                    .state
                    .lock()
                    .map(|s| matches!(*s, PrivateClaimState::Running { .. }))
                    .unwrap_or(false)
        })
    }

    fn wallet_send_running(&self) -> bool {
        self.wallet_send_jobs.values().any(|job| {
            !job.detached
                && job
                    .state
                    .lock()
                    .map(|s| matches!(*s, WalletSendState::Running { .. }))
                    .unwrap_or(false)
        })
    }

    fn wallet_job_running(&self) -> bool {
        self.private_claim_running() || self.wallet_send_running()
    }

    fn fail_proving() -> String {
        json!({
            "ok": false,
            "proving": true,
            "error": PROVING_IN_PROGRESS,
        })
        .to_string()
    }

    fn fail_sending() -> String {
        json!({
            "ok": false,
            "sending": true,
            "error": SEND_IN_PROGRESS,
        })
        .to_string()
    }

    fn fail_wallet_busy(&self) -> String {
        let proving = self.private_claim_running();
        let sending = self.wallet_send_running();
        let error = if proving {
            PROVING_IN_PROGRESS
        } else {
            SEND_ALREADY_RUNNING
        };
        json!({
            "ok": false,
            "busy": true,
            "sending": sending,
            "proving": proving,
            "error": error,
        })
        .to_string()
    }

    fn save_settings(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .and_then(|_| {
                std::fs::write(
                    self.dir.join("settings.json"),
                    serde_json::to_vec_pretty(&self.settings).unwrap_or_default(),
                )
            })
            .map_err(|e| format!("could not save the settings: {e}"))
    }

    /// Reload `added_tokens` (and test-mode accounts) from `settings.json` on disk so the parent
    /// never overwrites or makes decisions on a stale copy after a worker updated it.
    fn reload_added_tokens_from_disk(&mut self) {
        if let Ok(bytes) = std::fs::read(self.dir.join("settings.json")) {
            if let Ok(saved) = serde_json::from_slice::<Settings>(&bytes) {
                #[allow(unused_mut)]
                let mut changed = saved.added_tokens != self.settings.added_tokens;
                self.settings.added_tokens = saved.added_tokens;
                #[cfg(not(feature = "lez"))]
                {
                    if !saved.accounts.is_empty() && saved.accounts != self.settings.accounts {
                        changed = true;
                        self.settings.accounts = saved.accounts;
                    }
                }
                if changed {
                    self.accounts_cache = None;
                    if let Some(AppBackend::Wallet(backend)) =
                        self.client.as_mut().map(|c| c.backend_mut())
                    {
                        backend.reload_after_external_write();
                        #[cfg(not(feature = "lez"))]
                        if !self.settings.accounts.is_empty() {
                            let parsed: Vec<WalletAccount> = self
                                .settings
                                .accounts
                                .iter()
                                .filter_map(|a| {
                                    Some(WalletAccount {
                                        id: names::parse_address(&a.id)?,
                                        private: a.private,
                                        balance: a.balance.parse::<u128>().ok(),
                                    })
                                })
                                .collect();
                            if !parsed.is_empty() {
                                backend.set_accounts(parsed);
                            }
                        }
                    }
                }
            }
        }
    }

    fn sync_after_worker(&mut self) {
        self.forget_reads();
        if let Ok(bytes) = std::fs::read(self.dir.join("settings.json")) {
            if let Ok(saved) = serde_json::from_slice::<Settings>(&bytes) {
                self.settings.added_tokens = saved.added_tokens;
                #[cfg(not(feature = "lez"))]
                {
                    if !saved.accounts.is_empty() {
                        self.settings.accounts = saved.accounts;
                    }
                }
            }
        }
        if let Ok(book) = NameBook::open(&self.dir.join("vesting-names.json")) {
            self.book = book;
        }
        if let Some(AppBackend::Wallet(backend)) = self.client.as_mut().map(|c| c.backend_mut()) {
            backend.reload_after_external_write();
            #[cfg(not(feature = "lez"))]
            if !self.settings.accounts.is_empty() {
                let parsed: Vec<WalletAccount> = self
                    .settings
                    .accounts
                    .iter()
                    .filter_map(|a| {
                        Some(WalletAccount {
                            id: names::parse_address(&a.id)?,
                            private: a.private,
                            balance: a.balance.parse::<u128>().ok(),
                        })
                    })
                    .collect();
                if !parsed.is_empty() {
                    backend.set_accounts(parsed);
                }
            }
        }
        for client in self.earlier.values_mut() {
            if let AppBackend::Wallet(backend) = client.backend_mut() {
                backend.reload_after_external_write();
            }
        }
    }

    fn load_schedule_for_send(&mut self, id: u64) -> Result<Schedule, String> {
        if id < EARLIER_ID_BASE {
            self.schedule(id)
        } else {
            let (net, local) = self.earlier_of(id)?;
            self.on_earlier(net, |m| m.schedule(local))?
        }
    }

    fn chain_now(&mut self) -> Result<u64, String> {
        let now = if cfg!(feature = "lez") && !self.names_mode() && self.wallet_job_running() {
            let net = match &self.network {
                Some(net) => net.clone(),
                None => self.effective_network()?,
            };
            if let Some(rpc) = self.rpc_for_net(&net)? {
                names_backend::clock_rpc(&rpc)?
            } else {
                self.client()?.try_now().map_err(|e| e.message())?
            }
        } else {
            self.client()?.try_now().map_err(|e| e.message())?
        };
        if now > 0 {
            self.last_chain_now = Some(now);
        }
        Ok(now)
    }

    fn require_wallet_open(&self) -> Result<(), String> {
        if self.names_mode() {
            return Err(NAMES_NOT_YET.into());
        }
        if self.wallet_locked {
            return Err("This wallet folder is locked. Enter its password to use it.".into());
        }
        if self.client.is_some() && !self.wallet_open {
            return Err("Open a LEZ wallet folder first.".into());
        }
        Ok(())
    }

    fn rpc_for_net(&mut self, net: &Network) -> Result<Option<std::sync::Arc<RpcClient>>, String> {
        if let Some(ref client) = self.wallet_rpc {
            return Ok(Some(client.clone()));
        }
        if cfg!(feature = "lez") {
            if net.rpc.trim().is_empty() {
                return Ok(None);
            }
            let via = self.rpc_url(&net.rpc)?;
            return Ok(Some(std::sync::Arc::new(names::http_client(&via))));
        }
        Ok(None)
    }

    /// The network's earlier deployments (`programs.vesting_legacy`), each as it sees the
    /// network ([`Network::earlier`]), in the file's order: their place is their id slot. None
    /// for the JSON test ledger, which has one deployment.
    fn earlier_networks(&self, net: &Network) -> Vec<Network> {
        if !(self.names_mode() || cfg!(feature = "lez")) || net.earlier_than.is_some() {
            return Vec::new();
        }
        net.legacy
            .iter()
            .filter_map(|l| net.earlier(&l.program))
            .collect()
    }

    /// The deployment and local id of interface id `id` (at or above [`EARLIER_ID_BASE`]).
    fn earlier_of(&self, id: u64) -> Result<(Network, u64), String> {
        let slot = id / EARLIER_ID_BASE;
        let net = match &self.network {
            Some(net) if net.earlier_than.is_none() => net.clone(),
            _ => self.effective_network()?,
        };
        let earlier = self.earlier_networks(&net);
        let found = (slot as usize)
            .checked_sub(1)
            .and_then(|index| earlier.into_iter().nth(index))
            .ok_or_else(|| {
                format!(
                    "schedule {id} belongs to an earlier Vest deployment this network doesn't list"
                )
            })?;
        Ok((found, id % EARLIER_ID_BASE))
    }

    /// Run `body` against the earlier deployment `net` (from [`Self::earlier_networks`]): its
    /// client and network stand in for the network's own while `body` runs, then the network's
    /// own come back. The network's own client is opened first (it checks the chain).
    fn on_earlier<T>(
        &mut self,
        net: Network,
        body: impl FnOnce(&mut Self) -> T,
    ) -> Result<T, String> {
        let program = net
            .program
            .ok_or("this earlier deployment names no vesting program")?;
        self.client()?;
        let client = match self.earlier.remove(&program) {
            Some(client) => client,
            None => self.open_client(&net, true)?,
        };
        let own_client = self.client.replace(client);
        let own_network = self.network.replace(net);
        let out = body(self);
        let used = std::mem::replace(&mut self.client, own_client);
        self.network = own_network;
        if let Some(used) = used {
            self.earlier.insert(program, used);
        }
        Ok(out)
    }

    /// New schedules go to the network's own Vest program only: refused when Settings point at
    /// an earlier deployment, in words that name the program to use.
    fn refuse_create_on_earlier(&self) -> Result<(), String> {
        let net = match &self.network {
            Some(net) => net.clone(),
            None => self.effective_network()?,
        };
        match (net.earlier_than, net.program) {
            (Some(current), Some(program)) => Err(format!(
                "{} is an earlier Vest deployment: its schedules can still be claimed and cancelled, but no new schedule is made there. Clear the program in Settings to create on Vest's current program, {}.",
                b58(&program),
                b58(&current)
            )),
            _ => Ok(()),
        }
    }

    /// Run `body` for schedule `id` in the deployment it lives in, with that deployment's own
    /// id: the network's own below [`EARLIER_ID_BASE`], else an earlier one.
    fn routed(&mut self, id: u64, body: impl FnOnce(&mut Self, u64) -> String) -> String {
        if id < EARLIER_ID_BASE {
            return body(self, id);
        }
        let (net, local) = match self.earlier_of(id) {
            Ok(found) => found,
            Err(error) => return fail(error),
        };
        self.on_earlier(net, |m| body(m, local))
            .unwrap_or_else(fail)
    }

    fn client(&mut self) -> Result<&mut Client<AppBackend>, String> {
        if self.client.is_none() {
            if let Err(error) = self.open() {
                self.status = error.clone();
                return Err(format!("Not connected: {error}"));
            }
        }
        Ok(self.client.as_mut().expect("opened"))
    }

    fn save_book(&self) {
        let _ = self.book.save(&self.dir.join("vesting-names.json"));
    }

    /// Whether `text` names a private account: written `Private/<id>`, or one Names Wallet gave
    /// Vest as private. (A schedule role must be public: a private account can't sign for it.)
    fn is_private_text(&self, text: &str) -> bool {
        if text.starts_with("Private/") {
            return true;
        }
        names::parse_address(text)
            .is_some_and(|id| self.names_accounts.iter().any(|a| a.private && a.id == id))
    }

    /// Resolve an account typed by a person: hex, base58 or an LNS name.
    fn resolve(&mut self, text: &str) -> Result<(AccountId, Option<String>), String> {
        if let Some(account) = names::parse_address(text) {
            return Ok((account, None));
        }
        let net = match &self.network {
            Some(net) => net.clone(),
            None => self.effective_network()?,
        };
        let via = if self.lns_client.is_none() {
            self.rpc_url(&net.rpc)?
        } else {
            String::new()
        };
        let built;
        let client: &RpcClient = match &self.lns_client {
            Some(client) => client,
            None => {
                built = names::http_client(&via);
                &built
            }
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let resolved = names::resolve(Some(client), net.lns_registry, &mut self.book, text, now)
            .map_err(|e| e.to_string())?;
        self.save_book();
        Ok(resolved)
    }

    /// Replace every account field of a create row by its address; returns what names resolved to.
    fn resolve_fields(&mut self, row: &mut Value, resolved: &mut Vec<Value>) -> Result<(), String> {
        for field in [
            "creator",
            "beneficiary",
            "token",
            "cancel_authority",
            "milestone_authority",
        ] {
            let Some(text) = row.get(field).and_then(Value::as_str).map(str::to_string) else {
                continue;
            };
            let text = text.trim();
            let account = if field == "token"
                && (text.is_empty() || text.eq_ignore_ascii_case("lez") || text == "native")
            {
                [0u8; 32]
            } else if text.is_empty() && field.ends_with("authority") {
                row[field] = Value::Null;
                continue;
            } else if field != "token" && self.is_private_text(text) {
                return Err(format!("{field}: {PRIVATE_ROLE}"));
            } else {
                let (account, name) = self.resolve(text).map_err(|e| format!("{field}: {e}"))?;
                if let Some(name) = name {
                    resolved.push(
                        json!({ "name": name, "account": hex::encode(account), "base58": b58(&account) }),
                    );
                }
                account
            };
            row[field] = json!(hex::encode(account));
        }
        Ok(())
    }

    fn wallet_accounts(&mut self) -> Result<Vec<WalletAccount>, String> {
        if let Some((at, accounts)) = &self.accounts_cache {
            if self.wallet_job_running() || at.elapsed() < std::time::Duration::from_secs(10) {
                return Ok(accounts.clone());
            }
        }
        if self.wallet_job_running() && !self.last_accounts.is_empty() {
            return Ok(self.last_accounts.clone());
        }
        let accounts = self.client()?.backend().accounts()?;
        self.last_accounts = accounts.clone();
        if self.caching {
            self.accounts_cache = Some((std::time::Instant::now(), accounts.clone()));
        }
        Ok(accounts)
    }

    /// Account IDs belonging to the active wallet without triggering a balance refresh when the
    /// account list is already known (e.g., during `discover`, which only needs IDs, not balances).
    fn wallet_account_ids(&mut self) -> Result<Vec<AccountId>, String> {
        if self.names_mode() {
            return Ok(self.wallet_accounts()?.into_iter().map(|a| a.id).collect());
        }
        if !self.last_accounts.is_empty() {
            return Ok(self.last_accounts.iter().map(|a| a.id).collect());
        }
        Ok(self.wallet_accounts()?.into_iter().map(|a| a.id).collect())
    }

    /// After a write: balances and roles may have changed.
    fn forget_reads(&mut self) {
        self.accounts_cache = None;
    }

    fn mark_schedule_dirty(&mut self, id: u64) {
        if id < EARLIER_ID_BASE {
            if let Some(addr) = self
                .client
                .as_ref()
                .and_then(|c| c.backend().schedule_address(id))
            {
                self.dirty_schedules.insert(addr);
            }
        } else if let Ok((net, local)) = self.earlier_of(id) {
            if let Some(program) = net.program {
                if let Some(addr) = self
                    .earlier
                    .get(&program)
                    .and_then(|c| c.backend().schedule_address(local))
                {
                    self.dirty_schedules.insert(addr);
                }
            }
        }
    }

    fn tx(&self) -> Value {
        #[cfg(feature = "lez")]
        if let Some(AppBackend::Wallet(backend)) = self.client.as_ref().map(|c| c.backend()) {
            if let Some(last) = backend.last_tx() {
                let mut obj = json!({ "hash": last.hash, "block": last.block });
                if let Some(fee) = last.fee_charged {
                    obj["fee_charged"] = json!(fee.to_string());
                    obj["fee_charged_display"] = json!(display::amount(fee));
                }
                return obj;
            }
        }
        Value::Null
    }

    fn schedule(&mut self, id: u64) -> Result<Schedule, String> {
        self.client()?.show(id).map_err(|e| e.message())
    }

    /// What to call a non-native token: the profile's symbol for a token it lists (no read),
    /// else its definition's on-chain name (`TokenState::Definition`), read once and cached.
    /// `None` for native LEZ or when the definition can't be read (falls back to "base units").
    fn token_name(
        &mut self,
        token: &AccountId,
        token_program: Option<AccountId>,
    ) -> Option<String> {
        if *token == [0u8; 32] {
            return None;
        }
        if let Some(listed) = display::listed(token) {
            return Some(listed.symbol);
        }
        if let Some(name) = self.token_names.get(token) {
            return Some(name.clone());
        }
        let program = token_program
            .or_else(|| self.network.as_ref().and_then(|n| n.token_program))
            .or_else(|| self.effective_network().ok().and_then(|n| n.token_program))?;
        let bytes =
            if let Some(AppBackend::Names(backend)) = self.client.as_ref().map(|c| c.backend()) {
                backend
                    .rpc()
                    .get_actor_state(&b58(token), &b58(&program))
                    .ok()?
            } else if cfg!(feature = "lez") {
                let rpc = match &self.network {
                    Some(net) => net.rpc.clone(),
                    None => self.effective_network().ok()?.rpc,
                };
                let via = self.rpc_url(&rpc).ok()?;
                names::http_client(&via)
                    .get_actor_state(&b58(token), &b58(&program))
                    .ok()?
            } else {
                return None;
            };
        let name = display::decode_token_name(&bytes)?;
        self.token_names.insert(*token, name.clone());
        Some(name)
    }

    // ── Calls ───────────────────────────────────────────────────────────────────────────

    /// The settings (password left out), the network in use and whether it is open.
    pub fn settings(&mut self) -> String {
        let network = self.effective_network();
        let net_tp = network.as_ref().ok().and_then(|n| n.token_program);
        let mut settings = serde_json::to_value(&self.settings).unwrap_or_default();
        if let Some(map) = settings.as_object_mut() {
            map.remove("accounts");
            map.insert("added_tokens".into(), json!(self.added_tokens_for(net_tp)));
        }
        let net = match network {
            Ok(net) => {
                // Earlier deployments: listed, claimed and cancelled; no new schedule there.
                let earlier: Vec<Value> = net
                    .legacy
                    .iter()
                    .map(|l| {
                        json!({
                            "program": b58(&l.program),
                            "token_program": l.token_program.map(|p| b58(&p)),
                            "floor_block": l.floor,
                        })
                    })
                    .collect();
                json!({
                    "name": net.name, "source": net.source, "lez_version": net.lez_version,
                    "native_decimals": net.native_decimals,
                    "rpc": net.rpc, "chain_id": net.chain_id, "zone_id": net.zone_id,
                    "program": net.program.map(|p| b58(&p)),
                    "token_program": net.token_program.map(|p| b58(&p)),
                    "ata_program": net.ata_program.map(|p| b58(&p)),
                    "token_program_pinned": net.token_program_pinned,
                    "lns_registry": net.lns_registry.map(|p| b58(&p)),
                    "earlier": earlier,
                    "earlier_than": net.earlier_than.map(|p| b58(&p)),
                })
            }
            Err(error) => json!({ "error": error }),
        };
        let wallet_accounts = if self.wallet_open && !self.last_accounts.is_empty() {
            Some(self.format_account_rows(&self.last_accounts))
        } else {
            None
        };
        let mut reply = json!({
            "settings": settings,
            "network": net,
            "connected": self.client.is_some(),
            "wallet_open": self.wallet_open,
            "wallet_locked": self.wallet_locked,
            "status": self.status,
            "has_password": self.password.is_some(),
            "signer": self.signer(),
            "chain": cfg!(feature = "lez"),
            "data_dir": self.dir.display().to_string(),
            "network_requests": self.guard.as_ref().map(|g| {
                let (sent, refused) = g.stats();
                json!({ "by_method": sent, "total": sent.values().sum::<u64>(), "refused": refused })
            }),
        });
        if let Some(rows) = wallet_accounts {
            reply["wallet_accounts"] = json!(rows);
        }
        ok(reply)
    }

    /// Change settings (a JSON object of `Settings` fields, plus `password`, kept in memory only),
    /// save them and reconnect. Answers as `settings`, with the connection's error if any.
    pub fn configure(&mut self, input: &str) -> String {
        let patch: Value = match serde_json::from_str(input) {
            Ok(value) => value,
            Err(e) => return fail(format!("invalid JSON: {e}")),
        };
        let blocks_while_proving = patch.get("signer").is_some()
            || patch.get("wallet_dir").is_some()
            || patch.get("password").is_some()
            || patch.get("network_file").is_some()
            || patch.get("rpc").is_some()
            || patch.get("chain_id").is_some()
            || patch.get("zone_id").is_some()
            || patch.get("program").is_some()
            || patch.get("token_program").is_some()
            || patch.get("lns_registry").is_some()
            || patch.get("clock_elf").is_some();
        if blocks_while_proving {
            if self.private_claim_running() {
                return Self::fail_proving();
            }
            if self.wallet_send_running() {
                return Self::fail_sending();
            }
        }
        // Reload added_tokens from disk before merging so a stale parent copy can never erase a
        // token account saved by a background add_token worker.
        self.reload_added_tokens_from_disk();
        let prev_signer_raw = self.settings.signer.clone();
        let was_wallet_mode = !self.names_mode();
        let prev_wallet_dir = self.settings.wallet_dir.clone();
        let wallet_action = patch.get("signer").and_then(Value::as_str) == Some("wallet")
            || patch.get("wallet_dir").is_some()
            || patch.get("password").is_some();
        let password_given = patch.get("password").is_some();
        let mut merged = serde_json::to_value(&self.settings).unwrap_or_default();
        if let (Some(target), Some(source)) = (merged.as_object_mut(), patch.as_object()) {
            for (key, value) in source {
                if key == "password" {
                    self.password = value.as_str().filter(|p| !p.is_empty()).map(str::to_string);
                } else {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
        match serde_json::from_value::<Settings>(merged) {
            Ok(settings) => self.settings = settings,
            Err(e) => return fail(format!("settings: {e}")),
        }
        // Switching back to Names Wallet (or changing wallet folder without a new password)
        // always drops the in-memory password and opened wallet.
        if self.names_mode() {
            self.password = None;
            self.wallet_open = false;
            self.wallet_locked = false;
        } else if self.settings.wallet_dir != prev_wallet_dir && !password_given {
            self.password = None;
        }
        let metadata_only = patch
            .as_object()
            .map(|m| {
                !m.is_empty()
                    && m.keys().all(|k| {
                        matches!(
                            k.as_str(),
                            "guide_done" | "pending_private_claim" | "pending_names_request"
                        )
                    })
            })
            .unwrap_or(false);
        if let Err(e) = std::fs::create_dir_all(&self.dir).and_then(|_| {
            std::fs::write(
                self.dir.join("settings.json"),
                serde_json::to_vec_pretty(&self.settings).unwrap_or_default(),
            )
        }) {
            return fail(format!("could not save the settings: {e}"));
        }
        if metadata_only && self.client.is_some() {
            return self.settings();
        }
        self.client = None;
        self.network = None;
        self.earlier.clear();
        self.token_names.clear();
        self.dirty_schedules.clear();
        self.session_discovered.clear();
        self.accounts_cache = None;
        self.scan_chain_cache = None;
        self.scan_batch_supported = None;
        self.last_accounts.clear();
        self.wallet_open = false;
        self.wallet_locked = false;
        match self.open_inner(!wallet_action) {
            Ok(()) => self.settings_with_cached_schedules(self.wallet_open),
            Err(OpenError::Network(error)) => {
                // Names mode (and all network/RPC/zone errors) returns exactly what 0.10.6 did.
                let safe = if self.names_mode() {
                    error
                } else {
                    scrub_password(&error, self.password.as_deref())
                };
                self.status = safe.clone();
                let mut answer: Value = serde_json::from_str(&self.settings()).unwrap_or_default();
                answer["ok"] = json!(false);
                answer["error"] = json!(format!("Saved, but not connected: {safe}"));
                answer.to_string()
            }
            Err(OpenError::Wallet { message, locked }) => {
                // Failed wallet-folder open: drop bad password and fall back to a read-only chain
                // client. If no wallet folder was previously open/configured (or the path is not a
                // valid wallet folder), revert signer and wallet_dir so Vest never sticks in
                // wallet-folder mode after a failed open.
                self.password = None;
                self.wallet_open = false;
                if !locked || !was_wallet_mode {
                    self.settings.signer = prev_signer_raw;
                    self.settings.wallet_dir = prev_wallet_dir;
                    self.wallet_locked = false;
                    let _ = std::fs::create_dir_all(&self.dir).and_then(|_| {
                        std::fs::write(
                            self.dir.join("settings.json"),
                            serde_json::to_vec_pretty(&self.settings).unwrap_or_default(),
                        )
                    });
                } else {
                    self.wallet_locked = true;
                }
                self.status = message.clone();
                if let Ok(net) = self.effective_network() {
                    if let Ok(ro) = self.open_names_client(&net, false, Vec::new()) {
                        self.network = Some(net);
                        self.client = Some(ro);
                    }
                }
                let mut answer: Value = serde_json::from_str(&self.settings()).unwrap_or_default();
                answer["ok"] = json!(false);
                answer["error"] = json!(message);
                answer.to_string()
            }
        }
    }

    /// Drop any opened LEZ wallet folder and its in-memory password, and return to read-only /
    /// Names Wallet mode. Refused while a private-claim proof or wallet-folder send is running.
    pub fn close_wallet(&mut self) -> String {
        if self.private_claim_running() {
            return Self::fail_proving();
        }
        if self.wallet_send_running() {
            return Self::fail_sending();
        }
        self.password = None;
        self.client = None;
        self.network = None;
        self.earlier.clear();
        self.token_names.clear();
        self.dirty_schedules.clear();
        self.session_discovered.clear();
        self.accounts_cache = None;
        self.scan_chain_cache = None;
        self.scan_batch_supported = None;
        self.last_accounts.clear();
        self.names_accounts.clear();
        self.wallet_open = false;
        self.wallet_locked = false;
        self.private_claim_jobs.clear();
        self.wallet_send_jobs.clear();
        self.settings.signer = "names".to_string();
        self.settings.wallet_dir.clear();
        if let Err(e) = std::fs::create_dir_all(&self.dir).and_then(|_| {
            std::fs::write(
                self.dir.join("settings.json"),
                serde_json::to_vec_pretty(&self.settings).unwrap_or_default(),
            )
        }) {
            return fail(format!("could not save the settings: {e}"));
        }
        match self.open_inner(true) {
            Ok(()) => self.settings_with_cached_schedules(true),
            Err(error) => {
                self.status = error.into_message();
                self.settings()
            }
        }
    }

    /// Return `settings()` enriched with zero-RPC `cached_schedules` / `cached_names` /
    /// `cached_time` from the saved `ScanState` files when `include_cached` is true, so wallet
    /// opens, wallet switches, and "Stop using this folder" populate the list at once without
    /// waiting for a network `list()` round-trip.
    fn settings_with_cached_schedules(&mut self, include_cached: bool) -> String {
        let base = self.settings();
        if !include_cached {
            return base;
        }
        let mine: Vec<AccountId> = if self.wallet_open {
            self.last_accounts.iter().map(|a| a.id).collect()
        } else {
            Vec::new()
        };
        let Some((rows, labels, now)) = self.cached_schedules_from_scan(&mine) else {
            return base;
        };
        let mut answer: Value = serde_json::from_str(&base).unwrap_or_default();
        answer["cached_schedules"] = json!(rows);
        answer["cached_names"] = json!(labels);
        answer["cached_time"] = json!(now);
        answer.to_string()
    }

    /// Cached token display label with zero network reads (profile symbol or already-cached name).
    fn cached_token_name(&self, token: &AccountId) -> Option<String> {
        if *token == [0u8; 32] {
            return None;
        }
        if let Some(listed) = display::listed(token) {
            return Some(listed.symbol);
        }
        self.token_names.get(token).cloned()
    }

    /// Build immediate schedule rows directly from saved `vesting-discover*.json` scan files with
    /// zero network RPCs:
    /// - When `mine` is non-empty (wallet open / wallet switch): adopts matching canonical
    ///   schedules into the active deployment id map(s) and returns all matching wallet rows.
    /// - When `mine` is empty (read-only mode after closing a wallet): returns all canonical
    ///   schedules found on chain with no wallet filter.
    fn cached_schedules_from_scan(
        &mut self,
        mine: &[AccountId],
    ) -> Option<(Vec<Value>, serde_json::Map<String, Value>, u64)> {
        let own = self.network.clone()?;
        let now = self.last_chain_now.unwrap_or_else(now_epoch_ms);
        let mut labels = serde_json::Map::new();
        let mut rows = Vec::new();
        if mine.is_empty() {
            self.append_readonly_scanned_cached(&own, now, &mut labels, &mut rows);
            return Some((rows, labels, now));
        }
        if !self.wallet_job_running() {
            self.adopt_known_wallet_schedules(&own, discover::STATE_FILE, mine);
        }
        self.append_wallet_scanned_cached(
            &own,
            discover::STATE_FILE,
            mine,
            now,
            None,
            &mut labels,
            &mut rows,
        );
        for (slot, earlier) in self.earlier_networks(&own).into_iter().enumerate() {
            let Some(program) = earlier.program else {
                continue;
            };
            let file = discover::earlier_state_file(&program);
            let net = earlier.clone();
            let _ = self.on_earlier(earlier, |m| {
                if !m.wallet_job_running() {
                    m.adopt_known_wallet_schedules(&net, &file, mine);
                }
                m.append_wallet_scanned_cached(
                    &net,
                    &file,
                    mine,
                    now,
                    Some(slot),
                    &mut labels,
                    &mut rows,
                );
            });
        }
        Some((rows, labels, now))
    }

    #[allow(clippy::too_many_arguments)]
    fn append_wallet_scanned_cached(
        &self,
        dep: &Network,
        file: &str,
        mine: &[AccountId],
        now: u64,
        earlier_slot: Option<usize>,
        labels: &mut serde_json::Map<String, Value>,
        rows: &mut Vec<Value>,
    ) {
        let Some(program) = dep.program else {
            return;
        };
        let state = discover::ScanState::load_from(&self.dir, file).filter(|s| {
            s.program == b58(&program)
                && (dep.chain_id.is_empty() || dep.chain_id == s.chain_id)
                && (dep.zone_id.is_empty() || dep.zone_id == s.zone_id)
        });
        let Some(state) = state else {
            return;
        };
        let canonical_b58 = dep.token_program.map(|p| b58(&p));
        for (address, known) in &state.schedules {
            if !known.is_canonical(canonical_b58.as_deref()) {
                continue;
            }
            let (Some(account), Some(schedule)) = (discover::parse_b58(address), known.decoded())
            else {
                continue;
            };
            if !involves(&schedule, mine) {
                continue;
            }
            let local_id = self
                .client
                .as_ref()
                .and_then(|c| c.backend().schedule_id(&account));
            for who in [
                schedule.creator,
                schedule.beneficiary,
                schedule.cancel_authority,
                schedule.milestone_authority,
            ] {
                if let Some(name) = self.book.label(&who) {
                    labels.insert(hex::encode(who), json!(name));
                }
            }
            let token_name = self.cached_token_name(&schedule.token);
            let mut row = match local_id {
                Some(local) => {
                    let iface_id = match earlier_slot {
                        Some(slot) => earlier_id(slot, local),
                        None => local,
                    };
                    wire::schedule_json_named(iface_id, &schedule, now, token_name.as_deref())
                }
                None => {
                    let mut r = wire::schedule_json_named(0, &schedule, now, token_name.as_deref());
                    r["id"] = json!(address);
                    r
                }
            };
            row["address"] = json!(hex::encode(account));
            row["address_base58"] = json!(address);
            row["chain_id"] = json!(known.effective_chain_id());
            attach_claim_finality_fallback(
                &mut row,
                &schedule,
                known.claimed_seen_block,
                state.tip,
            );
            row["mine"] = json!({
                "beneficiary": mine.contains(&schedule.beneficiary),
                "creator": mine.contains(&schedule.creator),
                "cancel_authority": mine.contains(&schedule.cancel_authority),
                "milestone_authority": mine.contains(&schedule.milestone_authority),
            });
            mark_deployment(&mut row, dep, earlier_slot.and(local_id));
            rows.push(row);
        }
    }

    fn append_readonly_scanned_cached(
        &self,
        own: &Network,
        now: u64,
        labels: &mut serde_json::Map<String, Value>,
        rows: &mut Vec<Value>,
    ) {
        let mut seen: std::collections::BTreeSet<String> = rows
            .iter()
            .filter_map(|r| r["address_base58"].as_str().map(str::to_string))
            .collect();
        let mut deployments: Vec<(Network, String, bool)> =
            vec![(own.clone(), discover::STATE_FILE.to_string(), false)];
        for earlier in self.earlier_networks(own) {
            if let Some(program) = earlier.program {
                deployments.push((earlier, discover::earlier_state_file(&program), true));
            }
        }
        for (dep, file, is_earlier) in deployments {
            let state = discover::ScanState::load_from(&self.dir, &file).filter(|s| {
                dep.program.map(|p| b58(&p)) == Some(s.program.clone())
                    && (dep.chain_id.is_empty() || dep.chain_id == s.chain_id)
                    && (dep.zone_id.is_empty() || dep.zone_id == s.zone_id)
            });
            let Some(state) = state else {
                continue;
            };
            let canonical_b58 = dep.token_program.map(|p| b58(&p));
            for (address, known) in &state.schedules {
                if seen.contains(address) || !known.is_canonical(canonical_b58.as_deref()) {
                    continue;
                }
                let (Some(account), Some(schedule)) =
                    (discover::parse_b58(address), known.decoded())
                else {
                    continue;
                };
                for who in [
                    schedule.creator,
                    schedule.beneficiary,
                    schedule.cancel_authority,
                    schedule.milestone_authority,
                ] {
                    if let Some(name) = self.book.label(&who) {
                        labels.insert(hex::encode(who), json!(name));
                    }
                }
                let token_name = self.cached_token_name(&schedule.token);
                let mut row = wire::schedule_json_named(0, &schedule, now, token_name.as_deref());
                row["id"] = json!(address);
                row["address"] = json!(hex::encode(account));
                row["address_base58"] = json!(address);
                row["chain_id"] = json!(known.effective_chain_id());
                attach_claim_finality_fallback(
                    &mut row,
                    &schedule,
                    known.claimed_seen_block,
                    state.tip,
                );
                row["read_only"] = json!(true);
                row["mine"] = json!({
                    "beneficiary": false,
                    "creator": false,
                    "cancel_authority": false,
                    "milestone_authority": false,
                });
                mark_deployment(&mut row, &dep, None);
                if is_earlier {
                    row["earlier"] = json!(true);
                }
                seen.insert(address.clone());
                rows.push(row);
            }
        }
    }

    fn format_account_rows(&self, accounts: &[WalletAccount]) -> Vec<Value> {
        accounts
            .iter()
            .map(|a| {
                json!({
                    "id": hex::encode(a.id),
                    "base58": b58(&a.id),
                    "private": a.private,
                    "balance": a.balance.map(|b| b.to_string()),
                    "balance_display": a.balance.map(display::amount).unwrap_or_else(|| "Reading…".to_string()),
                    "name": self.book.label(&a.id),
                })
            })
            .collect()
    }

    /// The wallet's accounts with their native balances (`balance` is null and `balance_display`
    /// is `"Reading…"` when the wallet hasn't read a balance yet).
    pub fn accounts(&mut self) -> String {
        answer(|| {
            let accounts = self.wallet_accounts()?;
            let rows = self.format_account_rows(&accounts);
            Ok(ok(json!({ "accounts": rows })))
        })
    }

    /// Validate a token definition string (rejecting empty, bad address, LEZ zero address, or
    /// `Public/`/`Private/` prefixes) and parse its 32-byte account id.
    fn parse_token_definition_arg(definition: &str) -> Result<AccountId, String> {
        let trimmed = definition.trim();
        if trimmed.is_empty() {
            return Err(
                "Enter the token's definition address (base58, or 64 hex characters).".into(),
            );
        }
        if trimmed.starts_with("Public/") || trimmed.starts_with("Private/") {
            return Err(
                "Enter the token's definition address without a Public/ or Private/ prefix.".into(),
            );
        }
        let id = names::parse_address(trimmed)
            .ok_or("Enter the token's definition address (base58, or 64 hex characters).")?;
        if id == [0u8; 32] {
            return Err("That is LEZ, not another token's definition address.".into());
        }
        Ok(id)
    }

    /// Read canonical `(token_program, definition)` on chain for `id` in either signer mode.
    /// Returns `Ok(Ok((canonical_tp, def)))`, `Ok(Err(refusal_json))` when not on the canonical
    /// token program (reusing `earlier_token_refusal`), or `Err(msg)` on RPC/config errors.
    fn fetch_canonical_token(
        &mut self,
        id: &AccountId,
    ) -> Result<Result<(AccountId, names_backend::TokenDefinition), String>, String> {
        let (canonical, def) = if self.names_mode() {
            let backend = self.names_backend()?;
            let canonical = backend.canonical_token_program()?;
            let def = backend.token_definition_of(id)?;
            (canonical, def)
        } else {
            let _ = self.client();
            let net = match &self.network {
                Some(net) => net.clone(),
                None => self.effective_network()?,
            };
            let program = net
                .program
                .ok_or("this network names no vesting program: set one in Settings")?;
            let Some(rpc) = self.rpc_for_net(&net)? else {
                return Err("checking a token requires a chain RPC connection".into());
            };
            let canonical =
                names_backend::canonical_token_program_rpc(&rpc, &program, net.token_program)?;
            let def = names_backend::token_definition_rpc(&rpc, &canonical, id)?;
            (canonical, def)
        };
        match def {
            Some(def) => Ok(Ok((canonical, def))),
            None => Ok(Err(self.earlier_token_refusal(id))),
        }
    }

    fn added_tokens_for(&self, token_program: Option<AccountId>) -> Vec<Value> {
        let tp_b58 = token_program.map(|p| b58(&p));
        self.settings
            .added_tokens
            .iter()
            .filter(|t| {
                !t.hidden
                    && tp_b58.as_ref().is_none_or(|tp| {
                        t.token_program.is_empty() || t.token_program == *tp
                    })
            })
            .map(|t| {
                let def_id = names::parse_address(&t.definition);
                let listed = def_id.as_ref().and_then(display::listed);
                let symbol = if !t.symbol.is_empty() {
                    Some(t.symbol.clone())
                } else {
                    listed.as_ref().map(|l| l.symbol.clone())
                };
                let decimals = listed.as_ref().map(|l| l.decimals).or(t.decimals);
                let name = if !t.name.is_empty() {
                    Some(t.name.clone())
                } else {
                    None
                };
                let supply_display = def_id
                    .as_ref()
                    .and_then(|id| t.total_supply.parse::<u128>().ok().map(|s| (id, s)))
                    .map(|(id, s)| {
                        display::format_token_amount(
                            s,
                            id,
                            symbol.as_deref().or(name.as_deref()),
                            decimals,
                        )
                    });
                json!({
                    "definition": t.definition,
                    "definition_hex": def_id.map(hex::encode),
                    "name": name,
                    "symbol": symbol,
                    "decimals": decimals,
                    "total_supply": if t.total_supply.is_empty() { Value::Null } else { json!(t.total_supply) },
                    "total_supply_display": supply_display,
                    "token_program": if t.token_program.is_empty() { Value::Null } else { json!(t.token_program) },
                    "account": if t.account.is_empty() { Value::Null } else { json!(t.account) },
                })
            })
            .collect()
    }

    /// Whether `definition` (base58 or hex) is a token of the network's canonical token program:
    /// one light read of its definition, while the person types it (Vest 0.9.1, round 5).
    /// `{definition, name, symbol, decimals, total_supply, total_supply_display, token_program}`,
    /// or the plain refusal "Vest only accepts tokens made with the network's token program."
    /// Works in both Names Wallet mode and wallet-folder mode.
    pub fn check_token(&mut self, definition: &str) -> String {
        answer(|| {
            let id = Self::parse_token_definition_arg(definition)?;
            let (canonical, def) = match self.fetch_canonical_token(&id)? {
                Ok(found) => found,
                Err(refusal_json) => return Ok(refusal_json),
            };
            let name = display::clean_token_name(&def.name);
            if let Some(name) = &name {
                self.token_names.insert(id, name.clone());
            }
            let listed = display::listed(&id);
            let supply_display = display::amount_of_named(def.total_supply, &id, name.as_deref());
            Ok(ok(json!({
                "definition": b58(&id),
                "name": name,
                "symbol": listed.as_ref().map(|t| t.symbol.clone()),
                "decimals": listed.as_ref().map(|t| t.decimals),
                "total_supply": def.total_supply.to_string(),
                "total_supply_display": supply_display,
                "token_program": b58(&canonical),
            })))
        })
    }

    /// Remember a canonical token in `settings.json` so it shows in "What to pay" and Receiving
    /// even at zero balance. Validates the address, reads name and supply from the chain, refuses
    /// anything not made with the network's token program (existing message), and refuses duplicates.
    pub fn add_token(&mut self, definition: &str) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.reload_added_tokens_from_disk();
        answer(|| {
            let id = Self::parse_token_definition_arg(definition)?;
            let (canonical, def) = match self.fetch_canonical_token(&id)? {
                Ok(found) => found,
                Err(refusal_json) => return Ok(refusal_json),
            };
            let def_b58 = b58(&id);
            let tp_b58 = b58(&canonical);
            let name = display::clean_token_name(&def.name);
            let listed = display::listed(&id);
            let display_label = listed
                .as_ref()
                .map(|t| t.symbol.clone())
                .or_else(|| name.clone())
                .unwrap_or_else(|| short_code(&def_b58));
            if self.settings.added_tokens.iter().any(|t| {
                !t.hidden
                    && t.definition == def_b58
                    && (t.token_program.is_empty() || t.token_program == tp_b58)
            }) {
                return Ok(json!({
                    "ok": false,
                    "duplicate": true,
                    "error": format!("{display_label} is already added."),
                })
                .to_string());
            }
            if let Some(name) = &name {
                self.token_names.insert(id, name.clone());
            }
            // Check whether an account in the active wallet already holds this token (ordinary or fixed ATA).
            let existing_account = self
                .find_holding_account_for(&id, &canonical)
                .unwrap_or(None);
            let ata_account = self.fixed_token_account_for_primary(&id, &canonical);
            let entry = if let Some(hidden_entry) =
                self.settings.added_tokens.iter_mut().find(|t| {
                    t.hidden
                        && t.definition == def_b58
                        && (t.token_program.is_empty() || t.token_program == tp_b58)
                }) {
                hidden_entry.hidden = false;
                hidden_entry.name = name.clone().unwrap_or_default();
                hidden_entry.symbol = listed
                    .as_ref()
                    .map(|t| t.symbol.clone())
                    .unwrap_or_default();
                hidden_entry.decimals = listed.as_ref().map(|t| t.decimals);
                hidden_entry.total_supply = def.total_supply.to_string();
                hidden_entry.token_program = tp_b58.clone();
                hidden_entry.account.clear();
                hidden_entry.clone()
            } else {
                let entry = AddedToken {
                    definition: def_b58.clone(),
                    name: name.clone().unwrap_or_default(),
                    symbol: listed
                        .as_ref()
                        .map(|t| t.symbol.clone())
                        .unwrap_or_default(),
                    decimals: listed.as_ref().map(|t| t.decimals),
                    total_supply: def.total_supply.to_string(),
                    token_program: tp_b58.clone(),
                    account: String::new(),
                    hidden: false,
                };
                self.settings.added_tokens.push(entry.clone());
                entry
            };
            self.save_settings()?;
            let supply_display = display::amount_of_named(def.total_supply, &id, name.as_deref());
            let (acct_out, holding_ready) = match (existing_account, ata_account) {
                (Some(acct), _) => (Some(b58(&acct)), true),
                (None, Some((ata, exists))) => (Some(b58(&ata)), exists),
                (None, None) => (None, false),
            };
            Ok(ok(json!({
                "token": {
                    "definition": entry.definition,
                    "definition_hex": hex::encode(id),
                    "name": name,
                    "symbol": listed.as_ref().map(|t| t.symbol.clone()),
                    "decimals": entry.decimals,
                    "total_supply": entry.total_supply,
                    "total_supply_display": supply_display,
                    "token_program": tp_b58,
                    "account": acct_out,
                    "holding_ready": holding_ready,
                },
                "added_tokens": self.added_tokens_for(Some(canonical)),
            })))
        })
    }

    /// Remove a remembered token from `settings.json` (never deletes any wallet keys or holdings;
    /// the deterministic fixed ATA address can always be derived again).
    pub fn remove_token(&mut self, definition: &str) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.reload_added_tokens_from_disk();
        answer(|| {
            let id = Self::parse_token_definition_arg(definition)?;
            let def_b58 = b58(&id);
            let own = match &self.network {
                Some(net) => Some(net.clone()),
                None => self.effective_network().ok(),
            };
            let tp_b58 = own.as_ref().and_then(|n| n.token_program).map(|p| b58(&p));
            let before = self.settings.added_tokens.len();
            self.settings.added_tokens.retain(|t| {
                let matches = !t.hidden
                    && t.definition == def_b58
                    && tp_b58
                        .as_ref()
                        .is_none_or(|tp| t.token_program.is_empty() || t.token_program == *tp);
                !matches
            });
            if self.settings.added_tokens.len() == before {
                return Err("That token is not in your added tokens list.".into());
            }
            self.save_settings()?;
            Ok(ok(json!({
                "removed": def_b58,
                "added_tokens": self.added_tokens_for(own.and_then(|n| n.token_program)),
            })))
        })
    }

    /// Parse `token_setup_plan` input: accepts either a bare token definition address or a JSON
    /// object `{"definition": "...", "owner": "...", "simulate": true|false}`.
    fn parse_token_setup_arg(input: &str) -> Result<(AccountId, Option<AccountId>, bool), String> {
        let trimmed = input.trim();
        if trimmed.starts_with('{') {
            let val: Value =
                serde_json::from_str(trimmed).map_err(|e| format!("invalid JSON: {e}"))?;
            let def_str = val
                .get("definition")
                .or_else(|| val.get("token"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let def = Self::parse_token_definition_arg(def_str)?;
            let owner = match val
                .get("owner")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => Some(
                    names::parse_address(raw)
                        .ok_or_else(|| format!("'{raw}' is not a valid owner account address"))?,
                ),
                None => None,
            };
            let simulate = val
                .get("simulate")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            return Ok((def, owner, simulate));
        }
        Ok((Self::parse_token_definition_arg(trimmed)?, None, false))
    }

    /// Fixed ATA address and on-chain existence for the active wallet's primary public account,
    /// when `programs.ata` is configured.
    fn fixed_token_account_for_primary(
        &mut self,
        definition: &AccountId,
        token_program: &AccountId,
    ) -> Option<(AccountId, bool)> {
        let net = match &self.network {
            Some(net) => net.clone(),
            None => self.effective_network().ok()?,
        };
        let ata_prog = net.ata_program?;
        let accounts = self.wallet_accounts().ok()?;
        let owner = accounts.iter().find(|a| !a.private)?.id;
        let rpc = self.rpc_for_net(&net).ok()??;
        let ta = names_backend::token_account_for_rpc(
            &rpc,
            Some(&ata_prog),
            token_program,
            &owner,
            definition,
        )
        .ok()??;
        Some((ta.account, ta.exists))
    }

    /// Find an ordinary public account in the active wallet that already holds `definition` under
    /// `token_program`. When multiple accounts hold the same token, picks the one with the largest
    /// token balance (same rule in both Names Wallet mode and wallet-folder mode; no picker).
    fn find_holding_account_for(
        &mut self,
        definition: &AccountId,
        token_program: &AccountId,
    ) -> Result<Option<AccountId>, String> {
        if self.names_mode() {
            let Ok(backend) = self.names_backend() else {
                return Ok(None);
            };
            let holdings = backend.token_holdings()?;
            let mut best: Option<(AccountId, u128)> = None;
            for h in holdings
                .into_iter()
                .filter(|h| !h.is_ata && h.definition == *definition)
            {
                if best.is_none_or(|(_, bal)| h.balance > bal) {
                    best = Some((h.account, h.balance));
                }
            }
            return Ok(best.map(|(id, _)| id));
        }
        if !self.wallet_open {
            return Ok(None);
        }
        let accounts = self.wallet_accounts()?;
        let net = match &self.network {
            Some(net) => net.clone(),
            None => self.effective_network()?,
        };
        let Some(rpc) = self.rpc_for_net(&net)? else {
            return Ok(None);
        };
        let mut best: Option<(AccountId, u128)> = None;
        for a in accounts.iter().filter(|a| !a.private) {
            if let Ok(Some(names_backend::TokenState::Holding(h))) =
                names_backend::token_state_rpc(&rpc, &a.id, token_program)
            {
                if *h.definition_id.value() == *definition
                    && best.is_none_or(|(_, bal)| h.balance > bal)
                {
                    best = Some((a.id, h.balance));
                }
            }
        }
        Ok(best.map(|(id, _)| id))
    }

    /// Resolve the token-holding account for `(owner, definition)` through the single SDK rule
    /// (`vesting_sdk::resolve_token_account`):
    /// (a) `owner` itself if it holds `definition`,
    /// (b) the fixed ATA for `(owner, definition)` if it exists on chain,
    /// (c) any existing ordinary account in the wallet that already holds `definition`,
    /// (d) else the fixed ATA for `(owner, definition)` with `exists = false`.
    /// Returns `(account, exists, is_ata, balance)`.
    fn resolve_token_account_for(
        &mut self,
        owner: &AccountId,
        definition: &AccountId,
        token_program: &AccountId,
        ata_program: Option<&AccountId>,
    ) -> Result<(AccountId, bool, bool, u128), String> {
        let accounts = if !self.names_mode() && !self.last_accounts.is_empty() {
            self.last_accounts.clone()
        } else {
            self.wallet_accounts().unwrap_or_default()
        };
        self.resolve_token_account_with_accounts(
            owner,
            definition,
            token_program,
            ata_program,
            &accounts,
        )
    }

    fn resolve_token_account_with_accounts(
        &mut self,
        owner: &AccountId,
        definition: &AccountId,
        token_program: &AccountId,
        ata_program: Option<&AccountId>,
        accounts: &[WalletAccount],
    ) -> Result<(AccountId, bool, bool, u128), String> {
        let net = match &self.network {
            Some(net) => net.clone(),
            None => self.effective_network()?,
        };
        let rpc = self.rpc_for_net(&net)?;
        if let Some(ref rpc) = rpc {
            let owner_holding = match names_backend::token_state_rpc(rpc, owner, token_program) {
                Ok(Some(names_backend::TokenState::Holding(h))) => {
                    Some((*h.definition_id.value(), h.balance))
                }
                _ => None,
            };
            if let Some(ata_prog) = ata_program {
                let (ata, _seed) = vesting_sdk::lez::derive_token_account(
                    *ata_prog,
                    *token_program,
                    *owner,
                    *definition,
                );
                if owner_holding.is_some_and(|(def, _)| def == *definition) {
                    let ta = vesting_sdk::resolve_token_account(
                        *owner,
                        *definition,
                        owner_holding,
                        ata,
                        None,
                        &[],
                    );
                    return Ok((ta.account, ta.exists, ta.is_ata, ta.balance));
                }
                let ata_holding = match names_backend::token_state_rpc(rpc, &ata, token_program) {
                    Ok(Some(names_backend::TokenState::Holding(h))) => {
                        Some((*h.definition_id.value(), h.balance))
                    }
                    _ => None,
                };
                if ata_holding.is_some_and(|(def, _)| def == *definition) {
                    let ta = vesting_sdk::resolve_token_account(
                        *owner,
                        *definition,
                        owner_holding,
                        ata,
                        ata_holding,
                        &[],
                    );
                    return Ok((ta.account, ta.exists, ta.is_ata, ta.balance));
                }
                let other_ids: Vec<AccountId> = accounts
                    .iter()
                    .filter(|a| !a.private && a.id != *owner && a.id != ata)
                    .map(|a| a.id)
                    .collect();
                let mut wallet_holdings = Vec::new();
                if !other_ids.is_empty() {
                    let states =
                        match names_backend::token_states_batch_rpc(rpc, &other_ids, token_program)
                        {
                            Ok(states) => states,
                            Err(_) => other_ids
                                .iter()
                                .map(|id| {
                                    names_backend::token_state_rpc(rpc, id, token_program)
                                        .ok()
                                        .flatten()
                                })
                                .collect(),
                        };
                    for (acct_id, st) in other_ids.into_iter().zip(states.into_iter()) {
                        if let Some(names_backend::TokenState::Holding(h)) = st {
                            wallet_holdings.push((acct_id, *h.definition_id.value(), h.balance));
                        }
                    }
                }
                let ta = vesting_sdk::resolve_token_account(
                    *owner,
                    *definition,
                    owner_holding,
                    ata,
                    ata_holding,
                    &wallet_holdings,
                );
                return Ok((ta.account, ta.exists, ta.is_ata, ta.balance));
            }
            if let Some((def, bal)) = owner_holding {
                if def == *definition {
                    return Ok((*owner, true, false, bal));
                }
            }
        } else if let Some(ata_prog) = ata_program {
            let (ata, _seed) = vesting_sdk::lez::derive_token_account(
                *ata_prog,
                *token_program,
                *owner,
                *definition,
            );
            let ta = vesting_sdk::resolve_token_account(*owner, *definition, None, ata, None, &[]);
            return Ok((ta.account, ta.exists, ta.is_ata, ta.balance));
        }
        if let Some(existing) = self.find_holding_account_for(definition, token_program)? {
            return Ok((existing, true, false, 0));
        }
        Ok((*owner, false, false, 0))
    }

    /// Estimate the plan and fee for setting up the fixed token account (ATA) for `definition`
    /// (and optional `owner` / `simulate` via JSON `{"definition", "owner", "simulate"}`).
    /// Same rule on ALL wallets: if the wallet already holds the token (on `owner`, on the fixed
    /// ATA, or on an existing ordinary account), reports `ready: true`; otherwise shows the token
    /// id, the deterministic fixed address, and the fee.
    /// Background destination checks omit `simulate` (0 wallet syncs, 0 dry-run simulations);
    /// user-facing set-up sheets pass `"simulate": true` so wallet-folder mode runs the exact
    /// dry run (`LezBackend::estimate_create_token_account_fee`, identical to `pre_claim_summary`)
    /// and reports `fee_simulated: true` (falling back to head base fees if unavailable).
    pub fn token_setup_plan(&mut self, definition: &str) -> String {
        self.reload_added_tokens_from_disk();
        answer(|| {
            let (id, explicit_owner, simulate) = Self::parse_token_setup_arg(definition)?;
            let (canonical, def) = match self.fetch_canonical_token(&id)? {
                Ok(found) => found,
                Err(refusal_json) => return Ok(refusal_json),
            };
            let def_b58 = b58(&id);
            let tp_b58 = b58(&canonical);
            let name = display::clean_token_name(&def.name);
            if let Some(name) = &name {
                self.token_names.insert(id, name.clone());
            }
            let net = match &self.network {
                Some(net) => net.clone(),
                None => self.effective_network()?,
            };
            let listed = net
                .tokens
                .iter()
                .find(|t| t.definition == id)
                .map(|t| display::Listed {
                    definition: t.definition,
                    symbol: t.symbol.clone(),
                    decimals: t.decimals,
                })
                .or_else(|| display::listed(&id));
            let label = listed
                .as_ref()
                .map(|t| t.symbol.clone())
                .or_else(|| name.clone())
                .unwrap_or_else(|| short_code(&def_b58));
            let supply_display =
                display::amount_of_token(def.total_supply, &id, name.as_deref(), listed.as_ref());
            let already_added = self.settings.added_tokens.iter().any(|t| {
                !t.hidden
                    && t.definition == def_b58
                    && (t.token_program.is_empty() || t.token_program == tp_b58)
            });
            let ata_program = net.ata_program;
            let is_names = self.names_mode();
            if !is_names && !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            // Reuse known wallet accounts without triggering a full WalletCore::new_update_chain
            // sync; native balances are refreshed via lightweight direct RPC below only if needed.
            let cache_fresh = self
                .accounts_cache
                .as_ref()
                .is_some_and(|(at, _)| at.elapsed() < std::time::Duration::from_secs(10));
            let accounts = if !is_names && !self.last_accounts.is_empty() {
                self.last_accounts.clone()
            } else {
                self.wallet_accounts()?
            };
            let owner =
                explicit_owner.or_else(|| accounts.iter().find(|a| !a.private).map(|a| a.id));

            let Some(owner) = owner else {
                let no_signer = is_names && accounts.is_empty();
                return Ok(ok(json!({
                    "signer": if is_names { "names" } else { "wallet" },
                    "no_signer": no_signer,
                    "definition": def_b58,
                    "name": name,
                    "symbol": listed.as_ref().map(|t| t.symbol.clone()),
                    "decimals": listed.as_ref().map(|t| t.decimals),
                    "total_supply": def.total_supply.to_string(),
                    "total_supply_display": supply_display,
                    "token_program": tp_b58,
                    "ata_program": ata_program.map(|p| b58(&p)),
                    "already_added": already_added,
                    "ready": false,
                    "is_ata": ata_program.is_some(),
                    "owner": Value::Null,
                    "account": Value::Null,
                    "fee_payer": Value::Null,
                    "covered": false,
                    "note": if no_signer {
                        "A signer is needed to set up a token account. Connect Names Wallet or use a LEZ wallet folder."
                    } else {
                        "No public account in this wallet yet."
                    },
                })));
            };

            let (target_account, exists, is_ata, balance) = self
                .resolve_token_account_with_accounts(
                    &owner,
                    &id,
                    &canonical,
                    ata_program.as_ref(),
                    &accounts,
                )?;

            if exists {
                return Ok(ok(json!({
                    "signer": if is_names { "names" } else { "wallet" },
                    "definition": def_b58,
                    "name": name,
                    "symbol": listed.as_ref().map(|t| t.symbol.clone()),
                    "decimals": listed.as_ref().map(|t| t.decimals),
                    "total_supply": def.total_supply.to_string(),
                    "total_supply_display": supply_display,
                    "token_program": tp_b58,
                    "ata_program": ata_program.map(|p| b58(&p)),
                    "already_added": already_added,
                    "ready": true,
                    "is_ata": is_ata,
                    "owner": b58(&owner),
                    "owner_hex": hex::encode(owner),
                    "account": b58(&target_account),
                    "account_hex": hex::encode(target_account),
                    "balance": balance.to_string(),
                    "balance_display": display::amount_of_token(balance, &id, name.as_deref(), listed.as_ref()),
                    "setup_fee": "0",
                    "setup_fee_display": display::amount(0),
                    "setup_reserve": "0",
                    "setup_reserve_display": display::amount(0),
                    "fee_simulated": false,
                    "covered": true,
                    "short_by": "0",
                    "short_by_display": display::amount(0),
                    "note": format!("Your wallet already has an account for {label} ({}).", short_code(&b58(&target_account))),
                })));
            }

            let Some(ata_prog) = ata_program else {
                return Err(
                    "This network profile does not configure an ATA program (`programs.ata`)."
                        .into(),
                );
            };

            let rpc_opt = self.rpc_for_net(&net)?;
            let (base_exec, base_stor) = rpc_opt
                .as_ref()
                .map(|rpc| names_backend::head_base_fees_rpc(rpc))
                .unwrap_or((
                    names_backend::MEASURED_BASE_FEE_EXEC,
                    names_backend::MEASURED_BASE_FEE_STOR,
                ));
            let (est_fee, est_reserve) =
                names_backend::estimate_ata_create_fee(base_exec, base_stor);

            if is_names {
                let mut setup = names_backend::ata_create_call(&ata_prog, &canonical, &owner, &id);
                setup["summary"] = json!(format!(
                    "Set up your {label} account ({})",
                    short_code(&b58(&target_account))
                ));
                return Ok(ok(json!({
                    "signer": "names",
                    "definition": def_b58,
                    "name": name,
                    "symbol": listed.as_ref().map(|t| t.symbol.clone()),
                    "decimals": listed.as_ref().map(|t| t.decimals),
                    "total_supply": def.total_supply.to_string(),
                    "total_supply_display": supply_display,
                    "token_program": tp_b58,
                    "ata_program": b58(&ata_prog),
                    "already_added": already_added,
                    "ready": false,
                    "is_ata": true,
                    "owner": b58(&owner),
                    "account": b58(&target_account),
                    "fee_payer": b58(&owner),
                    "setup": setup,
                    "setup_fee": est_fee.to_string(),
                    "setup_fee_display": display::amount(est_fee),
                    "setup_reserve": est_reserve.to_string(),
                    "setup_reserve_display": display::amount(est_reserve),
                    "fee_simulated": false,
                    "covered": true,
                    "short_by": "0",
                    "short_by_display": display::amount(0),
                })));
            }

            // Wallet-folder mode: read only the native LEZ balance(s) needed via direct RPC
            // (0 wallet syncs, 0 dry-run simulations). Check `owner` first; only read other
            // public accounts if `owner` cannot cover `est_reserve`.
            let fresh_balance = |acct: &WalletAccount| -> u128 {
                if cfg!(feature = "lez") && !cache_fresh {
                    if let Some(ref rpc) = rpc_opt {
                        if let Ok(bal) = names_backend::native_balance_rpc(rpc, &acct.id) {
                            return bal;
                        }
                    }
                }
                acct.balance.unwrap_or(0)
            };
            let owner_acct = accounts
                .iter()
                .find(|a| !a.private && a.id == owner)
                .cloned();
            let owner_bal = owner_acct.as_ref().map(&fresh_balance).unwrap_or(0);
            let (fee_payer_acct, mut fee_payer_balance) = match &owner_acct {
                Some(o) if owner_bal >= est_reserve => (Some(o.clone()), owner_bal),
                _ => {
                    let mut best: Option<(WalletAccount, u128)> =
                        owner_acct.clone().map(|o| (o, owner_bal));
                    for a in accounts.iter().filter(|a| !a.private && a.id != owner) {
                        let bal = fresh_balance(a);
                        if best.as_ref().is_none_or(|(_, b)| bal > *b) {
                            best = Some((a.clone(), bal));
                        }
                    }
                    match best {
                        Some((acct, bal)) => (Some(acct), bal),
                        None => (None, 0),
                    }
                }
            };

            let (setup_fee, setup_reserve, fee_simulated, revert_reason) =
                if simulate && !self.wallet_job_running() {
                    if let Some(ref payer) = fee_payer_acct {
                        match self.client().and_then(|c| {
                            vesting_sdk::Backend::estimate_create_token_account_fee(
                                c.backend_mut(),
                                owner,
                                id,
                                payer.id,
                            )
                            .map_err(|e| e.to_string())
                        }) {
                            Ok(Some(sim)) => {
                                if let Some(avail) = sim.available {
                                    fee_payer_balance = avail;
                                }
                                (sim.fee, sim.reserve, true, sim.revert_reason)
                            }
                            Ok(None) | Err(_) => (est_fee, est_reserve, false, None::<String>),
                        }
                    } else {
                        (est_fee, est_reserve, false, None::<String>)
                    }
                } else {
                    (est_fee, est_reserve, false, None::<String>)
                };

            let covered = fee_payer_acct.is_some()
                && revert_reason.is_none()
                && fee_payer_balance >= setup_reserve;
            let short_by = setup_reserve.saturating_sub(fee_payer_balance);

            Ok(ok(json!({
                "signer": "wallet",
                "definition": def_b58,
                "name": name,
                "symbol": listed.as_ref().map(|t| t.symbol.clone()),
                "decimals": listed.as_ref().map(|t| t.decimals),
                "total_supply": def.total_supply.to_string(),
                "total_supply_display": supply_display,
                "token_program": tp_b58,
                "ata_program": b58(&ata_prog),
                "already_added": already_added,
                "ready": false,
                "is_ata": true,
                "owner": b58(&owner),
                "account": b58(&target_account),
                "fee_payer": fee_payer_acct.as_ref().map(|a| b58(&a.id)),
                "fee_payer_balance": fee_payer_balance.to_string(),
                "fee_payer_balance_display": display::amount(fee_payer_balance),
                "setup_fee": setup_fee.to_string(),
                "setup_fee_display": display::amount(setup_fee),
                "setup_reserve": setup_reserve.to_string(),
                "setup_reserve_display": display::amount(setup_reserve),
                "fee_simulated": fee_simulated,
                "revert_reason": revert_reason,
                "covered": covered,
                "short_by": short_by.to_string(),
                "short_by_display": display::amount(short_by),
            })))
        })
    }

    /// Background worker body for `wallet_send_start("add_token", { definition, owner? })`:
    /// creates the deterministic fixed token account (ATA) for `(owner, definition)` in one
    /// `ata_core::Message::Create` transaction, or finishes cleanly without sending if it (or an
    /// existing ordinary holding) already exists.
    fn setup_token_worker(
        &mut self,
        definition: &str,
        owner_arg: Option<&str>,
        progress: &std::sync::Arc<std::sync::Mutex<WalletSendState>>,
    ) -> String {
        self.forget_reads();
        self.reload_added_tokens_from_disk();
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        answer(|| {
            let id = Self::parse_token_definition_arg(definition)?;
            let (canonical, def) = match self.fetch_canonical_token(&id)? {
                Ok(found) => found,
                Err(refusal_json) => return Ok(refusal_json),
            };
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            let net = match &self.network {
                Some(net) => net.clone(),
                None => self.effective_network()?,
            };
            let def_b58 = b58(&id);
            let tp_b58 = b58(&canonical);
            let name = display::clean_token_name(&def.name);
            let listed = display::listed(&id);
            let label = listed
                .as_ref()
                .map(|t| t.symbol.clone())
                .or_else(|| name.clone())
                .unwrap_or_else(|| short_code(&def_b58));
            if let Some(name) = &name {
                self.token_names.insert(id, name.clone());
            }

            // Reuse the accounts already known from the parent module (avoiding a redundant
            // `WalletCore::new_update_chain` wallet sync inside the worker before creating the ATA).
            let accounts = if !self.last_accounts.is_empty() {
                self.last_accounts.clone()
            } else {
                self.wallet_accounts()?
            };
            let explicit_owner = match owner_arg.map(str::trim).filter(|s| !s.is_empty()) {
                Some(raw) => Some(
                    names::parse_address(raw)
                        .ok_or_else(|| format!("'{raw}' is not a valid owner account address"))?,
                ),
                None => None,
            };
            let owner = explicit_owner
                .or_else(|| accounts.iter().find(|a| !a.private).map(|a| a.id))
                .ok_or("No public account in this wallet folder.")?;

            let remember_token = |settings: &mut Settings| {
                if let Some(existing) = settings.added_tokens.iter_mut().find(|t| {
                    t.definition == def_b58
                        && (t.token_program.is_empty() || t.token_program == tp_b58)
                }) {
                    existing.hidden = false;
                    existing.name = name.clone().unwrap_or_default();
                    existing.symbol = listed
                        .as_ref()
                        .map(|t| t.symbol.clone())
                        .unwrap_or_default();
                    existing.decimals = listed.as_ref().map(|t| t.decimals);
                    existing.total_supply = def.total_supply.to_string();
                    existing.token_program = tp_b58.clone();
                    existing.account.clear();
                } else {
                    settings.added_tokens.push(AddedToken {
                        definition: def_b58.clone(),
                        name: name.clone().unwrap_or_default(),
                        symbol: listed
                            .as_ref()
                            .map(|t| t.symbol.clone())
                            .unwrap_or_default(),
                        decimals: listed.as_ref().map(|t| t.decimals),
                        total_supply: def.total_supply.to_string(),
                        token_program: tp_b58.clone(),
                        account: String::new(),
                        hidden: false,
                    });
                }
            };

            let (target_account, exists, is_ata, _balance) =
                self.resolve_token_account_for(&owner, &id, &canonical, net.ata_program.as_ref())?;

            // Already exists (ordinary holding or fixed ATA landed previously): remember token and
            // finish cleanly without sending a second transaction.
            if exists {
                remember_token(&mut self.settings);
                self.save_settings()?;
                return Ok(ok(json!({
                    "definition": def_b58,
                    "name": name,
                    "symbol": listed.as_ref().map(|t| t.symbol.clone()),
                    "decimals": listed.as_ref().map(|t| t.decimals),
                    "total_supply": def.total_supply.to_string(),
                    "owner": b58(&owner),
                    "account": b58(&target_account),
                    "account_hex": hex::encode(target_account),
                    "is_ata": is_ata,
                    "already_ready": true,
                    "tx": Value::Null,
                })));
            }

            let ata_prog = net.ata_program.ok_or(
                "This network profile does not configure an ATA program (`programs.ata`).",
            )?;
            let (base_exec, base_stor) = self
                .rpc_for_net(&net)?
                .map(|rpc| names_backend::head_base_fees_rpc(&rpc))
                .unwrap_or((
                    names_backend::MEASURED_BASE_FEE_EXEC,
                    names_backend::MEASURED_BASE_FEE_STOR,
                ));
            let (_est_fee, est_reserve) =
                names_backend::estimate_ata_create_fee(base_exec, base_stor);

            // Pick fee payer: owner if it covers the fee, else the highest-LEZ public account.
            let owner_acct = accounts
                .iter()
                .find(|a| !a.private && a.id == owner)
                .cloned();
            let richest = accounts
                .iter()
                .filter(|a| !a.private)
                .max_by_key(|a| a.balance.unwrap_or(0))
                .cloned();
            let fee_payer = match (&owner_acct, &richest) {
                (Some(o), _) if o.balance.unwrap_or(0) >= est_reserve => o.clone(),
                (_, Some(r)) => r.clone(),
                (Some(o), None) => o.clone(),
                (None, None) => {
                    return Err(format!(
                        "No account in this wallet folder has enough LEZ for the set-up fee ({}).",
                        display::amount(est_reserve)
                    ));
                }
            };

            // Check `fee_payer`'s native balance against the live head reserve without running a
            // second dry-run simulation + wallet sync here (`wallet_create_token_account` ->
            // `WalletCore::send_tx_with_pre_check` already simulates with `allow_revert = false`
            // right before signing and submitting).
            let needed = est_reserve;
            let have = {
                #[cfg(feature = "lez")]
                {
                    self.rpc_for_net(&net)
                        .ok()
                        .flatten()
                        .and_then(|rpc| names_backend::native_balance_rpc(&rpc, &fee_payer.id).ok())
                        .unwrap_or_else(|| fee_payer.balance.unwrap_or(0))
                }
                #[cfg(not(feature = "lez"))]
                {
                    fee_payer.balance.unwrap_or(0)
                }
            };
            if have < needed {
                let short = needed.saturating_sub(have);
                return Err(format!(
                    "Setting up your {label} account needs {} from {}, which holds {}. Add at least {} first, then try again.",
                    display::amount(needed),
                    short_code(&b58(&fee_payer.id)),
                    display::amount(have),
                    display::amount(short),
                ));
            }

            if let Ok(mut slot) = progress.lock() {
                if let WalletSendState::Running {
                    step,
                    steps,
                    step_label,
                    ..
                } = &mut *slot
                {
                    *step = Some(1);
                    *steps = Some(1);
                    *step_label = None;
                }
            }
            let (created_ata, tx) =
                self.wallet_create_token_account(ata_prog, canonical, owner, id, fee_payer.id)?;
            remember_token(&mut self.settings);
            self.save_settings()?;
            self.forget_reads();
            Ok(ok(json!({
                "definition": def_b58,
                "name": name,
                "symbol": listed.as_ref().map(|t| t.symbol.clone()),
                "decimals": listed.as_ref().map(|t| t.decimals),
                "total_supply": def.total_supply.to_string(),
                "owner": b58(&owner),
                "account": b58(&created_ata),
                "account_hex": hex::encode(created_ata),
                "is_ata": true,
                "already_ready": false,
                "tx": tx,
            })))
        })
    }

    fn wallet_create_token_account(
        &mut self,
        #[allow(unused_variables)] ata_program: AccountId,
        #[allow(unused_variables)] token_program: AccountId,
        owner: AccountId,
        definition: AccountId,
        #[allow(unused_variables)] fee_payer: AccountId,
    ) -> Result<(AccountId, Value), String> {
        #[cfg(feature = "lez")]
        {
            if let AppBackend::Wallet(backend) = self.client()?.backend_mut() {
                let ata = backend
                    .create_token_account(owner, definition, fee_payer)
                    .map_err(|e| e.to_string())?;
                return Ok((ata, self.tx()));
            }
            Err("not in wallet-folder mode".into())
        }
        #[cfg(not(feature = "lez"))]
        {
            #[cfg(test)]
            if self
                .test_fail_next_token_init
                .swap(false, std::sync::atomic::Ordering::SeqCst)
            {
                return Err("Simulated ATA Create failure.".into());
            }
            #[cfg(test)]
            self.test_setup_transfers
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (ata, _seed) = vesting_sdk::lez::derive_token_account(
                ata_program,
                token_program,
                owner,
                definition,
            );
            Ok((ata, json!({ "hash": "test-ata-create", "block": 1 })))
        }
    }

    /// `check_token`'s refusal for `id`, which is no token of the network's token program. When
    /// it is a token of an earlier deployment's token program (VESTTEST on DtFUN7), the answer
    /// says so in words and carries `definition`, `name`, `earlier_token_program` and
    /// `token_program` (the network's), so the app can name both (journey round vt1, item 5).
    /// Otherwise the plain canonical-token refusal. One more read per earlier deployment.
    fn earlier_token_refusal(&mut self, id: &AccountId) -> String {
        let plain = fail(names_backend::NON_CANONICAL_TOKEN_MSG);
        let own = match &self.network {
            Some(net) => net.clone(),
            None => match self.effective_network() {
                Ok(net) => net,
                Err(_) => return plain,
            },
        };
        for net in self.earlier_networks(&own) {
            let Some(earlier_token) = net.token_program else {
                continue;
            };
            if own.token_program == Some(earlier_token) {
                continue;
            }
            let found = if self.names_mode() {
                self.on_earlier(net, |m| {
                    m.names_backend()
                        .and_then(|backend| backend.token_definition_of(id))
                })
                .and_then(|r| r)
            } else {
                match self.rpc_for_net(&net) {
                    Ok(Some(rpc)) => names_backend::token_definition_rpc(&rpc, &earlier_token, id),
                    _ => Ok(None),
                }
            };
            let Ok(Some(def)) = found else {
                continue;
            };
            let name = display::clean_token_name(&def.name);
            let shown = name.clone().unwrap_or_else(|| short_code(&b58(id)));
            let current = own
                .token_program
                .map(|p| format!("the network's token program {}", short_code(&b58(&p))))
                .unwrap_or_else(|| "the network's token program".to_string());
            return json!({
                "ok": false,
                "error": format!(
                    "{shown} is a token of the earlier token program ({}). New schedules use {current}: choose a token made there, or pay in LEZ.",
                    short_code(&b58(&earlier_token))
                ),
                "definition": b58(id),
                "name": name,
                "earlier_token_program": b58(&earlier_token),
                "token_program": own.token_program.map(|p| b58(&p)),
            })
            .to_string();
        }
        plain
    }

    /// The token holdings of the shared public accounts under the network's token program:
    /// `{token_program, holdings: [{account, account_base58, definition, definition_hex, name,
    /// symbol, balance, balance_display, total_supply}], earlier: [{program, token_program,
    /// holdings, error}]}`, `earlier` (only when the network lists earlier deployments) giving
    /// each earlier deployment's holdings under its own token program. Also remembers each
    /// token's name for schedule display in `list()`. Works in both Names Wallet mode and
    /// wallet-folder mode.
    pub fn token_holdings(&mut self) -> String {
        answer(|| {
            if !self.names_mode() {
                let _ = self.client();
                let own = match &self.network {
                    Some(net) => net.clone(),
                    None => self.effective_network()?,
                };
                let accounts = if self.wallet_open {
                    if !self.last_accounts.is_empty() {
                        self.last_accounts.clone()
                    } else {
                        self.wallet_accounts()?
                    }
                } else {
                    Vec::new()
                };
                let (token_program, rows) = self.holdings_wallet_for(&own, &accounts)?;
                let added = self.added_tokens_for(token_program);
                let mut reply = json!({
                    "token_program": token_program.map(|p| b58(&p)),
                    "holdings": rows,
                    "added_tokens": added,
                });
                let mut earlier = Vec::new();
                for net in self.earlier_networks(&own) {
                    let mut entry = json!({
                        "program": net.program.map(|p| b58(&p)),
                        "token_program": net.token_program.map(|p| b58(&p)),
                    });
                    match self.holdings_wallet_for(&net, &accounts) {
                        Ok((_, rows)) => entry["holdings"] = json!(rows),
                        Err(error) => {
                            entry["holdings"] = Value::Null;
                            entry["error"] = json!(error);
                        }
                    }
                    earlier.push(entry);
                }
                if !earlier.is_empty() {
                    reply["earlier"] = json!(earlier);
                }
                return Ok(ok(reply));
            }
            let (token_program, rows) = self.holdings_here()?;
            let added = self.added_tokens_for(token_program);
            let mut reply = json!({
                "token_program": token_program.map(|p| b58(&p)),
                "holdings": rows,
                "added_tokens": added,
            });
            // Each earlier deployment's holdings, under its own token program: an earlier
            // schedule's claim lands in a holding of that program (VESTTEST on DtFUN7), never
            // the network's (journey round vt1, item 1). A failed read is that entry's `error`
            // (its `holdings` null), never the whole answer's.
            let own = self.network.clone().ok_or("not connected")?;
            let mut earlier = Vec::new();
            for net in self.earlier_networks(&own) {
                let mut entry = json!({
                    "program": net.program.map(|p| b58(&p)),
                    "token_program": net.token_program.map(|p| b58(&p)),
                });
                match self
                    .on_earlier(net, |m| m.holdings_here())
                    .and_then(|read| read)
                {
                    Ok((_, rows)) => entry["holdings"] = json!(rows),
                    Err(error) => {
                        entry["holdings"] = Value::Null;
                        entry["error"] = json!(error);
                    }
                }
                earlier.push(entry);
            }
            if !earlier.is_empty() {
                reply["earlier"] = json!(earlier);
            }
            Ok(ok(reply))
        })
    }

    fn format_holdings(&mut self, holdings: &[names_backend::AccountTokenHolding]) -> Vec<Value> {
        for h in holdings {
            if let Some(name) = &h.name {
                self.token_names.insert(h.definition, name.clone());
            }
        }
        holdings
            .iter()
            .map(|h| {
                let shown = display::amount_of_named(h.balance, &h.definition, h.name.as_deref());
                let listed = display::listed(&h.definition);
                json!({
                    "account": hex::encode(h.account),
                    "account_base58": b58(&h.account),
                    "definition": b58(&h.definition),
                    "definition_hex": hex::encode(h.definition),
                    "name": h.name,
                    // The profile's symbol and decimals for a token it lists (Vest 0.10.3);
                    // otherwise no symbol and 0: the balance is in base units.
                    "symbol": listed.as_ref().map(|t| t.symbol.clone()),
                    "decimals": listed.as_ref().map(|t| t.decimals),
                    "balance": h.balance.to_string(),
                    "balance_display": shown,
                    "total_supply": h.total_supply.map(|s| s.to_string()),
                    "is_ata": h.is_ata,
                    "owner": h.owner.map(hex::encode),
                    "owner_base58": h.owner.map(|o| b58(&o)),
                })
            })
            .collect()
    }

    fn known_token_definitions_for(&self, net: &Network) -> Vec<AccountId> {
        let mut defs: Vec<AccountId> = Vec::new();
        let token_program = net.token_program;
        let tp_b58 = token_program.map(|p| b58(&p));
        for t in &self.settings.added_tokens {
            if t.hidden {
                continue;
            }
            let matches_tp = match &tp_b58 {
                Some(tp) => t.token_program.is_empty() || t.token_program == *tp,
                None => true,
            };
            if !matches_tp {
                continue;
            }
            if let Some(id) = names::parse_address(&t.definition) {
                if id != [0u8; 32] && !defs.contains(&id) {
                    defs.push(id);
                }
            }
        }
        // Include tokens listed in the network profile (e.g. Names on official testnet) and
        // any cached token names for the current deployment so every wallet owner's fixed
        // account is discovered on first open even before any claim or Add-token click.
        if net.earlier_than.is_none() {
            for listed in &net.tokens {
                if listed.definition != [0u8; 32] && !defs.contains(&listed.definition) {
                    defs.push(listed.definition);
                }
            }
            for &id in self.token_names.keys() {
                if id != [0u8; 32] && !defs.contains(&id) {
                    defs.push(id);
                }
            }
        }
        // Also include canonical token definitions seen in discovered schedules for this
        // deployment so unlisted tokens with schedules have all owners' fixed accounts read.
        if let Some(program) = net.program {
            let file = if net.earlier_than.is_some() {
                discover::earlier_state_file(&program)
            } else {
                discover::STATE_FILE.to_string()
            };
            if let Some(state) = discover::ScanState::load_from(&self.dir, &file).filter(|s| {
                s.program == b58(&program)
                    && (net.chain_id.is_empty() || net.chain_id == s.chain_id)
                    && (net.zone_id.is_empty() || net.zone_id == s.zone_id)
            }) {
                for known in state.schedules.values() {
                    if known.native || !known.is_canonical(tp_b58.as_deref()) {
                        continue;
                    }
                    if let Some(sched) = known.decoded() {
                        if sched.token != [0u8; 32] && !defs.contains(&sched.token) {
                            defs.push(sched.token);
                        }
                    }
                }
            }
        }
        defs
    }

    fn holdings_wallet_for(
        &mut self,
        net: &Network,
        accounts: &[WalletAccount],
    ) -> Result<(Option<AccountId>, Vec<Value>), String> {
        let token_program = net.token_program;
        let Some(rpc) = self.rpc_for_net(net)? else {
            return Ok((token_program, Vec::new()));
        };
        let Some(program) = net.program else {
            return Ok((token_program, Vec::new()));
        };
        let mut holdings =
            names_backend::token_holdings_rpc(&rpc, &program, token_program, accounts)?;
        if let (Some(ata_prog), Some(tp)) = (net.ata_program, token_program) {
            let owners: Vec<AccountId> = accounts
                .iter()
                .filter(|a| !a.private)
                .map(|a| a.id)
                .collect();
            let mut defs = self.known_token_definitions_for(net);
            for h in &holdings {
                if h.definition != [0u8; 32] && !defs.contains(&h.definition) {
                    defs.push(h.definition);
                }
            }
            if !owners.is_empty() && !defs.is_empty() {
                if let Ok(atas) =
                    names_backend::ata_holdings_rpc(&rpc, &ata_prog, &tp, &owners, &defs)
                {
                    holdings.extend(atas);
                }
            }
        }
        Ok((token_program, self.format_holdings(&holdings)))
    }

    /// The holdings rows of the shared public accounts under the token program of the
    /// deployment open now (`self.client`), and that token program.
    fn holdings_here(&mut self) -> Result<(Option<AccountId>, Vec<Value>), String> {
        let net_snapshot = self.network.clone();
        let mut defs_snapshot = net_snapshot
            .as_ref()
            .map(|net| self.known_token_definitions_for(net))
            .unwrap_or_default();
        let backend = self.names_backend()?;
        let token_program = backend.token_program();
        let ata_program = backend.ata_program();
        let mut holdings = backend.token_holdings()?;
        for h in &holdings {
            if h.definition != [0u8; 32] && !defs_snapshot.contains(&h.definition) {
                defs_snapshot.push(h.definition);
            }
        }
        if let (Some(ata_prog), Some(tp)) = (ata_program, token_program) {
            let owners: Vec<AccountId> = backend
                .accounts()
                .unwrap_or_default()
                .into_iter()
                .filter(|a| !a.private)
                .map(|a| a.id)
                .collect();
            if !owners.is_empty() && !defs_snapshot.is_empty() {
                if let Ok(atas) = names_backend::ata_holdings_rpc(
                    backend.rpc(),
                    &ata_prog,
                    &tp,
                    &owners,
                    &defs_snapshot,
                ) {
                    holdings.extend(atas);
                }
            }
        }
        Ok((token_program, self.format_holdings(&holdings)))
    }

    /// `Client::list()`: every schedule this module knows, with which roles the wallet holds,
    /// from the network's own Vest program and its earlier deployments. Each row says the
    /// program it lives in (`program`), its token program (`token_program`) and whether that is
    /// an earlier deployment (`earlier`, with the deployment's own id as `number`).
    pub fn list(&mut self) -> String {
        answer(|| {
            let mine: Vec<AccountId> = self.wallet_account_ids()?;
            let on_chain = self.names_mode() || cfg!(feature = "lez");
            let now = self.chain_now()?;
            // A failed clock read is 0: say so, never show every schedule as of 1970.
            if now == 0 && on_chain {
                return Err("could not read the chain's clock".into());
            }
            let mut labels = serde_json::Map::new();
            #[cfg(feature = "lez")]
            if !self.names_mode() && self.wallet_job_running() {
                let own = match &self.network {
                    Some(net) => net.clone(),
                    None => self.effective_network()?,
                };
                if !mine.is_empty() && self.client.is_some() {
                    self.adopt_known_wallet_schedules(&own, discover::STATE_FILE, &mine);
                }
                let (mut rows, mut hidden, mut partial, mut removed) =
                    self.list_here_rpc(&own, discover::STATE_FILE, &mine, now, &mut labels)?;
                for row in rows.iter_mut() {
                    mark_deployment(row, &own, None);
                }
                for (slot, earlier) in self.earlier_networks(&own).into_iter().enumerate() {
                    let earlier_file = earlier
                        .program
                        .map(|p| discover::earlier_state_file(&p))
                        .unwrap_or_default();
                    let (more, more_hidden, more_partial, more_removed) =
                        self.list_here_rpc(&earlier, &earlier_file, &mine, now, &mut labels)?;
                    partial |= more_partial;
                    removed.extend(more_removed);
                    for mut row in more {
                        let local = row["id"].as_u64().unwrap_or(0);
                        row["id"] = json!(earlier_id(slot, local));
                        mark_deployment(&mut row, &earlier, Some(local));
                        rows.push(row);
                    }
                    for mut row in more_hidden {
                        if let Some(local) = row["id"].as_u64() {
                            row["id"] = json!(earlier_id(slot, local));
                            row["number"] = json!(local);
                        }
                        row["earlier"] = json!(true);
                        row["program"] = json!(earlier.program.map(|p| b58(&p)));
                        hidden.push(row);
                    }
                }
                if mine.is_empty() {
                    self.append_readonly_scanned(&own, now, &mut labels, &mut rows);
                }
                return Ok(ok(json!({
                    "time": now,
                    "schedules": rows,
                    "hidden": hidden,
                    "removed": removed,
                    "partial": partial,
                    "names": labels,
                })));
            }
            let _ = self.client()?;
            let own = self.network.clone().ok_or("not connected")?;
            if mine.is_empty() && self.names_mode() {
                self.repair_readonly_id_maps(&own);
            }
            if !mine.is_empty() && !self.wallet_job_running() {
                self.adopt_known_wallet_schedules(&own, discover::STATE_FILE, &mine);
            }
            let (mut rows, mut hidden, mut partial, mut removed) =
                self.list_here(&own, discover::STATE_FILE, &mine, now, &mut labels)?;
            for row in rows.iter_mut() {
                mark_deployment(row, &own, None);
            }
            for (slot, earlier) in self.earlier_networks(&own).into_iter().enumerate() {
                let net = earlier.clone();
                let earlier_file = net.program.map(|p| discover::earlier_state_file(&p));
                let (more, more_hidden, more_partial, more_removed) =
                    self.on_earlier(earlier, |m| {
                        if !mine.is_empty() && !m.wallet_job_running() {
                            if let Some(ref file) = earlier_file {
                                m.adopt_known_wallet_schedules(&net, file, &mine);
                            }
                        }
                        let file_str = earlier_file.as_deref().unwrap_or("");
                        m.list_here(&net, file_str, &mine, now, &mut labels)
                    })??;
                partial |= more_partial;
                removed.extend(more_removed);
                for mut row in more {
                    let local = row["id"].as_u64().unwrap_or(0);
                    row["id"] = json!(earlier_id(slot, local));
                    mark_deployment(&mut row, &net, Some(local));
                    rows.push(row);
                }
                for mut row in more_hidden {
                    if let Some(local) = row["id"].as_u64() {
                        row["id"] = json!(earlier_id(slot, local));
                        row["number"] = json!(local);
                    }
                    row["earlier"] = json!(true);
                    row["program"] = json!(net.program.map(|p| b58(&p)));
                    hidden.push(row);
                }
            }
            if mine.is_empty() {
                self.append_readonly_scanned(&own, now, &mut labels, &mut rows);
            }
            Ok(ok(json!({
                "time": now,
                "schedules": rows,
                "hidden": hidden,
                "removed": removed,
                "partial": partial,
                "names": labels,
            })))
        })
    }

    /// Register canonical wallet-owned schedules already decoded in `file` (`vesting-discover*.json`)
    /// into the active backend's local id map with zero network reads (persisting once), so opening
    /// a wallet with hundreds of schedules never blocks `list()` on hundreds of sequential RPCs.
    fn adopt_known_wallet_schedules(&mut self, dep: &Network, file: &str, mine: &[AccountId]) {
        if mine.is_empty() || file.is_empty() {
            return;
        }
        let Some(program) = dep.program else {
            return;
        };
        let state = discover::ScanState::load_from(&self.dir, file).filter(|s| {
            s.program == b58(&program)
                && (dep.chain_id.is_empty() || dep.chain_id == s.chain_id)
                && (dep.zone_id.is_empty() || dep.zone_id == s.zone_id)
        });
        let Some(state) = state else {
            return;
        };
        let canonical_b58 = dep.token_program.map(|p| b58(&p));
        let mut wanted: Vec<(u8, AccountId)> = Vec::new();
        for (address, known) in &state.schedules {
            if !known.is_canonical(canonical_b58.as_deref()) {
                continue;
            }
            let (Some(account), Some(schedule)) = (discover::parse_b58(address), known.decoded())
            else {
                continue;
            };
            if !involves(&schedule, mine) {
                continue;
            }
            let already_known = self
                .client
                .as_ref()
                .is_some_and(|c| c.backend().knows(&account));
            if already_known {
                continue;
            }
            let priority =
                if mine.contains(&schedule.beneficiary) || mine.contains(&schedule.creator) {
                    0
                } else {
                    1
                };
            wanted.push((priority, account));
        }
        if wanted.is_empty() {
            return;
        }
        wanted.sort_by_key(|(prio, _)| *prio);
        let accounts: Vec<AccountId> = wanted.into_iter().map(|(_, acct)| acct).collect();
        if self.wallet_job_running() {
            if let Some(client) = self.client.as_mut() {
                let _ = client.backend_mut().register_known_accounts(&accounts);
            }
        } else if let Ok(client) = self.client() {
            let _ = client.backend_mut().register_known_accounts(&accounts);
        }
    }

    /// In read-only mode (no wallet accounts connected or unlocked), include canonical schedules
    /// already found on the chain by `discover` so a person without a wallet can browse and open
    /// them without mutating any local id map.
    fn append_readonly_scanned(
        &mut self,
        own: &Network,
        now: u64,
        labels: &mut serde_json::Map<String, Value>,
        rows: &mut Vec<Value>,
    ) {
        let mut seen: std::collections::BTreeSet<String> = rows
            .iter()
            .filter_map(|r| r["address_base58"].as_str().map(str::to_string))
            .collect();
        let mut deployments: Vec<(Network, String, bool)> =
            vec![(own.clone(), discover::STATE_FILE.to_string(), false)];
        for earlier in self.earlier_networks(own) {
            if let Some(program) = earlier.program {
                deployments.push((earlier, discover::earlier_state_file(&program), true));
            }
        }
        for (dep, file, is_earlier) in deployments {
            let state = discover::ScanState::load_from(&self.dir, &file).filter(|s| {
                dep.program.map(|p| b58(&p)) == Some(s.program.clone())
                    && (dep.chain_id.is_empty() || dep.chain_id == s.chain_id)
                    && (dep.zone_id.is_empty() || dep.zone_id == s.zone_id)
            });
            let Some(state) = state else {
                continue;
            };
            let canonical_b58 = dep.token_program.map(|p| b58(&p));
            for (address, known) in &state.schedules {
                if seen.contains(address) || !known.is_canonical(canonical_b58.as_deref()) {
                    continue;
                }
                let (Some(account), Some(schedule)) =
                    (discover::parse_b58(address), known.decoded())
                else {
                    continue;
                };
                for who in [
                    schedule.creator,
                    schedule.beneficiary,
                    schedule.cancel_authority,
                    schedule.milestone_authority,
                ] {
                    if let Some(name) = self.book.label(&who) {
                        labels.insert(hex::encode(who), json!(name));
                    }
                }
                let token_name = self.token_name(&schedule.token, dep.token_program);
                let mut row = wire::schedule_json_named(0, &schedule, now, token_name.as_deref());
                row["id"] = json!(address);
                row["address"] = json!(hex::encode(account));
                row["address_base58"] = json!(address);
                row["chain_id"] = json!(known.effective_chain_id());
                attach_claim_finality_fallback(
                    &mut row,
                    &schedule,
                    known.claimed_seen_block,
                    state.tip,
                );
                row["read_only"] = json!(true);
                row["mine"] = json!({
                    "beneficiary": false,
                    "creator": false,
                    "cancel_authority": false,
                    "milestone_authority": false,
                });
                mark_deployment(&mut row, &dep, None);
                if is_earlier {
                    row["earlier"] = json!(true);
                }
                seen.insert(address.clone());
                rows.push(row);
            }
        }
    }

    fn is_schedule_gone_error(err: &str) -> bool {
        let low = err.to_ascii_lowercase();
        low.contains("not found")
            || low.contains("isn't on the network")
            || low.contains("not a vesting schedule")
            || low.contains("no state for the program")
            || low.contains("does not exist")
    }

    /// Serve a large wallet's schedule list (`entries.len() > LIST_LIVE_THRESHOLD`) from the
    /// saved `ScanState` in 0 RPCs for clean schedules, refreshing only locally-acted (`dirty`)
    /// or scan-missing schedules live within `self.scan_budget` and `MAX_READS_PER_CALL`.
    #[allow(clippy::type_complexity)]
    fn list_from_scan_state(
        &mut self,
        dep: &Network,
        scan_file: &str,
        entries: &[(u64, AccountId)],
    ) -> Option<(
        Vec<(u64, Schedule, Option<AccountId>, Option<u64>)>,
        Vec<Value>,
        bool,
        Vec<String>,
    )> {
        if entries.len() <= discover::LIST_LIVE_THRESHOLD || scan_file.is_empty() {
            return None;
        }
        let program = dep.program?;
        let mut state = discover::ScanState::load_from(&self.dir, scan_file).filter(|s| {
            s.program == b58(&program)
                && (dep.chain_id.is_empty() || dep.chain_id == s.chain_id)
                && (dep.zone_id.is_empty() || dep.zone_id == s.zone_id)
        })?;
        if state.schedules.is_empty() {
            return None;
        }
        let canonical_b58 = dep.token_program.map(|p| b58(&p));
        let deadline = std::time::Instant::now() + self.scan_budget;
        let mut live_reads = 0usize;
        let mut valid = Vec::with_capacity(entries.len());
        let mut hidden = Vec::new();
        let mut partial = false;
        let mut removed = Vec::new();
        let mut state_dirty = false;
        for &(id, addr) in entries {
            let b58_addr = b58(&addr);
            let is_dirty = self.dirty_schedules.contains(&addr);
            let known = state.schedules.get(&b58_addr).cloned();
            if !is_dirty {
                if let Some(ref k) = known {
                    if let Some(sched) = k.decoded() {
                        let effective_cid = k.effective_chain_id();
                        if k.is_canonical(canonical_b58.as_deref()) {
                            valid.push((id, sched, Some(addr), effective_cid));
                        } else {
                            hidden.push(json!({
                                "id": id,
                                "chain_id": effective_cid,
                                "address": hex::encode(addr),
                                "address_base58": b58_addr,
                                "token_program": k.token_program,
                                "reason": names_backend::NON_CANONICAL_TOKEN_MSG,
                            }));
                        }
                        continue;
                    }
                }
            }
            if live_reads < discover::MAX_READS_PER_CALL && std::time::Instant::now() < deadline {
                live_reads += 1;
                match self.schedule(id) {
                    Ok(sched) => {
                        self.dirty_schedules.remove(&addr);
                        let live_chain_id = self
                            .client
                            .as_ref()
                            .and_then(|c| c.backend().schedule_chain_id(id));
                        let chain_id = live_chain_id
                            .or_else(|| known.as_ref().and_then(|k| k.effective_chain_id()));
                        if let Some(entry) = state.schedules.get_mut(&b58_addr) {
                            let prev_claimed = entry.decoded().map(|s| s.claimed);
                            if let Ok(encoded) = borsh::to_vec(&sched) {
                                let encoded_hex = hex::encode(encoded);
                                if entry.schedule != encoded_hex {
                                    entry.schedule = encoded_hex;
                                    if sched.claimed > 0 && prev_claimed != Some(sched.claimed) {
                                        if state.tip > 0 {
                                            entry.claimed_seen_block = Some(state.tip);
                                        }
                                    }
                                    state_dirty = true;
                                }
                            }
                            if !entry.chain_id_checked
                                || (chain_id.is_some() && entry.chain_id != chain_id)
                            {
                                entry.chain_id = chain_id;
                                entry.chain_id_checked = true;
                                state_dirty = true;
                            }
                        }
                        valid.push((id, sched, Some(addr), chain_id));
                        continue;
                    }
                    Err(e) if Self::is_schedule_gone_error(&e) => {
                        self.dirty_schedules.remove(&addr);
                        if state.schedules.remove(&b58_addr).is_some() {
                            state_dirty = true;
                        }
                        removed.push(b58_addr);
                        continue;
                    }
                    Err(_) => {}
                }
            }
            // Fallback to ScanState snapshot if live refresh ran out of budget or failed.
            if let Some(k) = known {
                if let Some(sched) = k.decoded() {
                    if k.is_canonical(canonical_b58.as_deref()) {
                        valid.push((id, sched, Some(addr), k.effective_chain_id()));
                    }
                }
            } else {
                partial = true;
            }
        }
        if state_dirty {
            let _ = state.save_to(&self.dir, scan_file);
        }
        Some((valid, hidden, partial, removed))
    }

    /// The rows of the deployment open now (`self.client`), at `now`:
    /// `(schedules, hidden, partial, removed)`.
    #[allow(clippy::type_complexity)]
    fn list_here(
        &mut self,
        dep: &Network,
        scan_file: &str,
        mine: &[AccountId],
        now: u64,
        labels: &mut serde_json::Map<String, Value>,
    ) -> Result<(Vec<Value>, Vec<Value>, bool, Vec<String>), String> {
        let entries = self.client()?.backend().id_map_entries();
        let (schedules, hidden, partial, removed): (
            Vec<(u64, Schedule, Option<AccountId>, Option<u64>)>,
            Vec<Value>,
            bool,
            Vec<String>,
        ) = if let Some(fast) = self.list_from_scan_state(dep, scan_file, &entries) {
            fast
        } else {
            let client = self.client()?;
            let (valid, skipped) = match client.backend() {
                AppBackend::Names(backend) => backend.list_checked(),
                #[cfg(feature = "lez")]
                AppBackend::Wallet(backend) => {
                    let (valid, skipped) = backend.list_checked();
                    let valid = valid
                        .into_iter()
                        .map(|(id, state, _)| {
                            let address = backend.schedule_address(id);
                            let chain_id = backend.schedule_chain_id(id);
                            (id, state, address, chain_id)
                        })
                        .collect();
                    let skipped = skipped
                        .into_iter()
                        .map(|(id, addr, reason)| {
                            json!({
                                "id": id,
                                "address": hex::encode(addr),
                                "address_base58": b58(&addr),
                                "reason": reason,
                            })
                        })
                        .collect();
                    (valid, skipped)
                }
                #[cfg(not(feature = "lez"))]
                AppBackend::Wallet(_) => (
                    client
                        .list()
                        .into_iter()
                        .map(|(id, state)| {
                            let address = client.backend().schedule_address(id);
                            let chain_id = client.backend().schedule_chain_id(id);
                            (id, state, address, chain_id)
                        })
                        .collect(),
                    Vec::new(),
                ),
            };
            (valid, skipped, false, Vec::new())
        };
        let mut scan_state = if !scan_file.is_empty() {
            dep.program.and_then(|program| {
                discover::ScanState::load_from(&self.dir, scan_file).filter(|s| {
                    s.program == b58(&program)
                        && (dep.chain_id.is_empty() || dep.chain_id == s.chain_id)
                        && (dep.zone_id.is_empty() || dep.zone_id == s.zone_id)
                })
            })
        } else {
            None
        };
        let mut scan_dirty = false;
        let scan_tip = scan_state.as_ref().map_or(0, |s| s.tip);
        let mut rows: Vec<Value> = Vec::with_capacity(schedules.len());
        for (id, state, address, chain_id) in &schedules {
            for account in [
                state.creator,
                state.beneficiary,
                state.cancel_authority,
                state.milestone_authority,
            ] {
                if let Some(name) = self.book.label(&account) {
                    labels.insert(hex::encode(account), json!(name));
                }
            }
            let addr_b58 = address.as_ref().map(b58);
            let mut effective_chain_id = *chain_id;
            let mut claimed_seen_block: Option<u64> = None;
            if let (Some(ref mut sstate), Some(ref b58_addr)) = (&mut scan_state, &addr_b58) {
                if let Some(known) = sstate.schedules.get_mut(b58_addr) {
                    if effective_chain_id.is_none() {
                        effective_chain_id = known.effective_chain_id();
                    } else if !known.chain_id_checked || known.chain_id != effective_chain_id {
                        known.chain_id = effective_chain_id;
                        known.chain_id_checked = true;
                        scan_dirty = true;
                    }
                    let prev_claimed = known.decoded().map(|s| s.claimed);
                    if state.claimed > 0 && prev_claimed != Some(state.claimed) {
                        if let Ok(encoded) = borsh::to_vec(state) {
                            known.schedule = hex::encode(encoded);
                        }
                        if sstate.tip > 0 {
                            known.claimed_seen_block = Some(sstate.tip);
                        }
                        scan_dirty = true;
                    }
                    claimed_seen_block = known.claimed_seen_block;
                }
            }
            let token_name = self.token_name(&state.token, None);
            let mut row = wire::schedule_json_named(*id, state, now, token_name.as_deref());
            row["address"] = json!(address.map(hex::encode));
            row["address_base58"] = json!(addr_b58);
            row["chain_id"] = json!(effective_chain_id);
            attach_claim_finality_fallback(&mut row, state, claimed_seen_block, scan_tip);
            row["mine"] = json!({
                "beneficiary": mine.contains(&state.beneficiary),
                "creator": mine.contains(&state.creator),
                "cancel_authority": mine.contains(&state.cancel_authority),
                "milestone_authority": mine.contains(&state.milestone_authority),
            });
            rows.push(row);
        }
        if scan_dirty {
            if let Some(ref sstate) = scan_state {
                let _ = sstate.save_to(&self.dir, scan_file);
            }
        }
        Ok((rows, hidden, partial, removed))
    }

    /// Read schedules from the chain directly via RPC without opening the wallet folder.
    /// Used under `lez` while a background wallet job owns `storage.json`.
    #[cfg(feature = "lez")]
    #[allow(clippy::type_complexity)]
    fn list_here_rpc(
        &mut self,
        net: &Network,
        scan_file: &str,
        mine: &[AccountId],
        now: u64,
        labels: &mut serde_json::Map<String, Value>,
    ) -> Result<(Vec<Value>, Vec<Value>, bool, Vec<String>), String> {
        let Some(program) = net.program else {
            return Ok((Vec::new(), Vec::new(), false, Vec::new()));
        };
        let map_path = self.id_map_path("lez", net, &program);
        let entries = names_backend::load_id_map_entries(&map_path);
        let (schedules, hidden, partial, removed) =
            if let Some(fast) = self.list_from_scan_state(net, scan_file, &entries) {
                fast
            } else {
                let Some(rpc) = self.rpc_for_net(net)? else {
                    return Ok((Vec::new(), Vec::new(), false, Vec::new()));
                };
                let (valid, skipped) =
                    names_backend::list_checked_rpc(&rpc, &program, net.token_program, &map_path);
                (valid, skipped, false, Vec::new())
            };
        let scan_state = if !scan_file.is_empty() {
            discover::ScanState::load_from(&self.dir, scan_file).filter(|s| {
                s.program == b58(&program)
                    && (net.chain_id.is_empty() || net.chain_id == s.chain_id)
                    && (net.zone_id.is_empty() || net.zone_id == s.zone_id)
            })
        } else {
            None
        };
        let scan_tip = scan_state.as_ref().map_or(0, |s| s.tip);
        let mut rows: Vec<Value> = Vec::with_capacity(schedules.len());
        for (id, state, address, chain_id) in &schedules {
            for account in [
                state.creator,
                state.beneficiary,
                state.cancel_authority,
                state.milestone_authority,
            ] {
                if let Some(name) = self.book.label(&account) {
                    labels.insert(hex::encode(account), json!(name));
                }
            }
            let addr_b58 = address.as_ref().map(b58);
            let known = scan_state
                .as_ref()
                .and_then(|s| addr_b58.as_ref().and_then(|a| s.schedules.get(a)));
            let effective_chain_id =
                (*chain_id).or_else(|| known.and_then(|k| k.effective_chain_id()));
            let claimed_seen_block = known.and_then(|k| k.claimed_seen_block);
            let token_name = self.token_name(&state.token, net.token_program);
            let mut row = wire::schedule_json_named(*id, state, now, token_name.as_deref());
            row["address"] = json!(address.map(hex::encode));
            row["address_base58"] = json!(addr_b58);
            row["chain_id"] = json!(effective_chain_id);
            attach_claim_finality_fallback(&mut row, state, claimed_seen_block, scan_tip);
            row["mine"] = json!({
                "beneficiary": mine.contains(&state.beneficiary),
                "creator": mine.contains(&state.creator),
                "cancel_authority": mine.contains(&state.cancel_authority),
                "milestone_authority": mine.contains(&state.milestone_authority),
            });
            rows.push(row);
        }
        Ok((rows, hidden, partial, removed))
    }

    /// `Client::now()`: the time all display maths use (the chain's clock on LEZ).
    pub fn now(&mut self) -> String {
        answer(|| {
            let now = self.chain_now()?;
            if now == 0 {
                return Err("could not read the chain's clock".into());
            }
            Ok(ok(json!({ "time": now })))
        })
    }

    /// Parse `pre_claim_summary`'s second parameter: either a bare target string (`""`,
    /// `"Public/<acct>"`, `"Private/<acct>"`) with `simulate = true`, or a JSON object
    /// `{"target": "...", "simulate": false}` (also accepting `"to"` as alias for `"target"`).
    fn parse_pre_claim_target(input: &str) -> Result<(String, bool), String> {
        let trimmed = input.trim();
        if trimmed.starts_with('{') {
            let val: Value =
                serde_json::from_str(trimmed).map_err(|e| format!("invalid JSON: {e}"))?;
            let target = val
                .get("target")
                .or_else(|| val.get("to"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let simulate = val.get("simulate").and_then(Value::as_bool).unwrap_or(true);
            return Ok((target, simulate));
        }
        Ok((trimmed.to_string(), true))
    }

    /// `Client::pre_claim_summary`: claimable now, the simulated fee of the claim the
    /// beneficiary would send, and whether its payer can pay it. `private_target` empty or
    /// `"Public/<payer>"`: a public claim (with an explicit paying account when given), or a JSON
    /// object `{"target": "...", "simulate": false}` for the fast chain-read summary before the
    /// dry run answers.
    pub fn pre_claim_summary(&mut self, id: u64, private_target: &str) -> String {
        self.routed(id, |m, id| m.pre_claim_summary_here(id, private_target))
    }

    fn pre_claim_summary_here(&mut self, id: u64, private_target: &str) -> String {
        answer(|| {
            let (target_str, simulate) = Self::parse_pre_claim_target(private_target)?;
            let state = self.schedule(id)?;
            let trimmed = target_str.trim();
            let (dest_id, public_dest) = if trimmed.is_empty() {
                (None, None)
            } else if trimmed.starts_with("Public/") {
                (None, Some(self.resolve(trimmed)?.0))
            } else {
                (Some(self.resolve(trimmed)?.0), None)
            };
            let (summary, resolved_dest, dest_is_ata) =
                self.summary_for_state_with_dest(id, &state, trimmed, simulate)?;
            let token_name = self.token_name(&state.token, None);
            let claimable_display =
                display::amount_of_named(summary.claimable, &state.token, token_name.as_deref());
            let fee = summary.fee.as_ref();
            let amount = |value: Option<u128>| value.map(|v| v.to_string());
            let shown = |value: Option<u128>| value.map(display::amount);
            let short_by =
                fee.and_then(|f| f.available.map(|have| f.needed().saturating_sub(have)));
            let is_private = summary.destination_kind == AccountKind::Private;
            let dest_label = match (is_private, dest_id, public_dest) {
                (true, Some(target), _) => format!("Private/{}", b58(&target)),
                (true, None, _) => "your private account".to_string(),
                (false, _, Some(dest)) => format!("Public/{}", b58(&dest)),
                (false, _, None) => format!("Public/{}", b58(&resolved_dest)),
            };
            let disclosure = is_private.then(|| {
                let beneficiary_label = self.book.display(&state.beneficiary);
                vesting_sdk::words::privacy_disclosure(
                    &claimable_display,
                    &beneficiary_label,
                    id,
                    &dest_label,
                )
            });
            Ok(ok(json!({ "summary": {
                "schedule": summary.schedule,
                "claimable": summary.claimable.to_string(),
                "claimable_display": claimable_display,
                "is_token": state.token != [0u8; 32],
                "token_name": token_name,
                "beneficiary": hex::encode(state.beneficiary),
                "beneficiary_base58": b58(&state.beneficiary),
                "destination": dest_label,
                "destination_is_ata": !is_private && dest_is_ata,
                "estimated_fee": summary.estimated_fee.to_string(),
                "estimated_fee_display": display::amount(summary.estimated_fee),
                "fee_simulated": fee.is_some(),
                "fee_pending": !simulate && summary.claimable > 0,
                "fee_payer": fee.map(|f| match f.payer {
                    FeePayer::Caller => "caller",
                    FeePayer::ClaimTarget => "claim_target",
                }),
                "fee_reserve": amount(fee.map(|f| f.reserve)),
                "fee_reserve_display": shown(fee.map(|f| f.reserve)),
                "fee_needed": amount(fee.map(|f| f.needed())),
                "fee_needed_display": shown(fee.map(|f| f.needed())),
                "fee_available": amount(fee.and_then(|f| f.available)),
                "fee_available_display": shown(fee.and_then(|f| f.available)),
                "short_by": amount(short_by),
                "short_by_display": shown(short_by),
                "fee_covered": summary.fee_covered,
                "fee_lines": vesting_sdk::words::fee_lines(&summary),
                "revert_reason": fee.and_then(|f| f.revert_reason.clone()),
                "next_unlock": summary.next_unlock,
                "destination_kind": if is_private { "private" } else { "public" },
                "disclosure": disclosure,
            }})))
        })
    }

    fn summary_for_state_with_dest(
        &mut self,
        id: u64,
        state: &Schedule,
        private_target: &str,
        simulate: bool,
    ) -> Result<(PreClaimSummary, AccountId, bool), String> {
        let trimmed = private_target.trim();
        let (caller, destination, resolved_dest, dest_is_ata) = if trimmed.is_empty() {
            let (dest, is_ata) = if state.token != [0u8; 32] {
                let fast_resolved = if cfg!(feature = "lez")
                    && !self.names_mode()
                    && !self.last_accounts.is_empty()
                {
                    let net = match &self.network {
                        Some(net) => Some(net.clone()),
                        None => self.effective_network().ok(),
                    };
                    match net {
                        Some(ref n) if n.token_program.is_some() && n.ata_program.is_some() => {
                            let tp = n.token_program.unwrap();
                            let accounts = self.last_accounts.clone();
                            self.resolve_token_account_with_accounts(
                                &state.beneficiary,
                                &state.token,
                                &tp,
                                n.ata_program.as_ref(),
                                &accounts,
                            )
                            .ok()
                            .map(|(acct, exists, is_ata, _)| {
                                if exists {
                                    (acct, is_ata)
                                } else {
                                    (state.beneficiary, false)
                                }
                            })
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                match fast_resolved {
                    Some(pair) => pair,
                    None => self
                        .client()?
                        .token_account_for(state.beneficiary, state.token)
                        .ok()
                        .flatten()
                        .filter(|ta| ta.exists)
                        .map_or((state.beneficiary, false), |ta| (ta.account, ta.is_ata)),
                }
            } else {
                (state.beneficiary, false)
            };
            (state.beneficiary, AccountRef::public(dest), dest, is_ata)
        } else if trimmed.starts_with("Public/") {
            let (acct, _) = self.resolve(trimmed)?;
            if self.names_mode() {
                (
                    acct,
                    AccountRef::public(state.beneficiary),
                    state.beneficiary,
                    false,
                )
            } else {
                let is_ata = state.token != [0u8; 32]
                    && self
                        .network
                        .as_ref()
                        .and_then(|n| Some((n.ata_program?, n.token_program?)))
                        .is_some_and(|(ata_prog, tp)| {
                            let (ata, _) = vesting_sdk::lez::derive_token_account(
                                ata_prog,
                                tp,
                                state.beneficiary,
                                state.token,
                            );
                            ata == acct
                        });
                (state.beneficiary, AccountRef::public(acct), acct, is_ata)
            }
        } else {
            let (target, _) = self.resolve(trimmed)?;
            (
                state.beneficiary,
                AccountRef::private(target),
                target,
                false,
            )
        };
        if !simulate {
            let now = self.client()?.try_now().map_err(|e| e.message())?;
            let claimable_now = state.claimable_at(now);
            let summary = PreClaimSummary {
                schedule: id,
                claimable: claimable_now,
                estimated_fee: 0,
                fee: None,
                fee_covered: None,
                next_unlock: vesting_core::next_unlock(state, now),
                destination_kind: destination.kind,
            };
            return Ok((summary, resolved_dest, dest_is_ata));
        }
        let summary = self
            .client()?
            .pre_claim_summary(id, caller, destination)
            .map_err(|e| e.message())?;
        Ok((summary, resolved_dest, dest_is_ata))
    }

    /// `Client::create`. Input: one schedule (`creator`, `beneficiary`, `token` ("LEZ" or a
    /// token definition), `total`, `kind`, flags, authorities); accounts may be names.
    pub fn create(&mut self, input: &str) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.forget_reads();
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        answer(|| {
            self.refuse_create_on_earlier()?;
            let mut row: Value =
                serde_json::from_str(input).map_err(|e| format!("invalid JSON: {e}"))?;
            let mut resolved = Vec::new();
            self.resolve_fields(&mut row, &mut resolved)?;
            let params = wire::create_params(&row)?;
            let sponsor = wire::sponsor(&row)?;
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            let sponsor_for_call = sponsor
                .map(|sp| (sp.deposit, sp.per_claim))
                .or_else(|| self.default_sponsor());
            self.set_wallet_sponsor(sponsor_for_call);
            let created = self.client()?.create(params);
            self.set_wallet_sponsor(None);
            match created {
                Ok((id, state, _)) => {
                    let now = self.client()?.now();
                    let address = self.client()?.backend().schedule_address(id);
                    let chain_id = self.client()?.backend().schedule_chain_id(id).or(Some(id));
                    let token_name = self.token_name(&state.token, None);
                    let mut sched_row =
                        wire::schedule_json_named(id, &state, now, token_name.as_deref());
                    sched_row["chain_id"] = json!(chain_id);
                    Ok(ok(json!({
                        "id": id,
                        "chain_id": chain_id,
                        "schedule": sched_row,
                        "schedule_address": address.as_ref().map(b58),
                        "schedule_address_hex": address.map(hex::encode),
                        "token_name": token_name,
                        "resolved": resolved,
                        "tx": self.tx(),
                    })))
                }
                Err(error) => Ok(sdk_fail(error)),
            }
        })
    }

    /// `Client::create_batch`: a JSON array of schedules (one creator), one transaction.
    pub fn create_batch(&mut self, input: &str) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.forget_reads();
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        answer(|| {
            self.refuse_create_on_earlier()?;
            let value: Value =
                serde_json::from_str(input).map_err(|e| format!("invalid JSON: {e}"))?;
            let batch_sponsor = if value.is_object() {
                wire::sponsor(&value)?
            } else {
                None
            };
            let rows = value
                .as_array()
                .or_else(|| value.get("params").and_then(Value::as_array))
                .ok_or("the batch must be a JSON array of schedules")?
                .clone();
            let mut resolved = Vec::new();
            let mut params = Vec::new();
            let mut row_sponsor = batch_sponsor;
            for (index, mut row) in rows.into_iter().enumerate() {
                self.resolve_fields(&mut row, &mut resolved)
                    .map_err(|e| format!("row {}: {e}", index + 1))?;
                if let Some(sp) =
                    wire::sponsor(&row).map_err(|e| format!("row {}: {e}", index + 1))?
                {
                    if let Some(existing) = row_sponsor {
                        if existing != sp {
                            return Err(format!(
                                "row {}: a batch has one fee sponsorship across all rows",
                                index + 1
                            ));
                        }
                    } else {
                        row_sponsor = Some(sp);
                    }
                }
                params.push(
                    wire::create_params(&row).map_err(|e| format!("row {}: {e}", index + 1))?,
                );
            }
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            let sponsor_for_call = row_sponsor
                .map(|sp| (sp.deposit, sp.per_claim))
                .or_else(|| self.default_sponsor());
            self.set_wallet_sponsor(sponsor_for_call);
            let created = self.client()?.create_batch(params);
            self.set_wallet_sponsor(None);
            match created {
                Ok(created) => {
                    let ids: Vec<u64> = created.iter().map(|(id, _, _)| *id).collect();
                    Ok(ok(
                        json!({ "ids": ids, "resolved": resolved, "tx": self.tx() }),
                    ))
                }
                Err(error) => Ok(sdk_fail(error)),
            }
        })
    }

    fn claimed(&self, next: &Schedule, amount: u128) -> String {
        let now = if cfg!(feature = "lez") {
            self.last_chain_now.unwrap_or_else(now_epoch_ms)
        } else {
            self.client.as_ref().map_or_else(now_epoch_ms, |c| c.now())
        };
        let token_name = self.token_names.get(&next.token).map(String::as_str);
        let claimable = next.claimable_at(now);
        let locked = next.total.saturating_sub(next.vested_at(now));
        ok(json!({
            "amount": amount.to_string(),
            "amount_display": display::amount_of_named(amount, &next.token, token_name),
            "claimed_total": next.claimed.to_string(),
            "claimed_total_display": display::amount_of_named(next.claimed, &next.token, token_name),
            "claimable": claimable.to_string(),
            "claimable_display": display::amount_of_named(claimable, &next.token, token_name),
            "locked": locked.to_string(),
            "locked_display": display::amount_of_named(locked, &next.token, token_name),
            "status": discover::status(next, now),
            "tx": self.tx(),
        }))
    }

    /// `Client::claim_public`, by the schedule's beneficiary.
    pub fn claim_public(&mut self, id: u64) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.routed(id, |m, id| m.claim_public_here(id, None))
    }

    /// `Client::claim_public_to`, by the schedule's beneficiary, paying a specific public account
    /// (e.g., the receiver's dedicated account for a token).
    pub fn claim_public_to(&mut self, id: u64, to: &str) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        let to_owned = to.trim().to_string();
        if to_owned.is_empty() {
            return self.claim_public(id);
        }
        self.routed(id, |m, id| m.claim_public_here(id, Some(&to_owned)))
    }

    fn claim_public_here(&mut self, id: u64, to: Option<&str>) -> String {
        self.forget_reads();
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        answer(|| {
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            let caller = self.schedule(id)?.beneficiary;
            let result = match to {
                Some(dest_text) => {
                    if dest_text.starts_with("Private/") {
                        return Err(
                            "that is a private account: claim privately to it instead".into()
                        );
                    }
                    let (dest, _) = self.resolve(dest_text)?;
                    self.client()?.claim_public_to(id, caller, dest)
                }
                None => self.client()?.claim_public(id, caller),
            };
            match result {
                Ok((next, amount, _)) => {
                    self.mark_schedule_dirty(id);
                    Ok(self.claimed(&next, amount))
                }
                Err(error) => Ok(sdk_fail(error)),
            }
        })
    }

    /// `Client::claim_private` to `target`, by the schedule's beneficiary. The target's kind
    /// comes from the wallet (a private account it holds), never from the view, and the claim's
    /// fee is simulated first: a claim whose private destination couldn't pay is not sent.
    pub fn claim_private(&mut self, id: u64, target: &str) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.routed(id, |m, id| m.claim_private_here(id, target))
    }

    fn claim_private_here(&mut self, id: u64, target: &str) -> String {
        self.forget_reads();
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        answer(|| {
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            let caller = self.schedule(id)?.beneficiary;
            let (target, _) = self.resolve(target.trim())?;
            let held_private = self
                .wallet_accounts()?
                .iter()
                .any(|a| a.private && a.id == target);
            let destination = AccountRef {
                id: target,
                kind: if held_private {
                    AccountKind::Private
                } else {
                    AccountKind::Public
                },
            };
            if held_private {
                let summary = self
                    .client()?
                    .pre_claim_summary(id, caller, destination)
                    .map_err(|e| e.message())?;
                if summary.fee.is_some() && summary.fee_covered != Some(true) {
                    return Err(format!(
                        "The fee payer could not pay the claim's fee ({}); nothing was sent.",
                        display::amount(summary.estimated_fee)
                    ));
                }
            }
            match self.client()?.claim_private(id, caller, destination) {
                Ok((next, amount, _)) => {
                    self.mark_schedule_dirty(id);
                    Ok(self.claimed(&next, amount))
                }
                Err(error) => Ok(sdk_fail(error)),
            }
        })
    }

    /// Start a private claim in the background (wallet-folder mode) and return a job id at once
    /// so proving (5-10 minutes) never blocks the module's call queue. Poll with
    /// [`Self::claim_private_status`]. Reuses [`Self::claim_private`]'s body verbatim.
    pub fn claim_private_start(&mut self, id: u64, target: &str) -> String {
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        // Keep blocking a second claim on the same schedule while a detached claim is waiting.
        let detached_pc = self.private_claim_jobs.iter().find_map(|(k, job)| {
            if !job.detached || job.schedule_id != id {
                return None;
            }
            job.state.lock().ok().and_then(|s| match &*s {
                PrivateClaimState::Running {
                    tx_hash,
                    signer,
                    nonce,
                    ..
                } => Some((k.clone(), tx_hash.clone(), signer.clone(), *nonce)),
                _ => None,
            })
        });
        if let Some((pending_job, pending_tx, det_signer, det_nonce)) = detached_pc {
            if !self.is_detached_nonce_used(det_signer.as_deref(), det_nonce) {
                let mut reply = json!({
                    "ok": false,
                    "detached_blocked": true,
                    "sending": true,
                    "pending_job": pending_job,
                    "pending_kind": "claim_private",
                    "error": "This action already has a transaction waiting on the network. Vest won't send a second copy until that transaction lands or its nonce is used.",
                });
                if let Some(tx) = pending_tx {
                    reply["pending_tx_hash"] = json!(tx);
                }
                return reply.to_string();
            }
        }
        answer(|| {
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            let trimmed = target.trim();
            if trimmed.is_empty() {
                return Err("Choose a private account to receive this claim.".into());
            }
            let (target_id, _) = self.resolve(trimmed)?;
            let target_hex = hex::encode(target_id);
            let _ = self.wallet_accounts();
            self.private_claim_seq += 1;
            let job_id = format!("pc-{}", self.private_claim_seq);
            let started_ms = now_epoch_ms();
            let state = std::sync::Arc::new(std::sync::Mutex::new(PrivateClaimState::Running {
                tx_hash: None,
                signer: None,
                nonce: None,
                submitted_at: None,
                included_block: None,
                confirmations: None,
                reorged_from: None,
                needs_chain_refresh: false,
            }));
            self.private_claim_jobs.insert(
                job_id.clone(),
                PrivateClaimJob {
                    schedule_id: id,
                    started_ms,
                    state: std::sync::Arc::clone(&state),
                    refreshed_parent: false,
                    detached: false,
                    detached_delivered: false,
                },
            );
            let dir = self.dir.clone();
            let settings = self.settings.clone();
            let password = self.password.clone();
            #[cfg(not(feature = "lez"))]
            let expected_wallet_password = self.expected_wallet_password.clone();
            let guard = self.guard.clone();
            let guard_local = self.guard_local;
            let caching = self.caching;
            let token_names = self.token_names.clone();
            let worker_last_accounts = self.last_accounts.clone();
            let progress = std::sync::Arc::clone(&state);
            let job_id_for_worker = job_id.clone();
            let job_id_for_cleanup = job_id.clone();
            let wallet_dir_for_worker = self.settings.wallet_dir.clone();
            let rpc_for_worker = self
                .network
                .as_ref()
                .map(|n| n.rpc.clone())
                .unwrap_or_default();
            let rpc_for_finality = self
                .guard
                .as_ref()
                .map(|g| g.url().to_string())
                .unwrap_or_else(|| rpc_for_worker.clone());
            #[cfg(test)]
            let finality_poll_ms = self.finality_poll_ms;
            #[cfg(not(test))]
            let finality_poll_ms: Option<u64> = None;
            let dir_for_cleanup = dir.clone();
            std::thread::spawn(move || {
                let template_for_finality = pending_send::PendingSend {
                    job_id: job_id_for_worker.clone(),
                    kind: "claim_private".into(),
                    wallet_dir: wallet_dir_for_worker.clone(),
                    network_rpc: rpc_for_worker.clone(),
                    schedule_id: Some(id),
                    action_key: format!("claim_private:{id}:{target_hex}"),
                    to: Some(target_hex.clone()),
                    ..Default::default()
                };
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                    let mut worker = Module::new(&dir);
                    worker.is_worker = true;
                    let has_disk_settings = dir.join("settings.json").exists();
                    let disk_added_tokens = worker.settings.added_tokens;
                    #[cfg(not(feature = "lez"))]
                    let disk_accounts = worker.settings.accounts;
                    worker.settings = settings;
                    if has_disk_settings {
                        worker.settings.added_tokens = disk_added_tokens;
                        #[cfg(not(feature = "lez"))]
                        if !disk_accounts.is_empty() {
                            worker.settings.accounts = disk_accounts;
                        }
                    }
                    worker.password = password;
                    #[cfg(not(feature = "lez"))]
                    {
                        worker.expected_wallet_password = expected_wallet_password;
                    }
                    worker.guard = guard;
                    worker.guard_local = guard_local;
                    worker.caching = caching;
                    worker.token_names = token_names;
                    worker.last_accounts = worker_last_accounts;
                    let template = pending_send::PendingSend {
                        job_id: job_id_for_worker,
                        kind: "claim_private".into(),
                        wallet_dir: wallet_dir_for_worker,
                        network_rpc: rpc_for_worker,
                        schedule_id: Some(id),
                        action_key: format!("claim_private:{id}:{target_hex}"),
                        to: Some(target_hex.clone()),
                        ..Default::default()
                    };
                    worker.attach_private_claim_hooks(template, progress);
                    worker.claim_private(id, &target_hex)
                }));
                let submitted_hash = state.lock().ok().and_then(|s| match &*s {
                    PrivateClaimState::Running { tx_hash, .. } => tx_hash.clone(),
                    _ => None,
                });
                let next = match outcome {
                    Ok(raw) => {
                        let mut parsed: Value = serde_json::from_str(&raw).unwrap_or_else(|_| {
                            json!({ "ok": false, "error": "The private claim returned an unreadable reply." })
                        });
                        if parsed.get("ok").and_then(Value::as_bool) == Some(true) {
                            let tx_hash_opt = parsed
                                .get("tx")
                                .and_then(|t| t.get("hash"))
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .or(submitted_hash.clone());
                            let initial_block = parsed
                                .get("tx")
                                .and_then(|t| t.get("block"))
                                .and_then(Value::as_u64);
                            let should_wait_finality =
                                tx_hash_opt.as_deref().is_some_and(|h| !h.trim().is_empty())
                                    && initial_block.is_some()
                                    && !rpc_for_finality.trim().is_empty()
                                    && (cfg!(feature = "lez") || finality_poll_ms.is_some());
                            if should_wait_finality {
                                let hash = tx_hash_opt.clone().unwrap();
                                let init_blk = initial_block.unwrap();
                                let mut rec = template_for_finality;
                                rec.tx_hash = hash.clone();
                                rec.included_block = Some(init_blk);
                                let _ = pending_send::upsert(&dir_for_cleanup, rec);
                                if let Ok(mut slot) = state.lock() {
                                    if let PrivateClaimState::Running {
                                        tx_hash,
                                        included_block,
                                        confirmations,
                                        reorged_from,
                                        needs_chain_refresh,
                                        ..
                                    } = &mut *slot
                                    {
                                        *tx_hash = Some(hash.clone());
                                        *included_block = Some(init_blk);
                                        *confirmations = Some(0);
                                        *reorged_from = None;
                                        *needs_chain_refresh = true;
                                    }
                                }
                                let finalized: Result<vesting_sdk::lez::FinalizedTx, ()> =
                                    vesting_sdk::lez::poll_for_tx_finality(
                                        vesting_sdk::lez::TX_FINALITY_DEPTH,
                                        || Ok(Self::check_tx_on_chain(&rpc_for_finality, &hash)),
                                        |obs| match obs {
                                            vesting_sdk::lez::TxChainObservation::Pending => {
                                                let _ = pending_send::set_included_block(
                                                    &dir_for_cleanup,
                                                    &job_id_for_cleanup,
                                                    Some(hash.as_str()),
                                                    None,
                                                );
                                                if let Ok(mut slot) = state.lock() {
                                                    if let PrivateClaimState::Running {
                                                        included_block,
                                                        confirmations,
                                                        reorged_from,
                                                        needs_chain_refresh,
                                                        ..
                                                    } = &mut *slot
                                                    {
                                                        if let Some(prev) = *included_block {
                                                            eprintln!(
                                                                "vesting: private claim tx {} no longer in a block (block {} was un-done); waiting for re-inclusion",
                                                                hash, prev
                                                            );
                                                            *reorged_from = Some(prev);
                                                        }
                                                        *included_block = None;
                                                        *confirmations = None;
                                                        *needs_chain_refresh = true;
                                                    }
                                                }
                                            }
                                            vesting_sdk::lez::TxChainObservation::Included {
                                                block,
                                                confirmations: conf,
                                                ..
                                            } => {
                                                let _ = pending_send::set_included_block(
                                                    &dir_for_cleanup,
                                                    &job_id_for_cleanup,
                                                    Some(hash.as_str()),
                                                    Some(*block),
                                                );
                                                if let Ok(mut slot) = state.lock() {
                                                    if let PrivateClaimState::Running {
                                                        included_block,
                                                        confirmations,
                                                        reorged_from,
                                                        needs_chain_refresh,
                                                        ..
                                                    } = &mut *slot
                                                    {
                                                        if *included_block != Some(*block) {
                                                            *needs_chain_refresh = true;
                                                        }
                                                        *included_block = Some(*block);
                                                        *confirmations = Some(*conf);
                                                        *reorged_from = None;
                                                    }
                                                }
                                            }
                                        },
                                        |secs| {
                                            let dur = match finality_poll_ms {
                                                Some(ms) => std::time::Duration::from_millis(ms),
                                                None => std::time::Duration::from_secs(secs),
                                            };
                                            std::thread::sleep(dur);
                                        },
                                    );
                                let _ = pending_send::remove_by_job_or_hash(
                                    &dir_for_cleanup,
                                    &job_id_for_cleanup,
                                    Some(hash.as_str()),
                                );
                                match finalized {
                                    Ok(fin) if fin.reverted == Some(true) => {
                                        PrivateClaimState::Failed {
                                            error: format!(
                                                "Transaction {} was included in block {} but reverted.",
                                                short_code(&hash),
                                                fin.block
                                            ),
                                            code: None,
                                            detail: None,
                                        }
                                    }
                                    Ok(fin) => {
                                        if let Some(tx_obj) =
                                            parsed.get_mut("tx").and_then(Value::as_object_mut)
                                        {
                                            tx_obj.insert("block".into(), json!(fin.block));
                                            if fin.block != init_blk {
                                                tx_obj.remove("fee_charged");
                                                tx_obj.remove("fee_charged_display");
                                            }
                                        }
                                        PrivateClaimState::Done(parsed)
                                    }
                                    Err(()) => PrivateClaimState::Failed {
                                        error: "Checking the pending transaction stopped unexpectedly."
                                            .to_string(),
                                        code: None,
                                        detail: None,
                                    },
                                }
                            } else {
                                let _ = pending_send::remove_by_job_or_hash(
                                    &dir_for_cleanup,
                                    &job_id_for_cleanup,
                                    submitted_hash.as_deref(),
                                );
                                PrivateClaimState::Done(parsed)
                            }
                        } else {
                            let _ = pending_send::remove_by_job_or_hash(
                                &dir_for_cleanup,
                                &job_id_for_cleanup,
                                submitted_hash.as_deref(),
                            );
                            PrivateClaimState::Failed {
                                error: parsed
                                    .get("error")
                                    .and_then(Value::as_str)
                                    .unwrap_or("The private claim failed.")
                                    .to_string(),
                                code: parsed.get("code").and_then(Value::as_u64).map(|c| c as u32),
                                detail: parsed
                                    .get("detail")
                                    .and_then(Value::as_str)
                                    .map(str::to_string),
                            }
                        }
                    }
                    Err(_) => {
                        let _ = pending_send::remove_by_job_or_hash(
                            &dir_for_cleanup,
                            &job_id_for_cleanup,
                            submitted_hash.as_deref(),
                        );
                        PrivateClaimState::Failed {
                            error: "Private claim proving stopped unexpectedly.".to_string(),
                            code: None,
                            detail: None,
                        }
                    }
                };
                if let Ok(mut slot) = state.lock() {
                    *slot = next;
                }
            });
            Ok(ok(json!({
                "job": job_id,
                "schedule_id": id,
                "status": "running",
                "started_ms": started_ms,
            })))
        })
    }

    /// Status of a background private claim started with [`Self::claim_private_start`]:
    /// `status` is `"running"`, `"done"` (with `amount`, `amount_display`, `tx`, `tx_hash`),
    /// `"failed"` (with `error`, optional `code` and `detail`), or `"idle"` when `job_id` is
    /// empty and there is neither a running proof nor an undelivered finished proof.
    pub fn claim_private_status(&mut self, job_id: &str) -> String {
        let trimmed = job_id.trim();
        if trimmed.is_empty() {
            self.resume_persisted_pending_sends();
        }
        let key = if trimmed.is_empty() {
            let running_key = self
                .private_claim_jobs
                .iter()
                .find(|(_, job)| {
                    !job.detached
                        && job
                            .state
                            .lock()
                            .map(|s| matches!(*s, PrivateClaimState::Running { .. }))
                            .unwrap_or(false)
                })
                .map(|(k, _)| k.clone());
            let picked = running_key.or_else(|| {
                self.private_claim_jobs
                    .iter()
                    .filter(|(_, job)| {
                        !job.detached
                            && !job.refreshed_parent
                            && job
                                .state
                                .lock()
                                .map(|s| !matches!(*s, PrivateClaimState::Running { .. }))
                                .unwrap_or(true)
                    })
                    .max_by(|(ka, ja), (kb, jb)| {
                        let seq = |k: &str| {
                            k.strip_prefix("pc-")
                                .and_then(|n| n.parse::<u64>().ok())
                                .unwrap_or(0)
                        };
                        (ja.started_ms, seq(ka.as_str()), ka.as_str()).cmp(&(
                            jb.started_ms,
                            seq(kb.as_str()),
                            kb.as_str(),
                        ))
                    })
                    .map(|(k, _)| k.clone())
            });
            match picked {
                Some(k) => k,
                None => return ok(json!({ "status": "idle" })),
            }
        } else {
            trimmed.to_string()
        };
        let (schedule_id, started_ms, needs_refresh, running_refresh, running_tx, snapshot) = {
            let Some(job) = self.private_claim_jobs.get_mut(&key) else {
                return json!({
                    "ok": false,
                    "unknown": true,
                    "error": "Unknown private claim job.",
                })
                .to_string();
            };
            let (running_refresh, running_tx, snapshot) = match job.state.lock() {
                Ok(mut guard) => match &mut *guard {
                    PrivateClaimState::Running {
                        tx_hash,
                        signer,
                        nonce,
                        submitted_at,
                        included_block,
                        confirmations,
                        reorged_from,
                        needs_chain_refresh,
                    } => {
                        let refresh_flag = *needs_chain_refresh;
                        *needs_chain_refresh = false;
                        (
                            refresh_flag,
                            (
                                tx_hash.clone(),
                                signer.clone(),
                                *nonce,
                                *submitted_at,
                                *included_block,
                                *confirmations,
                                *reorged_from,
                            ),
                            None,
                        )
                    }
                    PrivateClaimState::Done(val) => (
                        false,
                        (None, None, None, None, None, None, None),
                        Some(Ok(val.clone())),
                    ),
                    PrivateClaimState::Failed {
                        error,
                        code,
                        detail,
                    } => (
                        false,
                        (None, None, None, None, None, None, None),
                        Some(Err((error.clone(), *code, detail.clone()))),
                    ),
                },
                Err(_) => (
                    false,
                    (None, None, None, None, None, None, None),
                    Some(Err((
                        "Private claim proving stopped unexpectedly.".to_string(),
                        None,
                        None,
                    ))),
                ),
            };
            let needs_refresh = snapshot.is_some() && !job.refreshed_parent;
            if needs_refresh {
                job.refreshed_parent = true;
            }
            (
                job.schedule_id,
                job.started_ms,
                needs_refresh,
                running_refresh,
                running_tx,
                snapshot,
            )
        };
        if needs_refresh {
            self.sync_after_worker();
            self.mark_schedule_dirty(schedule_id);
        } else if running_refresh {
            self.forget_reads();
            self.mark_schedule_dirty(schedule_id);
        }
        let elapsed_ms = now_epoch_ms().saturating_sub(started_ms);
        match snapshot {
            None => {
                let (
                    tx_hash,
                    signer,
                    nonce,
                    submitted_at,
                    included_block,
                    confirmations,
                    reorged_from,
                ) = running_tx;
                let mut reply = json!({
                    "job": key,
                    "schedule_id": schedule_id,
                    "status": "running",
                    "started_ms": started_ms,
                    "elapsed_ms": elapsed_ms,
                    "included_block": included_block,
                    "confirmations": confirmations,
                    "finality_depth": vesting_sdk::lez::TX_FINALITY_DEPTH,
                });
                if let Some(hash) = tx_hash {
                    reply["tx_hash"] = json!(hash);
                }
                if let Some(s) = signer {
                    reply["signer"] = json!(s);
                }
                if let Some(n) = nonce {
                    reply["nonce"] = json!(n);
                }
                if let Some(at) = submitted_at {
                    reply["submitted_at"] = json!(at);
                }
                if let Some(prev) = reorged_from {
                    reply["reorged_from"] = json!(prev);
                }
                if running_refresh {
                    reply["refresh_needed"] = json!(true);
                }
                ok(reply)
            }
            Some(Ok(val)) => {
                let tx = val.get("tx").cloned().unwrap_or(Value::Null);
                let tx_hash = tx.get("hash").and_then(Value::as_str).map(str::to_string);
                ok(json!({
                    "job": key,
                    "schedule_id": schedule_id,
                    "status": "done",
                    "started_ms": started_ms,
                    "elapsed_ms": elapsed_ms,
                    "amount": val.get("amount").cloned().unwrap_or(Value::Null),
                    "amount_display": val.get("amount_display").cloned().unwrap_or(Value::Null),
                    "claimed_total": val.get("claimed_total").cloned().unwrap_or(Value::Null),
                    "claimed_total_display": val.get("claimed_total_display").cloned().unwrap_or(Value::Null),
                    "tx": tx,
                    "tx_hash": tx_hash,
                }))
            }
            Some(Err((error, code, detail))) => {
                let mut reply = json!({
                    "job": key,
                    "schedule_id": schedule_id,
                    "status": "failed",
                    "started_ms": started_ms,
                    "elapsed_ms": elapsed_ms,
                    "error": error,
                });
                if let Some(code) = code {
                    reply["code"] = json!(code);
                }
                if let Some(detail) = detail {
                    reply["detail"] = json!(detail);
                }
                ok(reply)
            }
        }
    }

    fn check_tx_on_chain(rpc_url: &str, hash: &str) -> vesting_sdk::lez::TxCheckOutcome {
        match vesting_sdk::lez::fetch_tx_status(rpc_url, hash) {
            Ok(None) => vesting_sdk::lez::TxCheckOutcome::NotInBlock,
            Ok(Some(status)) => match vesting_sdk::lez::fetch_last_block_id(rpc_url) {
                Ok(tip) => vesting_sdk::lez::TxCheckOutcome::InBlock {
                    block: status.block,
                    tip,
                    reverted: status.reverted,
                },
                Err(_) => vesting_sdk::lez::TxCheckOutcome::TransientError,
            },
            Err(_) => vesting_sdk::lez::TxCheckOutcome::TransientError,
        }
    }

    fn check_tx_via_client(client: &RpcClient, hash: &str) -> vesting_sdk::lez::TxCheckOutcome {
        let tx_res = match client.call("getTransaction", json!([hash])) {
            Ok(val) => val,
            Err(err) => {
                let msg = err.to_string().to_ascii_lowercase();
                if msg.contains("not found") || msg.contains("unknown") {
                    return vesting_sdk::lez::TxCheckOutcome::NotInBlock;
                }
                return vesting_sdk::lez::TxCheckOutcome::TransientError;
            }
        };
        let Some((_raw_tx, block)) = vesting_sdk::lez::parse_get_transaction_result(&tx_res)
            .ok()
            .flatten()
        else {
            return if tx_res.is_null() {
                vesting_sdk::lez::TxCheckOutcome::NotInBlock
            } else {
                vesting_sdk::lez::TxCheckOutcome::TransientError
            };
        };
        let Some(tip) = client
            .call("getLastBlockId", json!([]))
            .ok()
            .and_then(|v| v.as_u64())
        else {
            return vesting_sdk::lez::TxCheckOutcome::TransientError;
        };
        vesting_sdk::lez::TxCheckOutcome::InBlock {
            block,
            tip,
            reverted: None,
        }
    }

    fn attach_send_hooks(
        &mut self,
        template: pending_send::PendingSend,
        progress: std::sync::Arc<std::sync::Mutex<WalletSendState>>,
    ) {
        #[cfg(feature = "lez")]
        {
            let dir = self.dir.clone();
            if let Ok(client) = self.client() {
                if let AppBackend::Wallet(backend) = client.backend_mut() {
                    backend.set_wait_forever(true);
                    backend.set_on_submitted(Some(std::sync::Arc::new(
                        move |sub: vesting_sdk::SubmittedTx| {
                            let now = now_epoch_ms();
                            let signer_b58 = sub
                                .signer
                                .map(|s| b58(&s))
                                .unwrap_or_else(|| template.signer.clone());
                            eprintln!(
                                "vesting: submitted {} tx {} (signer={}, nonce={:?})",
                                template.kind, sub.hash, signer_b58, sub.nonce
                            );
                            let mut rec = template.clone();
                            rec.tx_hash = sub.hash.clone();
                            rec.signer = signer_b58.clone();
                            rec.nonce = sub.nonce;
                            rec.submitted_at = now;
                            let _ = pending_send::upsert(&dir, rec);
                            if let Ok(mut slot) = progress.lock() {
                                if let WalletSendState::Running {
                                    tx_hash,
                                    signer,
                                    nonce,
                                    submitted_at,
                                    ..
                                } = &mut *slot
                                {
                                    *tx_hash = Some(sub.hash);
                                    *signer = Some(signer_b58);
                                    *nonce = sub.nonce;
                                    *submitted_at = Some(now);
                                }
                            }
                        },
                    )));
                }
            }
        }
        #[cfg(not(feature = "lez"))]
        {
            let _ = (template, progress);
        }
    }

    fn attach_private_claim_hooks(
        &mut self,
        template: pending_send::PendingSend,
        progress: std::sync::Arc<std::sync::Mutex<PrivateClaimState>>,
    ) {
        #[cfg(feature = "lez")]
        {
            let dir = self.dir.clone();
            if let Ok(client) = self.client() {
                if let AppBackend::Wallet(backend) = client.backend_mut() {
                    backend.set_wait_forever(true);
                    backend.set_on_submitted(Some(std::sync::Arc::new(
                        move |sub: vesting_sdk::SubmittedTx| {
                            let now = now_epoch_ms();
                            let signer_b58 = sub
                                .signer
                                .map(|s| b58(&s))
                                .unwrap_or_else(|| template.signer.clone());
                            eprintln!(
                                "vesting: submitted private claim tx {} (signer={}, nonce={:?})",
                                sub.hash, signer_b58, sub.nonce
                            );
                            let mut rec = template.clone();
                            rec.tx_hash = sub.hash.clone();
                            rec.signer = signer_b58.clone();
                            rec.nonce = sub.nonce;
                            rec.submitted_at = now;
                            let _ = pending_send::upsert(&dir, rec);
                            if let Ok(mut slot) = progress.lock() {
                                if let PrivateClaimState::Running {
                                    tx_hash,
                                    signer,
                                    nonce,
                                    submitted_at,
                                    ..
                                } = &mut *slot
                                {
                                    *tx_hash = Some(sub.hash);
                                    *signer = Some(signer_b58);
                                    *nonce = sub.nonce;
                                    *submitted_at = Some(now);
                                }
                            }
                        },
                    )));
                }
            }
        }
        #[cfg(not(feature = "lez"))]
        {
            let _ = (template, progress);
        }
    }

    fn finalize_resumed_send(&mut self, rec: &pending_send::PendingSend, block: u64) -> Value {
        let tx = json!({ "hash": rec.tx_hash, "block": block });
        if rec.kind == "add_token" {
            self.reload_added_tokens_from_disk();
            let def_str = rec.definition.clone().unwrap_or_default();
            let mut name: Option<String> = rec.token_label.clone();
            let mut symbol: Option<String> = None;
            let mut decimals: Option<u8> = None;
            let mut total_supply = String::new();
            let mut token_program_b58 = String::new();
            if let Ok(id) = Self::parse_token_definition_arg(&def_str) {
                let listed = display::listed(&id);
                if let Some(t) = &listed {
                    symbol = Some(t.symbol.clone());
                    decimals = Some(t.decimals);
                }
                if let Ok(Ok((canonical, def))) = self.fetch_canonical_token(&id) {
                    token_program_b58 = b58(&canonical);
                    if let Some(cleaned) = display::clean_token_name(&def.name) {
                        name = Some(cleaned);
                    }
                    total_supply = def.total_supply.to_string();
                }
                if !def_str.is_empty() {
                    if let Some(existing) = self.settings.added_tokens.iter_mut().find(|t| {
                        t.definition == def_str
                            && (t.token_program.is_empty()
                                || token_program_b58.is_empty()
                                || t.token_program == token_program_b58)
                    }) {
                        existing.hidden = false;
                        if let Some(n) = &name {
                            existing.name = n.clone();
                        }
                        if let Some(s) = &symbol {
                            existing.symbol = s.clone();
                        }
                        if decimals.is_some() {
                            existing.decimals = decimals;
                        }
                        if !total_supply.is_empty() {
                            existing.total_supply = total_supply.clone();
                        }
                        if !token_program_b58.is_empty() {
                            existing.token_program = token_program_b58.clone();
                        }
                        existing.account.clear();
                    } else {
                        self.settings.added_tokens.push(AddedToken {
                            definition: def_str.clone(),
                            name: name.clone().unwrap_or_default(),
                            symbol: symbol.clone().unwrap_or_default(),
                            decimals,
                            total_supply: total_supply.clone(),
                            token_program: token_program_b58,
                            account: String::new(),
                            hidden: false,
                        });
                    }
                    let _ = self.save_settings();
                }
            }
            return json!({
                "ok": true,
                "definition": def_str,
                "name": name,
                "symbol": symbol,
                "decimals": decimals,
                "total_supply": total_supply,
                "owner": rec.owner,
                "account": rec.account,
                "is_ata": true,
                "already_ready": false,
                "resumed": true,
                "tx": tx,
                "tx_hash": rec.tx_hash,
            });
        }
        if rec.kind == "create" {
            let mut imported_id: Option<u64> = None;
            let mut imported_chain_id: Option<u64> = None;
            if let Some(addr) = rec.schedule_address.as_deref() {
                if let Ok(parsed) = serde_json::from_str::<Value>(&self.import_schedule(addr)) {
                    if parsed.get("ok").and_then(Value::as_bool) == Some(true) {
                        imported_id = parsed.get("id").and_then(Value::as_u64);
                        imported_chain_id = parsed.get("chain_id").and_then(Value::as_u64);
                    }
                }
            }
            return json!({
                "ok": true,
                "id": imported_id,
                "chain_id": imported_chain_id,
                "schedule_address": rec.schedule_address,
                "resumed": true,
                "tx": tx,
                "tx_hash": rec.tx_hash,
            });
        }
        if rec.kind == "claim" {
            let mut reply = json!({
                "ok": true,
                "schedule_id": rec.schedule_id,
                "resumed": true,
                "tx": tx,
                "tx_hash": rec.tx_hash,
            });
            if let Some(sid) = rec.schedule_id {
                if let Ok(next) = self.load_schedule_for_send(sid) {
                    let now = self.chain_now().unwrap_or_else(|_| now_epoch_ms());
                    let token_name = self.token_names.get(&next.token).map(String::as_str);
                    let claimable = next.claimable_at(now);
                    let locked = next.total.saturating_sub(next.vested_at(now));
                    reply["claimed_total"] = json!(next.claimed.to_string());
                    reply["claimed_total_display"] = json!(display::amount_of_named(
                        next.claimed,
                        &next.token,
                        token_name
                    ));
                    reply["claimable"] = json!(claimable.to_string());
                    reply["claimable_display"] =
                        json!(display::amount_of_named(claimable, &next.token, token_name));
                    reply["locked"] = json!(locked.to_string());
                    reply["locked_display"] =
                        json!(display::amount_of_named(locked, &next.token, token_name));
                    reply["status"] = json!(discover::status(&next, now));
                }
            }
            return reply;
        }
        json!({
            "ok": true,
            "schedule_id": rec.schedule_id,
            "resumed": true,
            "tx": tx,
            "tx_hash": rec.tx_hash,
        })
    }

    /// Reload any submitted wallet-folder sends persisted in `<dir>/pending-sends.json` for the
    /// active wallet folder and resume polling them indefinitely until they land on chain.
    fn resume_persisted_pending_sends(&mut self) {
        if !self.wallet_open || self.is_worker {
            return;
        }
        let records = pending_send::find_for_wallet(&self.dir, &self.settings.wallet_dir);
        for rec in records {
            if rec.tx_hash.trim().is_empty() {
                continue;
            }
            if rec.kind == "claim_private" {
                if self.private_claim_jobs.contains_key(&rec.job_id) {
                    continue;
                }
                if let Some(seq) = rec
                    .job_id
                    .strip_prefix("pc-")
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    if seq > self.private_claim_seq {
                        self.private_claim_seq = seq;
                    }
                }
                let rpc_url = if !rec.network_rpc.trim().is_empty() {
                    rec.network_rpc.clone()
                } else {
                    self.network
                        .as_ref()
                        .map(|n| n.rpc.clone())
                        .or_else(|| self.effective_network().ok().map(|n| n.rpc))
                        .unwrap_or_default()
                };
                if rpc_url.trim().is_empty() {
                    continue;
                }
                let started_ms = if rec.submitted_at > 0 {
                    rec.submitted_at
                } else {
                    now_epoch_ms()
                };
                let state =
                    std::sync::Arc::new(std::sync::Mutex::new(PrivateClaimState::Running {
                        tx_hash: Some(rec.tx_hash.clone()),
                        signer: (!rec.signer.is_empty()).then(|| rec.signer.clone()),
                        nonce: rec.nonce,
                        submitted_at: Some(started_ms),
                        included_block: rec.included_block,
                        confirmations: rec.included_block.map(|_| 0),
                        reorged_from: None,
                        needs_chain_refresh: false,
                    }));
                self.private_claim_jobs.insert(
                    rec.job_id.clone(),
                    PrivateClaimJob {
                        schedule_id: rec.schedule_id.unwrap_or(0),
                        started_ms,
                        state: std::sync::Arc::clone(&state),
                        refreshed_parent: false,
                        detached: rec.detached,
                        detached_delivered: false,
                    },
                );
                eprintln!(
                    "vesting: resuming pending private claim tx {} (job={}, signer={}, nonce={:?}, included_block={:?})",
                    rec.tx_hash, rec.job_id, rec.signer, rec.nonce, rec.included_block
                );
                let via_rpc = self.rpc_url(&rpc_url).unwrap_or(rpc_url);
                #[cfg(test)]
                let finality_poll_ms = self.finality_poll_ms;
                #[cfg(not(test))]
                let finality_poll_ms: Option<u64> = None;
                let dir = self.dir.clone();
                std::thread::spawn(move || {
                    let found: Result<vesting_sdk::lez::FinalizedTx, ()> =
                        vesting_sdk::lez::poll_for_tx_finality(
                            vesting_sdk::lez::TX_FINALITY_DEPTH,
                            || Ok(Self::check_tx_on_chain(&via_rpc, &rec.tx_hash)),
                            |obs| match obs {
                                vesting_sdk::lez::TxChainObservation::Pending => {
                                    let _ = pending_send::set_included_block(
                                        &dir,
                                        &rec.job_id,
                                        Some(rec.tx_hash.as_str()),
                                        None,
                                    );
                                    if let Ok(mut slot) = state.lock() {
                                        if let PrivateClaimState::Running {
                                            included_block,
                                            confirmations,
                                            reorged_from,
                                            needs_chain_refresh,
                                            ..
                                        } = &mut *slot
                                        {
                                            if let Some(prev) = *included_block {
                                                eprintln!(
                                                    "vesting: resumed private claim tx {} no longer in a block (block {} was un-done); waiting for re-inclusion",
                                                    rec.tx_hash, prev
                                                );
                                                *reorged_from = Some(prev);
                                                *needs_chain_refresh = true;
                                            }
                                            *included_block = None;
                                            *confirmations = None;
                                        }
                                    }
                                }
                                vesting_sdk::lez::TxChainObservation::Included {
                                    block,
                                    confirmations: conf,
                                    ..
                                } => {
                                    let _ = pending_send::set_included_block(
                                        &dir,
                                        &rec.job_id,
                                        Some(rec.tx_hash.as_str()),
                                        Some(*block),
                                    );
                                    if let Ok(mut slot) = state.lock() {
                                        if let PrivateClaimState::Running {
                                            included_block,
                                            confirmations,
                                            reorged_from,
                                            needs_chain_refresh,
                                            ..
                                        } = &mut *slot
                                        {
                                            if *included_block != Some(*block) {
                                                *needs_chain_refresh = true;
                                            }
                                            *included_block = Some(*block);
                                            *confirmations = Some(*conf);
                                            *reorged_from = None;
                                        }
                                    }
                                }
                            },
                            |secs| {
                                let dur = match finality_poll_ms {
                                    Some(ms) => std::time::Duration::from_millis(ms),
                                    None => std::time::Duration::from_secs(secs),
                                };
                                std::thread::sleep(dur);
                            },
                        );
                    let _ = pending_send::remove_by_job_or_hash(
                        &dir,
                        &rec.job_id,
                        Some(rec.tx_hash.as_str()),
                    );
                    let next = match found {
                        Ok(tx_status) if tx_status.reverted == Some(true) => {
                            PrivateClaimState::Failed {
                                error: format!(
                                    "Transaction {} was included in block {} but reverted.",
                                    short_code(&rec.tx_hash),
                                    tx_status.block
                                ),
                                code: None,
                                detail: None,
                            }
                        }
                        Ok(tx_status) => PrivateClaimState::Done(json!({
                            "ok": true,
                            "schedule_id": rec.schedule_id,
                            "resumed": true,
                            "tx": { "hash": rec.tx_hash, "block": tx_status.block },
                            "tx_hash": rec.tx_hash,
                        })),
                        Err(()) => PrivateClaimState::Failed {
                            error: "Checking the pending transaction stopped unexpectedly."
                                .to_string(),
                            code: None,
                            detail: None,
                        },
                    };
                    if let Ok(mut slot) = state.lock() {
                        *slot = next;
                    }
                });
                continue;
            }
            if self.wallet_send_jobs.contains_key(&rec.job_id) {
                continue;
            }
            if let Some(seq) = rec
                .job_id
                .strip_prefix("ws-")
                .and_then(|s| s.parse::<u64>().ok())
            {
                if seq > self.wallet_send_seq {
                    self.wallet_send_seq = seq;
                }
            }
            let rpc_url = if !rec.network_rpc.trim().is_empty() {
                rec.network_rpc.clone()
            } else {
                self.network
                    .as_ref()
                    .map(|n| n.rpc.clone())
                    .or_else(|| self.effective_network().ok().map(|n| n.rpc))
                    .unwrap_or_default()
            };
            if rpc_url.trim().is_empty() {
                continue;
            }
            let started_ms = if rec.submitted_at > 0 {
                rec.submitted_at
            } else {
                now_epoch_ms()
            };
            let step_label = if rec.kind == "add_token" {
                rec.token_label
                    .as_ref()
                    .map(|l| format!("Setting up your {l} account…"))
            } else {
                None
            };
            let state = std::sync::Arc::new(std::sync::Mutex::new(WalletSendState::Running {
                step: (rec.kind == "add_token").then_some(1),
                steps: (rec.kind == "add_token").then_some(1),
                step_label,
                tx_hash: Some(rec.tx_hash.clone()),
                signer: (!rec.signer.is_empty()).then(|| rec.signer.clone()),
                nonce: rec.nonce,
                submitted_at: Some(started_ms),
                included_block: rec.included_block,
                confirmations: rec.included_block.map(|_| 0),
                reorged_from: None,
                needs_chain_refresh: false,
            }));
            self.wallet_send_jobs.insert(
                rec.job_id.clone(),
                WalletSendJob {
                    kind: rec.kind.clone(),
                    schedule_id: rec.schedule_id,
                    action_key: rec.action_key.clone(),
                    signer: (!rec.signer.is_empty()).then(|| rec.signer.clone()),
                    definition: rec.definition.clone(),
                    owner: rec.owner.clone(),
                    account: rec.account.clone(),
                    token_label: rec.token_label.clone(),
                    started_ms,
                    state: std::sync::Arc::clone(&state),
                    refreshed_parent: false,
                    detached: rec.detached,
                    detached_delivered: false,
                },
            );
            eprintln!(
                "vesting: resuming pending {} tx {} (job={}, signer={}, nonce={:?}, included_block={:?})",
                rec.kind, rec.tx_hash, rec.job_id, rec.signer, rec.nonce, rec.included_block
            );
            let via_rpc = self.rpc_url(&rpc_url).unwrap_or(rpc_url);
            #[cfg(test)]
            let finality_poll_ms = self.finality_poll_ms;
            #[cfg(not(test))]
            let finality_poll_ms: Option<u64> = None;
            let dir = self.dir.clone();
            let settings = self.settings.clone();
            let password = self.password.clone();
            #[cfg(not(feature = "lez"))]
            let expected_wallet_password = self.expected_wallet_password.clone();
            let wallet_rpc = self.wallet_rpc.clone();
            let guard = self.guard.clone();
            let guard_local = self.guard_local;
            let caching = self.caching;
            let token_names = self.token_names.clone();
            std::thread::spawn(move || {
                let found: Result<vesting_sdk::lez::FinalizedTx, ()> =
                    vesting_sdk::lez::poll_for_tx_finality(
                        vesting_sdk::lez::TX_FINALITY_DEPTH,
                        || Ok(Self::check_tx_on_chain(&via_rpc, &rec.tx_hash)),
                        |obs| match obs {
                            vesting_sdk::lez::TxChainObservation::Pending => {
                                let _ = pending_send::set_included_block(
                                    &dir,
                                    &rec.job_id,
                                    Some(rec.tx_hash.as_str()),
                                    None,
                                );
                                if let Ok(mut slot) = state.lock() {
                                    if let WalletSendState::Running {
                                        included_block,
                                        confirmations,
                                        reorged_from,
                                        needs_chain_refresh,
                                        ..
                                    } = &mut *slot
                                    {
                                        if let Some(prev) = *included_block {
                                            eprintln!(
                                                "vesting: resumed {} tx {} no longer in a block (block {} was un-done); waiting for re-inclusion",
                                                rec.kind, rec.tx_hash, prev
                                            );
                                            *reorged_from = Some(prev);
                                            *needs_chain_refresh = true;
                                        }
                                        *included_block = None;
                                        *confirmations = None;
                                    }
                                }
                            }
                            vesting_sdk::lez::TxChainObservation::Included {
                                block,
                                confirmations: conf,
                                ..
                            } => {
                                let _ = pending_send::set_included_block(
                                    &dir,
                                    &rec.job_id,
                                    Some(rec.tx_hash.as_str()),
                                    Some(*block),
                                );
                                if let Ok(mut slot) = state.lock() {
                                    if let WalletSendState::Running {
                                        included_block,
                                        confirmations,
                                        reorged_from,
                                        needs_chain_refresh,
                                        ..
                                    } = &mut *slot
                                    {
                                        if *included_block != Some(*block) {
                                            *needs_chain_refresh = true;
                                        }
                                        *included_block = Some(*block);
                                        *confirmations = Some(*conf);
                                        *reorged_from = None;
                                    }
                                }
                            }
                        },
                        |secs| {
                            let dur = match finality_poll_ms {
                                Some(ms) => std::time::Duration::from_millis(ms),
                                None => std::time::Duration::from_secs(secs),
                            };
                            std::thread::sleep(dur);
                        },
                    );
                let _ = pending_send::remove_by_job_or_hash(
                    &dir,
                    &rec.job_id,
                    Some(rec.tx_hash.as_str()),
                );
                let next = match found {
                    Ok(tx_status) if tx_status.reverted == Some(true) => {
                        eprintln!(
                            "vesting: resumed {} tx {} reverted in block {} (final)",
                            rec.kind, rec.tx_hash, tx_status.block
                        );
                        WalletSendState::Failed(json!({
                            "ok": false,
                            "error": format!(
                                "Transaction {} was included in block {} but reverted.",
                                short_code(&rec.tx_hash),
                                tx_status.block
                            ),
                            "tx": { "hash": rec.tx_hash, "block": tx_status.block },
                            "tx_hash": rec.tx_hash,
                        }))
                    }
                    Ok(tx_status) => {
                        eprintln!(
                            "vesting: resumed {} tx {} finalized in block {}",
                            rec.kind, rec.tx_hash, tx_status.block
                        );
                        let mut worker = Module::new(&dir);
                        worker.is_worker = true;
                        worker.settings = settings;
                        worker.password = password;
                        #[cfg(not(feature = "lez"))]
                        {
                            worker.expected_wallet_password = expected_wallet_password;
                        }
                        worker.wallet_rpc = wallet_rpc;
                        worker.guard = guard;
                        worker.guard_local = guard_local;
                        worker.caching = caching;
                        worker.token_names = token_names;
                        let val = worker.finalize_resumed_send(&rec, tx_status.block);
                        WalletSendState::Done(val)
                    }
                    Err(()) => WalletSendState::Failed(json!({
                        "ok": false,
                        "error": "Checking the pending transaction stopped unexpectedly.",
                    })),
                };
                if let Ok(mut slot) = state.lock() {
                    *slot = next;
                }
            });
        }
    }

    /// Start a wallet-folder send (`create`, `claim`, `cancel`, `make_irrevocable`,
    /// `signal_milestone`, `transfer`, `add_token`) in the background and return `{job}` at once
    /// so waiting for the network to include the transaction never blocks the module's read queue.
    /// If the exact same action is already pending, attaches to that job instead of sending again.
    /// If a different action from the same signer account is already pending, maps cleanly to the
    /// plain waiting message (never raw mempool/nonce errors).
    pub fn wallet_send_start(&mut self, kind: &str, args_json: &str) -> String {
        self.reload_added_tokens_from_disk();
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        answer(|| {
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            self.resume_persisted_pending_sends();
            if self.private_claim_running() {
                return Ok(self.fail_wallet_busy());
            }
            let canonical_kind = match kind.trim() {
                "create" => "create",
                "claim" | "claim_public" => "claim",
                "cancel" => "cancel",
                "make_irrevocable" | "irrevocable" => "make_irrevocable",
                "signal_milestone" | "signal" => "signal_milestone",
                "transfer" | "transfer_beneficiary" => "transfer",
                "add_token" | "setup_token" => "add_token",
                other => return Err(format!("unknown wallet send kind '{other}'")),
            };
            let action_key;
            let signer_b58;
            let mut extra_def: Option<String> = None;
            let mut extra_owner: Option<String> = None;
            let mut extra_account: Option<String> = None;
            let mut extra_label: Option<String> = None;
            let mut extra_to: Option<String> = None;
            let mut extra_index: Option<u64> = None;
            let mut extra_new_beneficiary: Option<String> = None;
            let (plan, schedule_id) = match canonical_kind {
                "create" => {
                    self.refuse_create_on_earlier()?;
                    let mut row: Value = serde_json::from_str(args_json)
                        .map_err(|e| format!("invalid JSON: {e}"))?;
                    let mut resolved = Vec::new();
                    self.resolve_fields(&mut row, &mut resolved)?;
                    let params = wire::create_params(&row)?;
                    let _ = wire::sponsor(&row)?;
                    let creator_b58 = b58(&params.creator);
                    action_key = pending_send::action_key_create(
                        &creator_b58,
                        &b58(&params.beneficiary),
                        &b58(&params.token),
                        &params.total.to_string(),
                    );
                    signer_b58 = Some(creator_b58);
                    (
                        WalletSendPlan::Create {
                            payload: args_json.to_string(),
                        },
                        None,
                    )
                }
                "claim" => {
                    let args: Value = serde_json::from_str(args_json)
                        .map_err(|e| format!("invalid JSON: {e}"))?;
                    let id = parse_json_index(&args, "id")?;
                    let to = args
                        .get("to")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let sched = self.load_schedule_for_send(id)?;
                    if let Some(ref dest) = to {
                        if dest.starts_with("Private/") {
                            return Err(
                                "that is a private account: claim privately to it instead".into()
                            );
                        }
                        let _ = self.resolve(dest)?;
                    }
                    action_key = pending_send::action_key_claim(id, to.as_deref());
                    signer_b58 = Some(b58(&sched.beneficiary));
                    extra_to = to.clone();
                    (WalletSendPlan::Claim { id, to }, Some(id))
                }
                "cancel" => {
                    let args: Value = serde_json::from_str(args_json)
                        .map_err(|e| format!("invalid JSON: {e}"))?;
                    let id = parse_json_index(&args, "id")?;
                    let sched = self.load_schedule_for_send(id)?;
                    action_key = pending_send::action_key_cancel(id);
                    signer_b58 = Some(b58(&sched.cancel_authority));
                    (WalletSendPlan::Cancel { id }, Some(id))
                }
                "make_irrevocable" => {
                    let args: Value = serde_json::from_str(args_json)
                        .map_err(|e| format!("invalid JSON: {e}"))?;
                    let id = parse_json_index(&args, "id")?;
                    let sched = self.load_schedule_for_send(id)?;
                    action_key = pending_send::action_key_irrevocable(id);
                    signer_b58 = Some(b58(&sched.cancel_authority));
                    (WalletSendPlan::MakeIrrevocable { id }, Some(id))
                }
                "signal_milestone" => {
                    let args: Value = serde_json::from_str(args_json)
                        .map_err(|e| format!("invalid JSON: {e}"))?;
                    let id = parse_json_index(&args, "id")?;
                    let index = parse_json_index(&args, "index")?;
                    let sched = self.load_schedule_for_send(id)?;
                    action_key = pending_send::action_key_signal(id, index);
                    signer_b58 = Some(b58(&sched.milestone_authority));
                    extra_index = Some(index);
                    (WalletSendPlan::SignalMilestone { id, index }, Some(id))
                }
                "transfer" => {
                    let args: Value = serde_json::from_str(args_json)
                        .map_err(|e| format!("invalid JSON: {e}"))?;
                    let id = parse_json_index(&args, "id")?;
                    let new_beneficiary = args
                        .get("new_beneficiary")
                        .or_else(|| args.get("target"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or("new_beneficiary is required")?
                        .to_string();
                    let sched = self.load_schedule_for_send(id)?;
                    let _ = self.resolve(&new_beneficiary)?;
                    action_key = pending_send::action_key_transfer(id, &new_beneficiary);
                    signer_b58 = Some(b58(&sched.beneficiary));
                    extra_new_beneficiary = Some(new_beneficiary.clone());
                    (
                        WalletSendPlan::Transfer {
                            id,
                            new_beneficiary,
                        },
                        Some(id),
                    )
                }
                "add_token" => {
                    let args: Value = serde_json::from_str(args_json)
                        .map_err(|e| format!("invalid JSON: {e}"))?;
                    let definition = args
                        .get("definition")
                        .or_else(|| args.get("token"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or(
                            "Enter the token's definition address (base58, or 64 hex characters).",
                        )?
                        .to_string();
                    let owner = args
                        .get("owner")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let sched_id_opt = args.get("schedule_id").and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                    });
                    let id = Self::parse_token_definition_arg(&definition)?;
                    let (canonical_tp, def_info) = match self.fetch_canonical_token(&id)? {
                        Ok(found) => found,
                        Err(refusal_json) => return Ok(refusal_json),
                    };
                    let def_b58 = b58(&id);
                    let accts = if !self.last_accounts.is_empty() {
                        self.last_accounts.clone()
                    } else {
                        self.wallet_accounts().unwrap_or_default()
                    };
                    let owner_id = owner
                        .as_deref()
                        .and_then(names::parse_address)
                        .or_else(|| accts.iter().find(|a| !a.private).map(|a| a.id));
                    let owner_b58 = owner_id.map(|o| b58(&o)).unwrap_or_default();
                    action_key = pending_send::action_key_add_token(&owner_b58, &def_b58);
                    signer_b58 = if !owner_b58.is_empty() {
                        Some(owner_b58.clone())
                    } else {
                        None
                    };
                    extra_def = Some(def_b58.clone());
                    extra_owner = (!owner_b58.is_empty()).then_some(owner_b58);
                    let listed = display::listed(&id);
                    extra_label = listed
                        .as_ref()
                        .map(|t| t.symbol.clone())
                        .or_else(|| display::clean_token_name(&def_info.name))
                        .or_else(|| Some(short_code(&def_b58)));
                    if let (Some(o_id), Some(ata_prog)) =
                        (owner_id, self.network.as_ref().and_then(|n| n.ata_program))
                    {
                        let (ata, _) = vesting_sdk::lez::derive_token_account(
                            ata_prog,
                            canonical_tp,
                            o_id,
                            id,
                        );
                        extra_account = Some(b58(&ata));
                    }
                    (WalletSendPlan::AddToken { definition, owner }, sched_id_opt)
                }
                _ => unreachable!(),
            };

            // Item C: if the exact same action is already running/pending, attach to it rather
            // than failing or submitting a duplicate transaction. If the person pressed
            // "Stop waiting here" (detached), keep blocking a duplicate send of the same action
            // until the transaction lands or its nonce is used on chain, while allowing other
            // actions to proceed.
            let mut attach_reply: Option<Value> = None;
            let mut detached_same_action: Option<(
                String,
                String,
                Option<String>,
                Option<String>,
                Option<u64>,
            )> = None;
            let mut same_signer_pending: Option<(String, String, Option<String>, String)> = None;
            for (k, job) in &self.wallet_send_jobs {
                let running_info = job.state.lock().ok().and_then(|s| match &*s {
                    WalletSendState::Running {
                        tx_hash,
                        signer,
                        nonce,
                        submitted_at,
                        step_label,
                        ..
                    } => Some((
                        tx_hash.clone(),
                        signer.clone(),
                        *nonce,
                        *submitted_at,
                        step_label.clone(),
                    )),
                    _ => None,
                });
                let Some((tx_hash, running_signer, nonce, submitted_at, step_label)) = running_info
                else {
                    continue;
                };
                let same_action = (!action_key.is_empty() && job.action_key == action_key)
                    || (job.detached
                        && job.kind == canonical_kind
                        && job.schedule_id.is_some()
                        && job.schedule_id == schedule_id);
                if job.detached {
                    if same_action {
                        detached_same_action = Some((
                            k.clone(),
                            job.kind.clone(),
                            tx_hash,
                            running_signer.or_else(|| job.signer.clone()),
                            nonce,
                        ));
                    }
                    continue;
                }
                if same_action {
                    let mut reply = json!({
                        "job": k,
                        "kind": job.kind,
                        "schedule_id": job.schedule_id,
                        "state": "running",
                        "attached": true,
                        "started_ms": job.started_ms,
                    });
                    if let Some(h) = tx_hash {
                        reply["tx_hash"] = json!(h);
                    }
                    if let Some(s) = running_signer.or_else(|| job.signer.clone()) {
                        reply["signer"] = json!(s);
                    }
                    if let Some(n) = nonce {
                        reply["nonce"] = json!(n);
                    }
                    if let Some(at) = submitted_at {
                        reply["submitted_at"] = json!(at);
                    }
                    if let Some(lbl) = step_label {
                        reply["step_label"] = json!(lbl);
                    }
                    attach_reply = Some(reply);
                    break;
                }
                let eff_signer = running_signer.or_else(|| job.signer.clone());
                if let (Some(req_s), Some(job_s)) = (signer_b58.as_deref(), eff_signer.as_deref()) {
                    if req_s == job_s {
                        same_signer_pending =
                            Some((k.clone(), job.kind.clone(), tx_hash, job_s.to_string()));
                    }
                }
            }
            if let Some(reply) = attach_reply {
                return Ok(ok(reply));
            }
            if let Some((pending_job, pending_kind, pending_tx, det_signer, det_nonce)) =
                detached_same_action
            {
                let nonce_used = self.is_detached_nonce_used(det_signer.as_deref(), det_nonce);
                if !nonce_used {
                    let mut reply = json!({
                        "ok": false,
                        "detached_blocked": true,
                        "sending": true,
                        "pending_job": pending_job,
                        "pending_kind": pending_kind,
                        "error": "This action already has a transaction waiting on the network. Vest won't send a second copy until that transaction lands or its nonce is used.",
                    });
                    if let Some(tx) = pending_tx {
                        reply["pending_tx_hash"] = json!(tx);
                    }
                    return Ok(reply.to_string());
                }
            }
            if let Some((pending_job, pending_kind, pending_tx, acct)) = same_signer_pending {
                let mut reply = json!({
                    "ok": false,
                    "already_pending": true,
                    "sending": true,
                    "pending_job": pending_job,
                    "pending_kind": pending_kind,
                    "pending_account": acct,
                    "error": pending_send::already_pending_message(Some(&acct)),
                });
                if let Some(tx) = pending_tx {
                    reply["pending_tx_hash"] = json!(tx);
                }
                return Ok(reply.to_string());
            }
            if self.wallet_job_running() {
                return Ok(self.fail_wallet_busy());
            }

            // Warm cached accounts only when not yet known so starting a send does not trigger a
            // redundant `WalletCore::new_update_chain` wallet sync on the main thread.
            if self.last_accounts.is_empty() {
                let _ = self.wallet_accounts();
            }
            let worker_last_accounts = self.last_accounts.clone();
            self.wallet_send_seq += 1;
            let job_id = format!("ws-{}", self.wallet_send_seq);
            let started_ms = now_epoch_ms();
            let state = std::sync::Arc::new(std::sync::Mutex::new(WalletSendState::Running {
                step: None,
                steps: None,
                step_label: None,
                tx_hash: None,
                signer: signer_b58.clone(),
                nonce: None,
                submitted_at: None,
                included_block: None,
                confirmations: None,
                reorged_from: None,
                needs_chain_refresh: false,
            }));
            self.wallet_send_jobs.insert(
                job_id.clone(),
                WalletSendJob {
                    kind: canonical_kind.to_string(),
                    schedule_id,
                    action_key: action_key.clone(),
                    signer: signer_b58.clone(),
                    definition: extra_def.clone(),
                    owner: extra_owner.clone(),
                    account: extra_account.clone(),
                    token_label: extra_label.clone(),
                    started_ms,
                    state: std::sync::Arc::clone(&state),
                    refreshed_parent: false,
                    detached: false,
                    detached_delivered: false,
                },
            );
            let dir = self.dir.clone();
            let dir_for_cleanup = dir.clone();
            let settings = self.settings.clone();
            let password = self.password.clone();
            #[cfg(not(feature = "lez"))]
            let expected_wallet_password = self.expected_wallet_password.clone();
            let wallet_rpc = self.wallet_rpc.clone();
            let guard = self.guard.clone();
            let guard_local = self.guard_local;
            let caching = self.caching;
            let token_names = self.token_names.clone();
            let progress = std::sync::Arc::clone(&state);
            let rpc_for_worker = self
                .network
                .as_ref()
                .map(|n| n.rpc.clone())
                .unwrap_or_default();
            let rpc_for_finality = self
                .guard
                .as_ref()
                .map(|g| g.url().to_string())
                .unwrap_or_else(|| rpc_for_worker.clone());
            #[cfg(test)]
            let finality_poll_ms = self.finality_poll_ms;
            #[cfg(not(test))]
            let finality_poll_ms: Option<u64> = None;
            let template = pending_send::PendingSend {
                job_id: job_id.clone(),
                kind: canonical_kind.to_string(),
                tx_hash: String::new(),
                signer: signer_b58.clone().unwrap_or_default(),
                nonce: None,
                submitted_at: started_ms,
                included_block: None,
                detached: false,
                wallet_dir: self.settings.wallet_dir.clone(),
                network_rpc: rpc_for_worker,
                schedule_id,
                action_key,
                definition: extra_def,
                owner: extra_owner,
                account: extra_account,
                token_label: extra_label,
                schedule_address: None,
                to: extra_to,
                index: extra_index,
                new_beneficiary: extra_new_beneficiary,
            };
            let template_for_finality = template.clone();
            let settings_for_finality = settings.clone();
            let password_for_finality = password.clone();
            #[cfg(not(feature = "lez"))]
            let expected_pw_for_finality = expected_wallet_password.clone();
            let wallet_rpc_for_finality = wallet_rpc.clone();
            let guard_for_finality = guard.clone();
            let token_names_for_finality = token_names.clone();
            let job_id_for_cleanup = job_id.clone();
            #[cfg(test)]
            let test_fail_next_token_init = std::sync::Arc::clone(&self.test_fail_next_token_init);
            #[cfg(test)]
            let test_setup_transfers = std::sync::Arc::clone(&self.test_setup_transfers);
            std::thread::spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                    let mut worker = Module::new(&dir);
                    worker.is_worker = true;
                    let has_disk_settings = dir.join("settings.json").exists();
                    let disk_added_tokens = worker.settings.added_tokens;
                    #[cfg(not(feature = "lez"))]
                    let disk_accounts = worker.settings.accounts;
                    worker.settings = settings;
                    if has_disk_settings {
                        worker.settings.added_tokens = disk_added_tokens;
                        #[cfg(not(feature = "lez"))]
                        if !disk_accounts.is_empty() {
                            worker.settings.accounts = disk_accounts;
                        }
                    }
                    worker.password = password;
                    #[cfg(not(feature = "lez"))]
                    {
                        worker.expected_wallet_password = expected_wallet_password;
                    }
                    worker.wallet_rpc = wallet_rpc;
                    worker.guard = guard;
                    worker.guard_local = guard_local;
                    worker.caching = caching;
                    worker.token_names = token_names;
                    worker.last_accounts = worker_last_accounts;
                    #[cfg(test)]
                    {
                        worker.test_fail_next_token_init = test_fail_next_token_init;
                        worker.test_setup_transfers = test_setup_transfers;
                    }
                    worker.attach_send_hooks(template, std::sync::Arc::clone(&progress));
                    match plan {
                        WalletSendPlan::Create { payload } => worker.create(&payload),
                        WalletSendPlan::Claim { id, to } => match to {
                            Some(dest) => worker.claim_public_to(id, &dest),
                            None => worker.claim_public(id),
                        },
                        WalletSendPlan::Cancel { id } => worker.cancel(id),
                        WalletSendPlan::MakeIrrevocable { id } => worker.make_irrevocable(id),
                        WalletSendPlan::SignalMilestone { id, index } => {
                            worker.signal_milestone(id, index)
                        }
                        WalletSendPlan::Transfer {
                            id,
                            new_beneficiary,
                        } => worker.transfer_beneficiary(id, &new_beneficiary),
                        WalletSendPlan::AddToken { definition, owner } => {
                            worker.setup_token_worker(&definition, owner.as_deref(), &progress)
                        }
                    }
                }));
                let submitted_hash = state.lock().ok().and_then(|s| match &*s {
                    WalletSendState::Running { tx_hash, .. } => tx_hash.clone(),
                    _ => None,
                });
                let next = match outcome {
                    Ok(raw) => {
                        let mut parsed: Value = serde_json::from_str(&raw).unwrap_or_else(|_| {
                            json!({ "ok": false, "error": "The transaction returned an unreadable reply." })
                        });
                        if parsed.get("ok").and_then(Value::as_bool) == Some(true) {
                            let tx_hash_opt = parsed
                                .get("tx")
                                .and_then(|t| t.get("hash"))
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .or(submitted_hash.clone());
                            let initial_block = parsed
                                .get("tx")
                                .and_then(|t| t.get("block"))
                                .and_then(Value::as_u64);
                            let should_wait_finality =
                                tx_hash_opt.as_deref().is_some_and(|h| !h.trim().is_empty())
                                    && initial_block.is_some()
                                    && !rpc_for_finality.trim().is_empty()
                                    && (cfg!(feature = "lez") || finality_poll_ms.is_some());
                            if should_wait_finality {
                                let hash = tx_hash_opt.clone().unwrap();
                                let init_blk = initial_block.unwrap();
                                let mut rec = template_for_finality;
                                rec.tx_hash = hash.clone();
                                rec.included_block = Some(init_blk);
                                let _ = pending_send::upsert(&dir_for_cleanup, rec.clone());
                                if let Ok(mut slot) = state.lock() {
                                    if let WalletSendState::Running {
                                        tx_hash,
                                        included_block,
                                        confirmations,
                                        reorged_from,
                                        needs_chain_refresh,
                                        ..
                                    } = &mut *slot
                                    {
                                        *tx_hash = Some(hash.clone());
                                        *included_block = Some(init_blk);
                                        *confirmations = Some(0);
                                        *reorged_from = None;
                                        *needs_chain_refresh = true;
                                    }
                                }
                                let finalized: Result<vesting_sdk::lez::FinalizedTx, ()> =
                                    vesting_sdk::lez::poll_for_tx_finality(
                                        vesting_sdk::lez::TX_FINALITY_DEPTH,
                                        || Ok(Self::check_tx_on_chain(&rpc_for_finality, &hash)),
                                        |obs| match obs {
                                            vesting_sdk::lez::TxChainObservation::Pending => {
                                                let _ = pending_send::set_included_block(
                                                    &dir_for_cleanup,
                                                    &job_id_for_cleanup,
                                                    Some(hash.as_str()),
                                                    None,
                                                );
                                                if let Ok(mut slot) = state.lock() {
                                                    if let WalletSendState::Running {
                                                        included_block,
                                                        confirmations,
                                                        reorged_from,
                                                        needs_chain_refresh,
                                                        ..
                                                    } = &mut *slot
                                                    {
                                                        if let Some(prev) = *included_block {
                                                            eprintln!(
                                                                "vesting: {} tx {} no longer in a block (block {} was un-done); waiting for re-inclusion",
                                                                canonical_kind, hash, prev
                                                            );
                                                            *reorged_from = Some(prev);
                                                        }
                                                        *included_block = None;
                                                        *confirmations = None;
                                                        *needs_chain_refresh = true;
                                                    }
                                                }
                                            }
                                            vesting_sdk::lez::TxChainObservation::Included {
                                                block,
                                                confirmations: conf,
                                                ..
                                            } => {
                                                let _ = pending_send::set_included_block(
                                                    &dir_for_cleanup,
                                                    &job_id_for_cleanup,
                                                    Some(hash.as_str()),
                                                    Some(*block),
                                                );
                                                if let Ok(mut slot) = state.lock() {
                                                    if let WalletSendState::Running {
                                                        included_block,
                                                        confirmations,
                                                        reorged_from,
                                                        needs_chain_refresh,
                                                        ..
                                                    } = &mut *slot
                                                    {
                                                        if *included_block != Some(*block) {
                                                            *needs_chain_refresh = true;
                                                        }
                                                        *included_block = Some(*block);
                                                        *confirmations = Some(*conf);
                                                        *reorged_from = None;
                                                    }
                                                }
                                            }
                                        },
                                        |secs| {
                                            let dur = match finality_poll_ms {
                                                Some(ms) => std::time::Duration::from_millis(ms),
                                                None => std::time::Duration::from_secs(secs),
                                            };
                                            std::thread::sleep(dur);
                                        },
                                    );
                                let _ = pending_send::remove_by_job_or_hash(
                                    &dir_for_cleanup,
                                    &job_id_for_cleanup,
                                    Some(hash.as_str()),
                                );
                                match finalized {
                                    Ok(fin) if fin.reverted == Some(true) => {
                                        WalletSendState::Failed(json!({
                                            "ok": false,
                                            "error": format!(
                                                "Transaction {} was included in block {} but reverted.",
                                                short_code(&hash),
                                                fin.block
                                            ),
                                            "tx": { "hash": hash, "block": fin.block },
                                            "tx_hash": hash,
                                        }))
                                    }
                                    Ok(fin) => {
                                        eprintln!(
                                            "vesting: finalized {} tx {} in block {} (job={})",
                                            canonical_kind, hash, fin.block, job_id_for_cleanup
                                        );
                                        if let Some(tx_obj) =
                                            parsed.get_mut("tx").and_then(Value::as_object_mut)
                                        {
                                            tx_obj.insert("block".into(), json!(fin.block));
                                        }
                                        if fin.block != init_blk {
                                            let mut ref_worker = Module::new(&dir_for_cleanup);
                                            ref_worker.is_worker = true;
                                            ref_worker.settings = settings_for_finality;
                                            ref_worker.password = password_for_finality;
                                            #[cfg(not(feature = "lez"))]
                                            {
                                                ref_worker.expected_wallet_password =
                                                    expected_pw_for_finality;
                                            }
                                            ref_worker.wallet_rpc = wallet_rpc_for_finality;
                                            ref_worker.guard = guard_for_finality;
                                            ref_worker.guard_local = guard_local;
                                            ref_worker.caching = caching;
                                            ref_worker.token_names = token_names_for_finality;
                                            let refreshed =
                                                ref_worker.finalize_resumed_send(&rec, fin.block);
                                            if let (Some(dst), Some(src)) =
                                                (parsed.as_object_mut(), refreshed.as_object())
                                            {
                                                for (k, v) in src {
                                                    if k != "resumed" {
                                                        dst.insert(k.clone(), v.clone());
                                                    }
                                                }
                                            }
                                        }
                                        WalletSendState::Done(parsed)
                                    }
                                    Err(()) => WalletSendState::Failed(json!({
                                        "ok": false,
                                        "error": "Checking the pending transaction stopped unexpectedly.",
                                    })),
                                }
                            } else {
                                let _ = pending_send::remove_by_job_or_hash(
                                    &dir_for_cleanup,
                                    &job_id_for_cleanup,
                                    submitted_hash.as_deref(),
                                );
                                if let Some(h) = tx_hash_opt.as_deref() {
                                    eprintln!(
                                        "vesting: confirmed {} tx {} (job={})",
                                        canonical_kind, h, job_id_for_cleanup
                                    );
                                }
                                WalletSendState::Done(parsed)
                            }
                        } else {
                            let _ = pending_send::remove_by_job_or_hash(
                                &dir_for_cleanup,
                                &job_id_for_cleanup,
                                submitted_hash.as_deref(),
                            );
                            WalletSendState::Failed(parsed)
                        }
                    }
                    Err(_) => {
                        let _ = pending_send::remove_by_job_or_hash(
                            &dir_for_cleanup,
                            &job_id_for_cleanup,
                            submitted_hash.as_deref(),
                        );
                        WalletSendState::Failed(json!({
                            "ok": false,
                            "error": "Sending the transaction stopped unexpectedly.",
                        }))
                    }
                };
                if let Ok(mut slot) = state.lock() {
                    *slot = next;
                }
            });
            let mut started_reply = json!({
                "job": job_id,
                "kind": canonical_kind,
                "schedule_id": schedule_id,
                "state": "running",
                "started_ms": started_ms,
            });
            if let Some(s) = signer_b58 {
                started_reply["signer"] = json!(s);
            }
            Ok(ok(started_reply))
        })
    }

    /// Check whether a detached send's `(signer, nonce)` has already been consumed on chain
    /// (meaning the signer's current on-chain nonce is strictly greater than `nonce`).
    fn is_detached_nonce_used(&mut self, signer: Option<&str>, nonce: Option<u64>) -> bool {
        let (Some(signer_b58), Some(tx_nonce)) =
            (signer.map(str::trim).filter(|s| !s.is_empty()), nonce)
        else {
            return false;
        };
        let rpc_owned: Option<std::sync::Arc<RpcClient>> = if let Some(ref rpc) = self.wallet_rpc {
            Some(std::sync::Arc::clone(rpc))
        } else if let Some(net) = self
            .network
            .as_ref()
            .cloned()
            .or_else(|| self.effective_network().ok())
        {
            self.rpc_for_net(&net).ok().flatten()
        } else {
            None
        };
        let Some(rpc) = rpc_owned else {
            return false;
        };
        names_backend::account_nonce_rpc(&rpc, signer_b58)
            .is_some_and(|on_chain| on_chain > tx_nonce)
    }

    /// Status of a background wallet-folder send started with [`Self::wallet_send_start`]:
    /// `state` is `"running"` (with `tx_hash`, `signer`, `nonce`, `submitted_at` as soon as
    /// submitted), `"done"` (with `result`, exact direct-method reply), `"failed"` (with `result`,
    /// exact direct-method error reply), or `"idle"` when `job_id` is empty and there is neither a
    /// running send nor an undelivered finished send.
    /// Also accepts:
    /// - `"tx:<hash>"`: single-shot 6-block finality check for any submitted transaction hash.
    /// - `"detach:<job>"`: marks a waiting send detached ("Stop waiting here"), unlocking the app
    ///   while keeping the record alive to show its result if it lands and blocking duplicate
    ///   same-action sends until it lands or its nonce is used.
    /// - `"detached"`: returns `{ ok: true, jobs: [...] }` for all detached sends still watching or
    ///   newly landed.
    pub fn wallet_send_status(&mut self, job_id: &str) -> String {
        let trimmed = job_id.trim();
        if let Some(raw_job) = trimmed.strip_prefix("detach:") {
            let target = raw_job.trim();
            if target.is_empty() {
                return fail("job id is required");
            }
            if let Some(job) = self.wallet_send_jobs.get_mut(target) {
                job.detached = true;
                let tx_hash = job.state.lock().ok().and_then(|s| match &*s {
                    WalletSendState::Running { tx_hash, .. } => tx_hash.clone(),
                    _ => None,
                });
                let _ = pending_send::set_detached(&self.dir, target, tx_hash.as_deref(), true);
                return ok(json!({
                    "job": target,
                    "kind": job.kind,
                    "schedule_id": job.schedule_id,
                    "detached": true,
                    "tx_hash": tx_hash,
                }));
            }
            if let Some(job) = self.private_claim_jobs.get_mut(target) {
                job.detached = true;
                let tx_hash = job.state.lock().ok().and_then(|s| match &*s {
                    PrivateClaimState::Running { tx_hash, .. } => tx_hash.clone(),
                    _ => None,
                });
                let _ = pending_send::set_detached(&self.dir, target, tx_hash.as_deref(), true);
                return ok(json!({
                    "job": target,
                    "kind": "claim_private",
                    "schedule_id": job.schedule_id,
                    "detached": true,
                    "tx_hash": tx_hash,
                }));
            }
            return json!({
                "ok": false,
                "unknown": true,
                "error": "Unknown send job.",
            })
            .to_string();
        }
        if trimmed == "detached" {
            if self.wallet_open && !self.is_worker {
                self.resume_persisted_pending_sends();
            }
            let ws_keys: Vec<String> = self
                .wallet_send_jobs
                .iter()
                .filter(|(_, job)| job.detached && !job.detached_delivered)
                .map(|(k, _)| k.clone())
                .collect();
            let pc_keys: Vec<String> = self
                .private_claim_jobs
                .iter()
                .filter(|(_, job)| job.detached && !job.detached_delivered)
                .map(|(k, _)| k.clone())
                .collect();
            let mut jobs_out = Vec::new();
            for k in ws_keys {
                let raw = self.wallet_send_status(&k);
                if let Ok(mut val) = serde_json::from_str::<Value>(&raw) {
                    if val.get("ok").and_then(Value::as_bool) == Some(true) {
                        val["detached"] = json!(true);
                        let st = val.get("state").and_then(Value::as_str).unwrap_or("");
                        if st == "done" || st == "failed" {
                            if let Some(job) = self.wallet_send_jobs.get_mut(&k) {
                                job.detached_delivered = true;
                            }
                        }
                        jobs_out.push(val);
                    }
                }
            }
            for k in pc_keys {
                let raw = self.claim_private_status(&k);
                if let Ok(mut val) = serde_json::from_str::<Value>(&raw) {
                    if val.get("ok").and_then(Value::as_bool) == Some(true) {
                        val["kind"] = json!("claim_private");
                        val["detached"] = json!(true);
                        let st = val
                            .get("status")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        val["state"] = json!(st);
                        if st == "done" || st == "failed" {
                            if let Some(job) = self.private_claim_jobs.get_mut(&k) {
                                job.detached_delivered = true;
                            }
                        }
                        jobs_out.push(val);
                    }
                }
            }
            return ok(json!({ "jobs": jobs_out }));
        }
        // Lightweight single-shot finality check for any submitted transaction hash (used by
        // Names Wallet sends so they get the exact same 6-block finality wait and reorg recovery
        // as wallet-folder sends without changing the module's FFI contract).
        if let Some(raw_hash) = trimmed.strip_prefix("tx:") {
            let hash = raw_hash.trim();
            if hash.is_empty() {
                return fail("transaction hash is required");
            }
            return answer(|| {
                let depth = vesting_sdk::lez::TX_FINALITY_DEPTH;
                let outcome = if let Some(client) =
                    self.scan_client.as_deref().or(self.chain_client.as_ref())
                {
                    Self::check_tx_via_client(client, hash)
                } else {
                    let net = match &self.network {
                        Some(net) => net.clone(),
                        None => self.effective_network()?,
                    };
                    let via = if let Some(ref g) = self.guard {
                        g.url().to_string()
                    } else if !net.rpc.trim().is_empty() {
                        self.rpc_url(&net.rpc).unwrap_or_else(|_| net.rpc.clone())
                    } else {
                        String::new()
                    };
                    if via.trim().is_empty() {
                        return Ok(ok(json!({
                            "state": "unknown",
                            "tx_hash": hash,
                            "finality_depth": depth,
                            "final": false,
                        })));
                    }
                    Self::check_tx_on_chain(&via, hash)
                };
                match outcome {
                    vesting_sdk::lez::TxCheckOutcome::NotInBlock => Ok(ok(json!({
                        "state": "pending",
                        "tx_hash": hash,
                        "included_block": Value::Null,
                        "confirmations": 0,
                        "finality_depth": depth,
                        "final": false,
                    }))),
                    vesting_sdk::lez::TxCheckOutcome::InBlock {
                        block,
                        tip,
                        reverted,
                    } => {
                        let confirmations = vesting_sdk::lez::tx_confirmations(block, tip);
                        let is_final = vesting_sdk::lez::is_tx_final(block, tip);
                        let state = if is_final {
                            if reverted == Some(true) {
                                "reverted"
                            } else {
                                "final"
                            }
                        } else {
                            "included"
                        };
                        Ok(ok(json!({
                            "state": state,
                            "tx_hash": hash,
                            "included_block": block,
                            "tip": tip,
                            "confirmations": confirmations,
                            "finality_depth": depth,
                            "final": is_final,
                            "reverted": reverted,
                        })))
                    }
                    vesting_sdk::lez::TxCheckOutcome::TransientError => Ok(ok(json!({
                        "state": "unknown",
                        "tx_hash": hash,
                        "finality_depth": depth,
                        "final": false,
                    }))),
                }
            });
        }
        if trimmed.is_empty() && self.wallet_open && !self.is_worker {
            self.resume_persisted_pending_sends();
        }
        let key = if trimmed.is_empty() {
            let running_key = self
                .wallet_send_jobs
                .iter()
                .find(|(_, job)| {
                    !job.detached
                        && job
                            .state
                            .lock()
                            .map(|s| matches!(*s, WalletSendState::Running { .. }))
                            .unwrap_or(false)
                })
                .map(|(k, _)| k.clone());
            let picked = running_key.or_else(|| {
                self.wallet_send_jobs
                    .iter()
                    .filter(|(_, job)| {
                        !job.detached
                            && !job.refreshed_parent
                            && job
                                .state
                                .lock()
                                .map(|s| !matches!(*s, WalletSendState::Running { .. }))
                                .unwrap_or(true)
                    })
                    .max_by(|(ka, ja), (kb, jb)| {
                        let seq = |k: &str| {
                            k.strip_prefix("ws-")
                                .and_then(|n| n.parse::<u64>().ok())
                                .unwrap_or(0)
                        };
                        (ja.started_ms, seq(ka.as_str()), ka.as_str()).cmp(&(
                            jb.started_ms,
                            seq(kb.as_str()),
                            kb.as_str(),
                        ))
                    })
                    .map(|(k, _)| k.clone())
            });
            match picked {
                Some(k) => k,
                None => return ok(json!({ "state": "idle" })),
            }
        } else {
            trimmed.to_string()
        };
        let (
            kind,
            schedule_id,
            job_signer,
            job_def,
            job_owner,
            job_account,
            job_token_label,
            started_ms,
            needs_refresh,
            running_refresh,
            running_progress,
            snapshot,
        ) = {
            let Some(job) = self.wallet_send_jobs.get_mut(&key) else {
                return json!({
                    "ok": false,
                    "unknown": true,
                    "error": "Unknown send job.",
                })
                .to_string();
            };
            let (running_refresh, running_progress, snapshot) = match job.state.lock() {
                Ok(mut guard) => match &mut *guard {
                    WalletSendState::Running {
                        step,
                        steps,
                        step_label,
                        tx_hash,
                        signer,
                        nonce,
                        submitted_at,
                        included_block,
                        confirmations,
                        reorged_from,
                        needs_chain_refresh,
                    } => {
                        let refresh_flag = *needs_chain_refresh;
                        *needs_chain_refresh = false;
                        (
                            refresh_flag,
                            (
                                *step,
                                *steps,
                                step_label.clone(),
                                tx_hash.clone(),
                                signer.clone(),
                                *nonce,
                                *submitted_at,
                                *included_block,
                                *confirmations,
                                *reorged_from,
                            ),
                            None,
                        )
                    }
                    WalletSendState::Done(val) => (
                        false,
                        (None, None, None, None, None, None, None, None, None, None),
                        Some(Ok(val.clone())),
                    ),
                    WalletSendState::Failed(val) => (
                        false,
                        (None, None, None, None, None, None, None, None, None, None),
                        Some(Err(val.clone())),
                    ),
                },
                Err(_) => (
                    false,
                    (None, None, None, None, None, None, None, None, None, None),
                    Some(Err(json!({
                        "ok": false,
                        "error": "Sending the transaction stopped unexpectedly.",
                    }))),
                ),
            };
            let needs_refresh = snapshot.is_some() && !job.refreshed_parent;
            if needs_refresh {
                job.refreshed_parent = true;
            }
            (
                job.kind.clone(),
                job.schedule_id,
                job.signer.clone(),
                job.definition.clone(),
                job.owner.clone(),
                job.account.clone(),
                job.token_label.clone(),
                job.started_ms,
                needs_refresh,
                running_refresh,
                running_progress,
                snapshot,
            )
        };
        if needs_refresh {
            self.sync_after_worker();
            if let Some(sid) = schedule_id {
                self.mark_schedule_dirty(sid);
            }
        } else if running_refresh {
            self.forget_reads();
            if let Some(sid) = schedule_id {
                self.mark_schedule_dirty(sid);
            }
        }
        let elapsed_ms = now_epoch_ms().saturating_sub(started_ms);
        match snapshot {
            None => {
                let (
                    step,
                    steps,
                    step_label,
                    tx_hash,
                    running_signer,
                    nonce,
                    submitted_at,
                    included_block,
                    confirmations,
                    reorged_from,
                ) = running_progress;
                let mut reply = json!({
                    "job": key,
                    "kind": kind,
                    "schedule_id": schedule_id,
                    "state": "running",
                    "started_ms": started_ms,
                    "elapsed_ms": elapsed_ms,
                    "included_block": included_block,
                    "confirmations": confirmations,
                    "finality_depth": vesting_sdk::lez::TX_FINALITY_DEPTH,
                });
                if let Some(step) = step {
                    reply["step"] = json!(step);
                }
                if let Some(steps) = steps {
                    reply["steps"] = json!(steps);
                }
                if let Some(step_label) = step_label {
                    reply["step_label"] = json!(step_label);
                }
                if let Some(hash) = tx_hash {
                    reply["tx_hash"] = json!(hash);
                }
                if let Some(s) = running_signer.or(job_signer) {
                    reply["signer"] = json!(s);
                }
                if let Some(n) = nonce {
                    reply["nonce"] = json!(n);
                }
                if let Some(at) = submitted_at {
                    reply["submitted_at"] = json!(at);
                }
                if let Some(prev) = reorged_from {
                    reply["reorged_from"] = json!(prev);
                }
                if running_refresh {
                    reply["refresh_needed"] = json!(true);
                }
                if let Some(def) = job_def {
                    reply["definition"] = json!(def);
                }
                if let Some(o) = job_owner {
                    reply["owner"] = json!(o);
                }
                if let Some(a) = job_account {
                    reply["account"] = json!(a);
                }
                if let Some(l) = job_token_label {
                    reply["token_label"] = json!(l);
                }
                ok(reply)
            }
            Some(Ok(result)) => {
                let tx_hash = result
                    .get("tx_hash")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        result
                            .get("tx")
                            .and_then(|t| t.get("hash"))
                            .and_then(Value::as_str)
                    })
                    .map(str::to_string);
                let mut reply = json!({
                    "job": key,
                    "kind": kind,
                    "schedule_id": schedule_id,
                    "state": "done",
                    "started_ms": started_ms,
                    "elapsed_ms": elapsed_ms,
                    "result": result,
                });
                if let Some(h) = tx_hash {
                    reply["tx_hash"] = json!(h);
                }
                if let Some(def) = job_def {
                    reply["definition"] = json!(def);
                }
                if let Some(a) = job_account {
                    reply["account"] = json!(a);
                }
                if let Some(l) = job_token_label {
                    reply["token_label"] = json!(l);
                }
                ok(reply)
            }
            Some(Err(result)) => {
                let mut reply = json!({
                    "job": key,
                    "kind": kind,
                    "schedule_id": schedule_id,
                    "state": "failed",
                    "started_ms": started_ms,
                    "elapsed_ms": elapsed_ms,
                    "result": result,
                });
                if result.get("already_pending").and_then(Value::as_bool) == Some(true) {
                    reply["already_pending"] = json!(true);
                }
                ok(reply)
            }
        }
    }

    /// `Client::cancel`, by the schedule's cancel authority.
    pub fn cancel(&mut self, id: u64) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.routed(id, |m, id| m.cancel_here(id))
    }

    fn cancel_here(&mut self, id: u64) -> String {
        self.forget_reads();
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        answer(|| {
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            let schedule = self.schedule(id)?;
            let caller = schedule.cancel_authority;
            let token = schedule.token;
            let token_name = self.token_name(&token, None);
            match self.client()?.cancel(id, caller) {
                Ok((_, refund, _)) => {
                    self.mark_schedule_dirty(id);
                    Ok(ok(json!({
                        "refund": refund.to_string(),
                        "refund_display": display::amount_of_named(refund, &token, token_name.as_deref()),
                        "tx": self.tx(),
                    })))
                }
                Err(error) => Ok(sdk_fail(error)),
            }
        })
    }

    /// `Client::make_irrevocable`, by the schedule's cancel authority.
    pub fn make_irrevocable(&mut self, id: u64) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.routed(id, |m, id| m.make_irrevocable_here(id))
    }

    fn make_irrevocable_here(&mut self, id: u64) -> String {
        self.forget_reads();
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        answer(|| {
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            // The cancel authority, or the creator when the wallet holds only that (both may).
            let schedule = self.schedule(id)?;
            let mine = self.wallet_accounts()?;
            let holds = |c: AccountId| mine.iter().any(|a| !a.private && a.id == c);
            let caller = if !holds(schedule.cancel_authority) && holds(schedule.creator) {
                schedule.creator
            } else {
                schedule.cancel_authority
            };
            match self.client()?.make_irrevocable(id, caller) {
                Ok(_) => {
                    self.mark_schedule_dirty(id);
                    Ok(ok(json!({ "tx": self.tx() })))
                }
                Err(error) => Ok(sdk_fail(error)),
            }
        })
    }

    /// `Client::signal_milestone`, by the schedule's milestone authority.
    pub fn signal_milestone(&mut self, id: u64, index: u64) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.routed(id, |m, id| m.signal_milestone_here(id, index))
    }

    fn signal_milestone_here(&mut self, id: u64, index: u64) -> String {
        self.forget_reads();
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        answer(|| {
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            let schedule = self.schedule(id)?;
            let caller = schedule.milestone_authority;
            let token = schedule.token;
            let token_name = self.token_name(&token, None);
            match self.client()?.signal_milestone(id, caller, index as usize) {
                Ok((_, amount, _)) => {
                    self.mark_schedule_dirty(id);
                    Ok(ok(json!({
                        "amount": amount.to_string(),
                        "amount_display": display::amount_of_named(amount, &token, token_name.as_deref()),
                        "tx": self.tx(),
                    })))
                }
                Err(error) => Ok(sdk_fail(error)),
            }
        })
    }

    /// `Client::transfer_beneficiary`, by the schedule's beneficiary.
    pub fn transfer_beneficiary(&mut self, id: u64, new_beneficiary: &str) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.routed(id, |m, id| m.transfer_beneficiary_here(id, new_beneficiary))
    }

    fn transfer_beneficiary_here(&mut self, id: u64, new_beneficiary: &str) -> String {
        self.forget_reads();
        if let Err(e) = self.require_wallet_open() {
            return fail(e);
        }
        answer(|| {
            let _ = self.client()?;
            if !self.wallet_open {
                return Err(self
                    .require_wallet_open()
                    .err()
                    .unwrap_or_else(|| "Open a LEZ wallet folder first.".into()));
            }
            let caller = self.schedule(id)?.beneficiary;
            let (to, name) = self.resolve(new_beneficiary.trim())?;
            match self.client()?.transfer_beneficiary(id, caller, to) {
                Ok(_) => {
                    self.mark_schedule_dirty(id);
                    Ok(ok(json!({
                        "beneficiary": hex::encode(to), "name": name, "tx": self.tx(),
                    })))
                }
                Err(error) => Ok(sdk_fail(error)),
            }
        })
    }

    /// Parse a schedule code input: accepts a bare schedule address (old codes) or
    /// `<schedule_addr> token:<token_id>` (new token schedule share codes).
    fn parse_schedule_code_input(raw: &str) -> (&str, Option<&str>) {
        let trimmed = raw.trim();
        let mut parts = trimmed.split_whitespace();
        let first = parts.next().unwrap_or("");
        let mut token = None;
        for part in parts {
            if let Some(rest) = part
                .strip_prefix("token:")
                .or_else(|| part.strip_prefix("TOKEN:"))
                .or_else(|| part.strip_prefix("token="))
                .or_else(|| part.strip_prefix("TOKEN="))
            {
                if !rest.is_empty() {
                    token = Some(rest);
                }
            }
        }
        (first, token)
    }

    /// Build one `list()`-format schedule row from an already-decoded [`Schedule`] with zero
    /// extra RPC calls (uses cached `token_names`, `display::listed`, `last_accounts`, and `book`).
    fn imported_schedule_row(
        &self,
        id: u64,
        account: AccountId,
        schedule: &Schedule,
        net: &Network,
        earlier_local: Option<u64>,
        chain_id: Option<u64>,
    ) -> (Value, u64, serde_json::Map<String, Value>) {
        let now = self.last_chain_now.unwrap_or_else(now_epoch_ms);
        let mine: Vec<AccountId> = if self.names_mode() {
            self.names_accounts.iter().map(|a| a.id).collect()
        } else {
            self.last_accounts.iter().map(|a| a.id).collect()
        };
        let mut labels = serde_json::Map::new();
        for who in [
            schedule.creator,
            schedule.beneficiary,
            schedule.cancel_authority,
            schedule.milestone_authority,
        ] {
            if let Some(name) = self.book.label(&who) {
                labels.insert(hex::encode(who), json!(name));
            }
        }
        let token_name = if schedule.token == [0u8; 32] {
            None
        } else {
            display::listed(&schedule.token)
                .map(|t| t.symbol)
                .or_else(|| self.token_names.get(&schedule.token).cloned())
        };
        let mut row = wire::schedule_json_named(id, schedule, now, token_name.as_deref());
        row["address"] = json!(hex::encode(account));
        row["address_base58"] = json!(b58(&account));
        row["chain_id"] = json!(chain_id);
        row["mine"] = json!({
            "beneficiary": mine.contains(&schedule.beneficiary),
            "creator": mine.contains(&schedule.creator),
            "cancel_authority": mine.contains(&schedule.cancel_authority),
            "milestone_authority": mine.contains(&schedule.milestone_authority),
        });
        mark_deployment(&mut row, net, earlier_local);
        (row, now, labels)
    }

    /// Repair any schedule addresses that were mistakenly assigned numeric ids (e.g. `Schedule 0`)
    /// in `vesting-names-ids*.json` while no signer was connected (read-only mode). Any address
    /// already present in the read-only scan is pruned from the Names id map on load so it shows
    /// cleanly as an unnumbered read-only schedule (`id = base58`).
    fn repair_readonly_id_maps(&mut self, own: &Network) {
        self.repair_readonly_id_map_here(own, discover::STATE_FILE);
        for earlier in self.earlier_networks(own) {
            let Some(program) = earlier.program else {
                continue;
            };
            let file = discover::earlier_state_file(&program);
            let net = earlier.clone();
            let _ = self.on_earlier(earlier, |m| {
                m.repair_readonly_id_map_here(&net, &file);
            });
        }
    }

    fn repair_readonly_id_map_here(&mut self, dep: &Network, scan_file: &str) {
        let Some(program) = dep.program else {
            return;
        };
        let state = discover::ScanState::load_from(&self.dir, scan_file).filter(|s| {
            s.program == b58(&program)
                && (dep.chain_id.is_empty() || dep.chain_id == s.chain_id)
                && (dep.zone_id.is_empty() || dep.zone_id == s.zone_id)
        });
        let Some(state) = state else {
            return;
        };
        if state.schedules.is_empty() {
            return;
        }
        let scanned_hex: std::collections::BTreeSet<String> = state
            .schedules
            .keys()
            .filter_map(|addr_b58| discover::parse_b58(addr_b58).map(hex::encode))
            .collect();
        if scanned_hex.is_empty() {
            return;
        }
        if let Some(client) = self.client.as_mut() {
            if let AppBackend::Names(backend) = client.backend_mut() {
                let _ = backend.prune_accounts(&scanned_hex);
            }
        }
    }

    /// Build a read-only schedule row (no local numeric id: `id = address_base58`, `read_only = true`).
    fn readonly_imported_row(
        &self,
        account: AccountId,
        schedule: &Schedule,
        net: &Network,
        is_earlier: bool,
        chain_id: Option<u64>,
        claimed_seen_block: Option<u64>,
        tip: u64,
    ) -> (Value, u64, serde_json::Map<String, Value>) {
        let (mut row, now, labels) =
            self.imported_schedule_row(0, account, schedule, net, None, chain_id);
        row["id"] = json!(b58(&account));
        row["read_only"] = json!(true);
        attach_claim_finality_fallback(&mut row, schedule, claimed_seen_block, tip);
        if is_earlier {
            row["earlier"] = json!(true);
        }
        (row, now, labels)
    }

    /// Look up `account` in the saved read-only `ScanState` files without mutating any id map.
    fn find_in_readonly_scan(
        &self,
        own: &Network,
        account: &AccountId,
    ) -> Option<(Schedule, Network, bool, Option<u64>, Option<u64>, u64)> {
        let addr_b58 = b58(account);
        let mut deployments: Vec<(Network, String, bool)> =
            vec![(own.clone(), discover::STATE_FILE.to_string(), false)];
        for earlier in self.earlier_networks(own) {
            if let Some(program) = earlier.program {
                deployments.push((earlier, discover::earlier_state_file(&program), true));
            }
        }
        for (dep, file, is_earlier) in deployments {
            let state = discover::ScanState::load_from(&self.dir, &file).filter(|s| {
                dep.program.map(|p| b58(&p)) == Some(s.program.clone())
                    && (dep.chain_id.is_empty() || dep.chain_id == s.chain_id)
                    && (dep.zone_id.is_empty() || dep.zone_id == s.zone_id)
            });
            let Some(state) = state else {
                continue;
            };
            let canonical_b58 = dep.token_program.map(|p| b58(&p));
            if let Some(known) = state.schedules.get(&addr_b58) {
                if known.is_canonical(canonical_b58.as_deref()) {
                    if let Some(schedule) = known.decoded() {
                        return Some((
                            schedule,
                            dep,
                            is_earlier,
                            known.effective_chain_id(),
                            known.claimed_seen_block,
                            state.tip,
                        ));
                    }
                }
            }
        }
        None
    }

    /// Give an on-chain schedule account (made elsewhere) a local id, so its beneficiary sees it.
    /// Accepts either a bare schedule address (old codes) or `<schedule> token:<token_id>`.
    /// A schedule of an earlier deployment gets that deployment's id (`earlier`, `number`,
    /// `program`); the network's own program is tried first.
    /// Includes the immediate `schedule` row built from the imported state (zero extra RPC calls)
    /// so the UI inserts it into the list at once before confirming from the chain.
    pub fn import_schedule(&mut self, account: &str) -> String {
        if self.wallet_job_running() {
            return self.fail_wallet_busy();
        }
        self.forget_reads();
        answer(|| {
            let (sched_part, hinted_token) = Self::parse_schedule_code_input(account);
            let (account, _) = self.resolve(sched_part)?;
            let hinted_token = hinted_token.map(str::to_string);
            let mine = self.wallet_account_ids().unwrap_or_default();

            // Read-only mode (no signer connected): if the schedule is already in the read-only
            // scanned list, never mutate the Names id map (which would assign bogus numeric id 0).
            if mine.is_empty() && self.names_mode() {
                let _ = self.client()?;
                let own = self.network.clone().ok_or("not connected")?;
                if let Some((schedule, dep, is_earlier, chain_id, claimed_seen_block, tip)) =
                    self.find_in_readonly_scan(&own, &account)
                {
                    let (row, now, labels) = self.readonly_imported_row(
                        account,
                        &schedule,
                        &dep,
                        is_earlier,
                        chain_id,
                        claimed_seen_block,
                        tip,
                    );
                    let mut reply = json!({
                        "id": b58(&account),
                        "chain_id": chain_id,
                        "address_base58": b58(&account),
                        "read_only": true,
                        "already_in_list": true,
                        "earlier": is_earlier,
                        "program": dep.program.map(|p| b58(&p)),
                        "schedule": row,
                        "time": now,
                    });
                    if let Some(tok) = hinted_token {
                        reply["token_base58"] = json!(tok);
                    }
                    if !labels.is_empty() {
                        reply["names"] = Value::Object(labels);
                    }
                    return Ok(ok(reply));
                }
            }

            let already_here = self.client()?.backend().schedule_id(&account).is_some();
            let refused = match self
                .client()?
                .backend_mut()
                .import_account_with_state(account)
            {
                Ok((id, imported_state)) => {
                    let chain_id = self.client()?.backend().schedule_chain_id(id).or_else(|| {
                        self.network
                            .as_ref()
                            .and_then(|own| self.find_in_readonly_scan(own, &account))
                            .and_then(|(_, _, _, cid, _, _)| cid)
                    });
                    let mut reply = json!({
                        "id": id,
                        "chain_id": chain_id,
                        "address_base58": b58(&account),
                        "already_in_list": already_here,
                    });
                    if let Some(tok) = hinted_token {
                        reply["token_base58"] = json!(tok);
                    }
                    if let (Some(state), Some(net)) = (imported_state, self.network.clone()) {
                        let (row, now, labels) =
                            self.imported_schedule_row(id, account, &state, &net, None, chain_id);
                        reply["schedule"] = row;
                        reply["time"] = json!(now);
                        if !labels.is_empty() {
                            reply["names"] = Value::Object(labels);
                        }
                    }
                    return Ok(ok(reply));
                }
                Err(error) => error,
            };
            let own = self.network.clone().ok_or("not connected")?;
            for (slot, earlier) in self.earlier_networks(&own).into_iter().enumerate() {
                let program = earlier.program;
                let dep_net = earlier.clone();
                let (already_earlier, imported, earlier_chain_id) =
                    self.on_earlier(earlier, |m| {
                        let already = m.client()?.backend().schedule_id(&account).is_some();
                        let res = m.client()?.backend_mut().import_account_with_state(account);
                        let cid = match &res {
                            Ok((local, _)) => m.client()?.backend().schedule_chain_id(*local),
                            Err(_) => None,
                        };
                        Ok::<_, String>((already, res, cid))
                    })??;
                if let Ok((local, imported_state)) = imported {
                    let chain_id = earlier_chain_id.or_else(|| {
                        self.find_in_readonly_scan(&own, &account)
                            .and_then(|(_, _, _, cid, _, _)| cid)
                    });
                    let ext_id = earlier_id(slot, local);
                    let mut reply = json!({
                        "id": ext_id,
                        "chain_id": chain_id,
                        "number": local,
                        "earlier": true,
                        "already_in_list": already_earlier,
                        "program": program.map(|p| b58(&p)),
                        "address_base58": b58(&account),
                    });
                    if let Some(tok) = hinted_token {
                        reply["token_base58"] = json!(tok);
                    }
                    if let Some(state) = imported_state {
                        let (row, now, labels) = self.imported_schedule_row(
                            ext_id,
                            account,
                            &state,
                            &dep_net,
                            Some(local),
                            chain_id,
                        );
                        reply["schedule"] = row;
                        reply["time"] = json!(now);
                        if !labels.is_empty() {
                            reply["names"] = Value::Object(labels);
                        }
                    }
                    return Ok(ok(reply));
                }
            }
            Err(refused)
        })
    }

    /// The accounts Names Wallet gave this app, as the app read them there: a JSON array of
    /// `{account: "Public/<id>" | "Private/<id>", account_kind, balance}` (`granted_accounts`
    /// with `account_balances`). They decide which schedules are "yours" and who claims.
    pub fn set_accounts(&mut self, input: &str) -> String {
        answer(|| {
            let rows: Vec<Value> =
                serde_json::from_str(input).map_err(|e| format!("invalid JSON: {e}"))?;
            let mut accounts = Vec::new();
            for row in rows {
                let text = row.get("account").and_then(Value::as_str).unwrap_or("");
                let id = names::parse_address(text)
                    .ok_or_else(|| format!("'{text}' is not an account"))?;
                let private = text.starts_with("Private/")
                    || row.get("account_kind").and_then(Value::as_str) == Some("private");
                let balance = row
                    .get("balance")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|b| !b.is_empty())
                    .and_then(|b| b.parse::<u128>().ok());
                accounts.push(WalletAccount {
                    id,
                    private,
                    balance,
                });
            }
            self.names_accounts = accounts.clone();
            self.last_accounts = accounts.clone();
            self.accounts_cache = None;
            self.session_discovered.clear();
            if let Some(AppBackend::Names(backend)) = self.client.as_mut().map(|c| c.backend_mut())
            {
                backend.set_accounts(accounts.clone());
            }
            for client in self.earlier.values_mut() {
                if let AppBackend::Names(backend) = client.backend_mut() {
                    backend.set_accounts(accounts.clone());
                }
            }
            Ok(ok(json!({ "accounts": accounts.len() })))
        })
    }

    /// The Names Wallet `propose_call` arguments that claim schedule `id` publicly for its
    /// beneficiary, one of the accounts Names gave: `{program, accounts_json, instruction_hex,
    /// summary, amount, amount_display, caller, is_token}`. Names Wallet signs it once the person
    /// approves. A token schedule needs Names Wallet 0.21 (`call_reaches_tokens`); when the
    /// beneficiary has no holding of the token yet, the answer is `{needs_holding: true, setup:
    /// {program, accounts_json, instruction_hex, summary}, token_name, ...}` instead: the holding
    /// set-up to approve first, after which the claim is asked for again.
    pub fn claim_call(&mut self, id: u64) -> String {
        self.routed(id, |m, id| m.claim_call_here(id))
    }

    fn claim_call_here(&mut self, id: u64) -> String {
        answer(|| self.claim_call_answer(id, None))
    }

    /// [`Self::claim_call`] paying `to` (Vest 0.9.3): another public account Names Wallet shared
    /// with Vest ("Public/<base58>", base58 or hex), instead of the beneficiary's own. The
    /// beneficiary still signs; the token holding checked (and set up when missing) is `to`'s,
    /// whose own approval the set-up needs.
    pub fn claim_call_to(&mut self, id: u64, to: &str) -> String {
        self.routed(id, |m, id| m.claim_call_to_here(id, to))
    }

    fn claim_call_to_here(&mut self, id: u64, to: &str) -> String {
        answer(|| {
            let to_text = to.trim();
            if to_text.is_empty() {
                return Err("choose the account to receive this claim".into());
            }
            if to_text.starts_with("Private/") {
                return Err("that is a private account: claim privately to it instead".into());
            }
            let to_id = names::parse_address(to_text)
                .ok_or_else(|| format!("'{to_text}' is not an account"))?;
            self.claim_call_answer(id, Some(to_id))
        })
    }

    /// Derive the deterministic fixed token account (ATA PDA) for `(schedule.beneficiary,
    /// schedule.token)` under this deployment's verified canonical token program and configured
    /// ATA program. Returns `None` for native LEZ schedules or if ATA/canonical config is absent.
    fn beneficiary_fixed_token_account(&self, schedule: &Schedule) -> Option<AccountId> {
        if schedule.token == [0u8; 32] {
            return None;
        }
        let AppBackend::Names(backend) = self.client.as_ref()?.backend() else {
            return None;
        };
        let ata_prog = backend.ata_program()?;
        let tok_prog = backend.canonical_token_program().ok()?;
        let (ata, _seed) = vesting_sdk::lez::derive_token_account(
            ata_prog,
            tok_prog,
            schedule.beneficiary,
            schedule.token,
        );
        Some(ata)
    }

    /// The answer of `claim_call` (`to`: None) and `claim_call_to`.
    fn claim_call_answer(&mut self, id: u64, to: Option<AccountId>) -> Result<String, String> {
        if !self.names_mode() {
            return Err(
                "claim_call is for Names Wallet; this module signs with a wallet folder".into(),
            );
        }
        let mine = self.wallet_accounts()?;
        if let Some(to_id) = to {
            let to_is_shared_public = mine.iter().any(|a| !a.private && a.id == to_id);
            if !to_is_shared_public {
                let has_shared_public = mine.iter().any(|a| !a.private);
                let has_ata_program = matches!(
                    self.client.as_ref().map(|c| c.backend()),
                    Some(AppBackend::Names(b)) if b.ata_program().is_some()
                );
                if !has_shared_public || !has_ata_program {
                    return Err(
                        "that account hasn't been shared with Vest: share it in Names Wallet first"
                            .into(),
                    );
                }
            }
        }
        let schedule = self.schedule(id)?;
        let beneficiary_shared = mine
            .iter()
            .any(|a| !a.private && a.id == schedule.beneficiary);
        if let Some(to_id) = to {
            let to_is_shared_public = mine.iter().any(|a| !a.private && a.id == to_id);
            if !to_is_shared_public {
                let to_is_beneficiary_fixed = beneficiary_shared
                    && self
                        .beneficiary_fixed_token_account(&schedule)
                        .is_some_and(|ata| ata == to_id);
                if !to_is_beneficiary_fixed {
                    return Err(
                        "that account hasn't been shared with Vest: share it in Names Wallet first"
                            .into(),
                    );
                }
            }
        }
        if !beneficiary_shared {
            return Err("this schedule pays an account Names Wallet hasn't shared with Vest: connect that account in Names Wallet".into());
        }
        let to = to.unwrap_or(schedule.beneficiary);
        let Some(AppBackend::Names(backend)) = self.client.as_ref().map(|c| c.backend()) else {
            return Err("not connected".into());
        };
        let mut call = backend.claim_call_to(id, schedule.beneficiary, to)?;
        let amount: u128 = call["amount"].as_str().unwrap_or("0").parse().unwrap_or(0);
        let token_program = call["token_program"]
            .as_str()
            .and_then(names::parse_address);
        let token_name = if call["is_token"] == true {
            self.token_name(&schedule.token, token_program)
        } else {
            None
        };
        let shown = display::amount_of_named(amount, &schedule.token, token_name.as_deref());
        let code = short_code(call["schedule_address_base58"].as_str().unwrap_or(""));
        call["amount_display"] = json!(shown);
        call["token_name"] = json!(token_name);
        let resolved_to_b58 = call["to"]
            .as_str()
            .unwrap_or("")
            .trim_start_matches("Public/")
            .to_string();
        if call["needs_holding"] == true {
            let token_shown = token_name
                .clone()
                .unwrap_or_else(|| format!("token {}", short_code(&b58(&schedule.token))));
            call["setup"]["summary"] = if call["needs_ata"] == true {
                json!(format!(
                    "Set up your {token_shown} account ({}), so it can receive {shown} from Vest schedule {code}",
                    short_code(&resolved_to_b58)
                ))
            } else if to == schedule.beneficiary {
                json!(format!(
                    "Set up a {token_shown} holding on this account, so it can receive {shown} from Vest schedule {code}"
                ))
            } else {
                json!(format!(
                    "Set up a {token_shown} holding on your account {}, so it can receive {shown} from Vest schedule {code}: approve as that account",
                    self.book.display(&to)
                ))
            };
            call["summary"] = call["setup"]["summary"].clone();
            return Ok(ok(call));
        }
        let dest_is_beneficiary = call["to_hex"]
            .as_str()
            .and_then(names::parse_address)
            .is_none_or(|d| d == schedule.beneficiary);
        call["summary"] = if dest_is_beneficiary {
            json!(format!(
                "Claim {shown} from Vest schedule {code} to this account"
            ))
        } else {
            let dest_label = call["to_hex"]
                .as_str()
                .and_then(names::parse_address)
                .map(|d| self.book.display(&d))
                .unwrap_or_else(|| short_code(&resolved_to_b58));
            json!(format!(
                "Claim {shown} from Vest schedule {code} to your account {dest_label}"
            ))
        };
        Ok(ok(call))
    }

    /// The Names Wallet `propose_private_call` arguments that claim schedule `id` privately into
    /// `private_account` (a shared private account of the wallet): `{account, call, summary,
    /// amount, amount_display, caller, caller_hex, schedule_address, as_of, token, is_token,
    /// disclosure}`. Supports both native-LEZ and token schedules.
    pub fn private_claim_call(&mut self, id: u64, private_account: &str) -> String {
        self.routed(id, |m, id| m.private_claim_call_here(id, private_account))
    }

    fn private_claim_call_here(&mut self, id: u64, private_account: &str) -> String {
        answer(|| {
            if !self.names_mode() {
                return Err(
                    "private_claim_call is for Names Wallet; this module signs with a wallet folder"
                        .into(),
                );
            }
            let private_text = private_account.trim();
            if private_text.is_empty() {
                return Err("choose a private account to receive this claim".into());
            }
            if private_text.starts_with("Public/") {
                return Err("a private claim needs a private account, not a public one".into());
            }
            let private_id = names::parse_address(private_text)
                .ok_or_else(|| format!("'{private_text}' is not a private account"))?;
            let schedule = self.schedule(id)?;
            let mine = self.wallet_accounts()?;
            if !mine
                .iter()
                .any(|a| !a.private && a.id == schedule.beneficiary)
            {
                return Err("this schedule pays an account Names Wallet hasn't shared with Vest: connect that account in Names Wallet".into());
            }
            if !mine.iter().any(|a| a.private && a.id == private_id) {
                if mine.iter().any(|a| !a.private && a.id == private_id) {
                    return Err(
                        "that account is public; choose a private account shared by Names Wallet"
                            .into(),
                    );
                }
                return Err("that private account hasn't been shared with Vest: share a private account in Names Wallet".into());
            }
            let mut call = {
                let Some(AppBackend::Names(backend)) = self.client.as_ref().map(|c| c.backend())
                else {
                    return Err("not connected".into());
                };
                backend.private_claim_call(id, schedule.beneficiary, private_id)?
            };
            let amount: u128 = call["amount"].as_str().unwrap_or("0").parse().unwrap_or(0);
            let token_id: AccountId = call["token"]
                .as_str()
                .and_then(|h| hex::decode(h).ok())
                .and_then(|b| b.try_into().ok())
                .unwrap_or(schedule.token);
            let token_program: Option<AccountId> = call["token_program"]
                .as_str()
                .and_then(|h| hex::decode(h).ok())
                .and_then(|b| b.try_into().ok());
            let token_name = self.token_name(&token_id, token_program);
            let shown = display::amount_of_named(amount, &token_id, token_name.as_deref());
            let beneficiary_shown = self.book.display(&schedule.beneficiary);
            let private_shown = call["account"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("Private/{}", b58(&private_id)));
            let code = short_code(call["schedule_address_base58"].as_str().unwrap_or(""));
            call["amount_display"] = json!(shown);
            call["token_name"] = json!(token_name);
            call["summary"] = json!(format!(
                "Claim {shown} from Vest schedule {code} to a private account"
            ));
            call["disclosure"] = json!(vesting_sdk::words::privacy_disclosure(
                &shown,
                &beneficiary_shown,
                id,
                &private_shown,
            ));
            Ok(ok(call))
        })
    }

    /// Check the fee `quote` block Names Wallet returned for schedule `id`'s private claim:
    /// `{lines, covered, short_by, action, disclosure, ...}`. Uses `FeeEstimate::needed()` /
    /// `covered()` with `FeePayer::Caller` and the shared `vesting_sdk::words` phrasing.
    pub fn private_claim_check(&mut self, id: u64, quote_json: &str) -> String {
        self.routed(id, |m, id| m.private_claim_check_here(id, quote_json))
    }

    fn private_claim_check_here(&mut self, id: u64, quote_json: &str) -> String {
        answer(|| {
            let quote: Value =
                serde_json::from_str(quote_json).map_err(|e| format!("invalid quote JSON: {e}"))?;
            if !quote.is_object() {
                return Err("quote must be a JSON object".into());
            }
            let optional_amount = |field: &str| -> Result<Option<u128>, String> {
                match quote.get(field) {
                    None | Some(Value::Null) => Ok(None),
                    Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
                    other => wire::amount(other, field).map(Some),
                }
            };
            let fee_about = optional_amount("fee_about")?.unwrap_or(0);
            let reserve = optional_amount("reserve")?.unwrap_or(fee_about);
            let fee_at_most =
                optional_amount("fee_at_most")?.unwrap_or_else(|| reserve.max(fee_about));
            let quote_balance = optional_amount("payer_balance")?;

            let schedule = self.schedule(id)?;
            let shared_balance = self
                .wallet_accounts()
                .unwrap_or_default()
                .into_iter()
                .find(|a| !a.private && a.id == schedule.beneficiary)
                .and_then(|a| a.balance);
            let available = quote_balance.or(shared_balance);

            let reverts_flag = quote.get("reverts").and_then(Value::as_bool) == Some(true)
                || quote.get("refusal").and_then(Value::as_str) == Some("reverts");
            let revert_reason = quote
                .get("revert_reason")
                .and_then(Value::as_str)
                .or_else(|| quote.get("reason").and_then(Value::as_str))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| reverts_flag.then(|| "the claim reverted".to_string()));
            let reverts = reverts_flag || revert_reason.is_some();

            let estimate = vesting_sdk::FeeEstimate {
                fee: fee_about,
                reserve,
                payer: FeePayer::Caller,
                available,
                revert_reason: revert_reason.clone(),
            };
            let need = estimate.needed();
            let (fee_ok, short_by) = match available {
                Some(have) => (have >= need, need.saturating_sub(have)),
                None => {
                    let q_short = optional_amount("short_by")?.unwrap_or(0);
                    let q_cov = quote
                        .get("covered")
                        .and_then(Value::as_bool)
                        .unwrap_or(q_short == 0);
                    (q_cov && q_short == 0, q_short)
                }
            };
            let refusal = quote
                .get("refusal")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let refused =
                quote.get("refused").and_then(Value::as_bool) == Some(true) || refusal.is_some();
            let covered = fee_ok && !reverts && !refused;

            let beneficiary_label = self.book.display(&schedule.beneficiary);
            let payer = quote
                .get("payer")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Public/{}", b58(&schedule.beneficiary)));

            let action = if reverts {
                format!(
                    "The network would refuse this claim: {}. Nothing was sent.",
                    revert_reason.as_deref().unwrap_or("the claim reverted")
                )
            } else if !fee_ok || refusal.as_deref() == Some("fee_short") {
                match (available, short_by > 0) {
                    (Some(have), true) => format!(
                        "Add at least {} to {} (it holds {}; the fee reserves {}), then Check claim again.",
                        display::amount(short_by),
                        beneficiary_label,
                        display::amount(have),
                        display::amount(need),
                    ),
                    (None, true) => format!(
                        "Add at least {} to {}, then Check claim again.",
                        display::amount(short_by),
                        beneficiary_label,
                    ),
                    _ => format!("Add LEZ to {}, then Check claim again.", beneficiary_label),
                }
            } else if refused {
                match refusal.as_deref() {
                    Some("over_max_fee") => {
                        "The network fee is above Vest's safety limit. Try again later when fees are lower. Nothing was sent.".to_string()
                    }
                    Some("signer_debit") => {
                        "This claim would take more than the fee from your public account, so Names Wallet refused it. Nothing was sent.".to_string()
                    }
                    _ => "Names Wallet refused this claim. Nothing was sent.".to_string(),
                }
            } else {
                String::new()
            };

            let summary = PreClaimSummary {
                schedule: id,
                claimable: 0,
                estimated_fee: estimate.fee,
                fee: Some(estimate.clone()),
                fee_covered: estimate.covered(),
                next_unlock: None,
                destination_kind: AccountKind::Private,
            };
            let lines = vesting_sdk::words::fee_lines(&summary);

            let amount_shown = quote
                .get("amount_display")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    optional_amount("amount").ok().flatten().map(|a| {
                        let token_name = self.token_name(&schedule.token, None);
                        display::amount_of_named(a, &schedule.token, token_name.as_deref())
                    })
                })
                .unwrap_or_else(|| "the vested amount".to_string());
            let destination = quote
                .get("account")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("your private account");
            let disclosure = vesting_sdk::words::privacy_disclosure(
                &amount_shown,
                &beneficiary_label,
                id,
                destination,
            );

            Ok(ok(json!({
                "lines": lines,
                "fee_about": fee_about.to_string(),
                "fee_about_display": display::amount(fee_about),
                "fee_at_most": fee_at_most.to_string(),
                "fee_at_most_display": display::amount(fee_at_most),
                "reserve": reserve.to_string(),
                "reserve_display": display::amount(reserve),
                "needed": need.to_string(),
                "needed_display": display::amount(need),
                "available": available.map(|v| v.to_string()),
                "available_display": available.map(display::amount),
                "payer": payer,
                "covered": covered,
                "fee_covered": estimate.covered(),
                "short_by": short_by.to_string(),
                "short_by_display": display::amount(short_by),
                "reverts": reverts,
                "revert_reason": revert_reason,
                "refused": refused,
                "refusal": refusal,
                "action": action,
                "disclosure": disclosure,
            })))
        })
    }

    /// Names Wallet only: the first of `candidates` that is a public account Names Wallet shared
    /// with Vest (the account the person must then choose in the Names prompt).
    fn names_caller(&mut self, candidates: &[AccountId], role: &str) -> Result<AccountId, String> {
        let mine = self.wallet_accounts()?;
        candidates
            .iter()
            .copied()
            .find(|c| mine.iter().any(|a| !a.private && a.id == *c))
            .ok_or_else(|| {
                format!("this needs the schedule's {role}, an account Names Wallet hasn't shared with Vest: connect that account in Names Wallet")
            })
    }

    fn names_backend(&mut self) -> Result<&names_backend::NamesBackend, String> {
        match self.client()?.backend() {
            AppBackend::Names(backend) => Ok(backend),
            #[allow(unreachable_patterns)]
            _ => Err("not connected to Names Wallet".into()),
        }
    }

    /// The Names Wallet `propose_call` arguments that create one native-LEZ or token schedule
    /// (the same JSON object as `create`, plus optional `sponsor_deposit` and `sponsor_per_claim`
    /// in LEZ base units for token schedules; accounts may be names): `{program, programs,
    /// accounts_json, instruction_hex, summary, amount, amount_display, caller, schedule_address,
    /// schedule_address_hex, is_token, token, token_base58, token_name, token_program,
    /// sponsor_deposit, sponsor_deposit_display, sponsor_per_claim, sponsor_per_claim_display,
    /// resolved}`. `caller` (the creator) is the account to choose in the Names prompt. Once the
    /// request is `done`, `import_schedule(schedule_address)` gives the schedule its local id.
    pub fn create_call(&mut self, input: &str) -> String {
        self.forget_reads();
        answer(|| {
            if !self.names_mode() {
                return Err(
                    "create_call is for Names Wallet; this module signs with a wallet folder"
                        .into(),
                );
            }
            // New schedules go to the network's own Vest program, never an earlier one.
            self.refuse_create_on_earlier()?;
            let mut row: Value =
                serde_json::from_str(input).map_err(|e| format!("invalid JSON: {e}"))?;
            let mut resolved = Vec::new();
            self.resolve_fields(&mut row, &mut resolved)?;
            let params = wire::create_params(&row)?;
            let sponsor = wire::sponsor(&row)?;
            self.names_caller(&[params.creator], "creator")?;
            let (total, beneficiary, token) = (params.total, params.beneficiary, params.token);
            let nonce = names_backend::random_nonce()?;
            let cached_name = self.token_names.get(&token).cloned();
            let backend = self.names_backend()?;
            let mut call = backend.create_call(params, nonce, sponsor, cached_name.as_deref())?;
            let token_name = call["token_name"].as_str().map(str::to_string);
            if let Some(ref name) = token_name {
                self.token_names.insert(token, name.clone());
            }
            let shown = display::amount_of_named(total, &token, token_name.as_deref());
            if call["is_token"] == true {
                // The profile's symbol for a token it lists ("TKNA", not "Token A").
                call["token_name"] = json!(display::token_label(&token, token_name.as_deref()));
            }
            let to = resolved
                .iter()
                .find(|r| r["account"] == hex::encode(beneficiary))
                .and_then(|r| r["name"].as_str().map(str::to_string))
                .unwrap_or_else(|| b58(&beneficiary));
            let code = short_code(call["schedule_address"].as_str().unwrap_or(""));
            call["amount_display"] = json!(shown);
            call["beneficiary_base58"] = json!(b58(&beneficiary));
            call["sponsor_deposit_display"] = json!(sponsor.map(|sp| display::amount(sp.deposit)));
            call["sponsor_per_claim_display"] =
                json!(sponsor.map(|sp| display::amount(sp.per_claim)));
            let summary = match sponsor {
                Some(sp) => format!(
                    "Create a Vest schedule ({code}): {shown} from this account, vesting to {to}, plus {} fee float ({} per claim)",
                    display::amount(sp.deposit),
                    display::amount(sp.per_claim),
                ),
                None => format!(
                    "Create a Vest schedule ({code}): {shown} from this account, vesting to {to}"
                ),
            };
            call["summary"] = json!(summary);
            call["resolved"] = json!(resolved);
            Ok(ok(call))
        })
    }

    fn op_call(
        &mut self,
        id: u64,
        op: names_backend::NamesOp,
        candidates: impl FnOnce(&Schedule) -> Vec<AccountId>,
        role: &str,
        summary: impl FnOnce(&str, &str) -> String,
    ) -> String {
        self.forget_reads();
        answer(|| {
            if !self.names_mode() {
                return Err(
                    "this call is for Names Wallet; this module signs with a wallet folder".into(),
                );
            }
            let schedule = self.schedule(id)?;
            let caller = self.names_caller(&candidates(&schedule), role)?;
            let mut call = self.names_backend()?.op_call(id, caller, &op)?;
            let amount: u128 = call["amount"].as_str().unwrap_or("0").parse().unwrap_or(0);
            let token_name = self.token_names.get(&schedule.token).map(String::as_str);
            let shown = display::amount_of_named(amount, &schedule.token, token_name);
            let code = short_code(call["schedule_address"].as_str().unwrap_or(""));
            call["amount_display"] = json!(shown);
            call["summary"] = json!(summary(&shown, &code));
            Ok(ok(call))
        })
    }

    /// `propose_call` arguments that cancel schedule `id` (its cancel authority signs; what has
    /// not vested goes back to the creator, `amount`). Reply as `create_call`'s, without the
    /// schedule fields beyond `schedule_address`.
    pub fn cancel_call(&mut self, id: u64) -> String {
        self.routed(id, |m, id| m.cancel_call_here(id))
    }

    fn cancel_call_here(&mut self, id: u64) -> String {
        self.op_call(
            id,
            names_backend::NamesOp::Cancel,
            |s| vec![s.cancel_authority],
            "cancel authority",
            |amount, code| {
                format!(
                    "Cancel Vest schedule {code}: {amount} not yet vested goes back to its creator"
                )
            },
        )
    }

    /// `propose_call` arguments that make schedule `id` irrevocable (its cancel authority or
    /// creator signs).
    pub fn irrevocable_call(&mut self, id: u64) -> String {
        self.routed(id, |m, id| m.irrevocable_call_here(id))
    }

    fn irrevocable_call_here(&mut self, id: u64) -> String {
        self.op_call(
            id,
            names_backend::NamesOp::MakeIrrevocable,
            |s| vec![s.cancel_authority, s.creator],
            "cancel authority or creator",
            |_, code| {
                format!(
                    "Make Vest schedule {code} irrevocable: it can never be cancelled after this"
                )
            },
        )
    }

    /// `propose_call` arguments that signal milestone tranche `index` of schedule `id` (its
    /// milestone authority signs; `amount` is what the tranche unlocks).
    pub fn signal_call(&mut self, id: u64, index: u64) -> String {
        self.routed(id, |m, id| m.signal_call_here(id, index))
    }

    fn signal_call_here(&mut self, id: u64, index: u64) -> String {
        let Ok(tranche) = u32::try_from(index) else {
            return fail("index: too large");
        };
        let one_based = u64::from(tranche) + 1;
        self.op_call(
            id,
            names_backend::NamesOp::SignalMilestone(tranche),
            |s| vec![s.milestone_authority],
            "milestone authority",
            |amount, code| {
                format!(
                    "Unlock milestone {one_based} of Vest schedule {code}: {amount} becomes claimable by its beneficiary"
                )
            },
        )
    }

    /// `propose_call` arguments that move schedule `id` to another beneficiary (hex, base58 or a
    /// name; its beneficiary signs, and the schedule must be transferable).
    pub fn transfer_call(&mut self, id: u64, new_beneficiary: &str) -> String {
        self.routed(id, |m, id| m.transfer_call_here(id, new_beneficiary))
    }

    fn transfer_call_here(&mut self, id: u64, new_beneficiary: &str) -> String {
        if self.is_private_text(new_beneficiary.trim()) {
            return fail(format!("new beneficiary: {PRIVATE_ROLE}"));
        }
        let (to, name) = match self.resolve(new_beneficiary.trim()) {
            Ok(found) => found,
            Err(error) => return fail(error),
        };
        // A name shows the address it points to now: the move can't be undone, and a typo can
        // land on someone else's registered name.
        let shown = match name {
            Some(name) => format!("{name} ({})", b58(&to)),
            None => b58(&to),
        };
        self.op_call(
            id,
            names_backend::NamesOp::TransferBeneficiary(to),
            |s| vec![s.beneficiary],
            "beneficiary",
            |_, code| format!("Move Vest schedule {code} to a new beneficiary, {shown}"),
        )
    }

    /// Resolve an LNS name (or check an address): `{name, account, base58}`.
    pub fn resolve_name(&mut self, text: &str) -> String {
        answer(|| {
            let (account, name) = self.resolve(text.trim())?;
            Ok(ok(json!({
                "name": name, "account": hex::encode(account), "base58": b58(&account),
            })))
        })
    }

    // ── Finding schedules on the chain (see discover.rs) ────────────────────────────────

    /// Read at most `max_blocks` blocks after the last one read (default 2000), paced, and
    /// import every schedule whose current beneficiary (or creator) is one of the wallet's
    /// accounts. `{chain_id, from_block, to_block, tip, done, found, new, incoming, known,
    /// pending}`: `found` are the schedule addresses (base58) paying you that this call added,
    /// `new` the same with their creator (hex, as `list()` writes accounts), `incoming` how many
    /// known schedules pay one of the wallet's accounts now. The app calls again until `done`.
    ///
    /// The network's own Vest program is read first, then each earlier deployment
    /// (`programs.vesting_legacy`) from its own first block, with its own scan state file; the
    /// chain id, zone id and tip are read once per call. With earlier deployments the network's
    /// own scan gets two thirds of the call's time, so theirs always move too. `from_block`,
    /// `to_block` and `floor` are the network's own scan's; `earlier` lists the others'; `done`
    /// is all of them; `known`, `pending` and `incoming` count all; `new` rows of an earlier
    /// deployment carry its ids (see [`EARLIER_ID_BASE`]).
    pub fn discover(&mut self, max_blocks: &str) -> String {
        let max = match discover::parse_max_blocks(max_blocks) {
            Ok(max) => max,
            Err(error) => return fail(error),
        };
        answer(|| {
            let mine: Vec<AccountId> = self.wallet_account_ids()?;
            let net = self.effective_network()?;
            net.program
                .ok_or("this network names no vesting program: set one in Settings")?;
            let client = match &self.scan_client {
                Some(client) => client.clone(),
                None => std::sync::Arc::new(names::http_client(&self.rpc_url(&net.rpc)?)),
            };
            let started = std::time::Instant::now();
            let budget = self.scan_budget;
            let mut pace = discover::Pacer::new(self.scan_gap);
            let mut reads_used = 0usize;
            let max_reads = discover::MAX_READS_PER_CALL;
            let cached_chain = if self.scan_client.is_none() {
                self.scan_chain_cache
                    .as_ref()
                    .filter(|(url, at, c, z)| {
                        url == &net.rpc
                            && at.elapsed() < std::time::Duration::from_secs(300)
                            && (net.chain_id.is_empty() || c == &net.chain_id)
                            && (net.zone_id.is_empty() || z == &net.zone_id)
                    })
                    .map(|(_, _, c, z)| (c.clone(), z.clone()))
            } else {
                None
            };
            let (served, served_zone) = match cached_chain {
                Some(pair) => pair,
                None => {
                    reads_used += 1;
                    let served = match pace.call(&client, "getChannelId", json!([]))? {
                        Value::String(id) => id.trim_start_matches("0x").to_lowercase(),
                        other => return Err(format!("getChannelId: unexpected answer {other}")),
                    };
                    if !net.chain_id.is_empty() && served != net.chain_id {
                        return Err(format!(
                            "{} serves chain {served}, not {}: check the RPC and the network",
                            net.rpc, net.chain_id
                        ));
                    }
                    let served_zone = if !net.zone_id.is_empty() {
                        reads_used += 1;
                        let z: String = match pace.call(&client, "getZoneId", json!([]))? {
                            Value::String(id) => id
                                .trim()
                                .trim_start_matches("0x")
                                .trim_start_matches("0X")
                                .to_lowercase(),
                            Value::Array(bytes) => bytes
                                .iter()
                                .filter_map(Value::as_u64)
                                .map(|b| format!("{:02x}", b as u8))
                                .collect(),
                            other => return Err(format!("getZoneId: unexpected answer {other}")),
                        };
                        if z != net.zone_id {
                            return Err(format!(
                                "{} serves zone {z}, not {}: check the RPC and the network",
                                net.rpc, net.zone_id
                            ));
                        }
                        z
                    } else {
                        String::new()
                    };
                    if self.scan_client.is_none() {
                        self.scan_chain_cache = Some((
                            net.rpc.clone(),
                            std::time::Instant::now(),
                            served.clone(),
                            served_zone.clone(),
                        ));
                    }
                    (served, served_zone)
                }
            };
            let earlier = self.earlier_networks(&net);
            self.adopt_earlier_scans(&earlier);
            reads_used += 1;
            let tip = pace
                .call(&client, "getLastBlockId", json!([]))?
                .as_u64()
                .ok_or("getLastBlockId: expected a block number")?;
            let chain = ScanChain {
                client: &client,
                served: &served,
                served_zone: &served_zone,
                tip,
                max,
            };
            let total_deadline = started + budget;
            // When any earlier deployment still has blocks or pending views to scan, reserve 1/3
            // of the chunk's reads and wall time for earlier deployments (while giving `own` 2/3
            // first so fresh schedules on the current deployment are still scanned newest-first).
            // Once `own` finishes early (e.g. already at tip), `earlier` gets 100% of the budget.
            let earlier_needs_work = earlier.iter().any(|e| {
                let Some(prog) = e.program else {
                    return false;
                };
                let file = discover::earlier_state_file(&prog);
                match discover::ScanState::load_from(&self.dir, &file) {
                    Some(s)
                        if s.chain_id == served
                            && s.zone_id == served_zone
                            && s.program == b58(&prog) =>
                    {
                        !s.blocks_done(tip) || !s.pending.is_empty()
                    }
                    _ => true,
                }
            });
            let (own_deadline, own_max_reads) = if earlier_needs_work {
                let rem_reads = max_reads.saturating_sub(reads_used);
                let own_share = ((rem_reads * 2) / 3).max(1);
                (
                    started + budget.mul_f64(2.0 / 3.0),
                    reads_used.saturating_add(own_share).min(max_reads),
                )
            } else {
                (total_deadline, max_reads)
            };
            let own = self.scan_deployment(
                &net,
                discover::STATE_FILE,
                &mine,
                &chain,
                &mut pace,
                own_deadline,
                &mut reads_used,
                own_max_reads,
            )?;
            let mut found = own.found.clone();
            let mut new_rows = own.new_rows.clone();
            let mut changed = own.changed;
            let mut done = own.done;
            let mut incoming = own.incoming;
            let mut known = own.known;
            let mut pending = own.pending;
            let mut chain_id_backfill_pending = own.chain_id_backfill_pending;
            let mut skipped_non_canonical = own.skipped.clone();
            let mut error = own.error.clone();
            let mut others = Vec::new();
            // Give earlier deployments their share of chunks on every call (using the same
            // `scan_deployment` range reads and JSON-RPC batching as `own`), rather than starving
            // them whenever `own.done` is false.
            if error.is_none() && !earlier.is_empty() {
                if reads_used >= max_reads || std::time::Instant::now() >= total_deadline {
                    if earlier_needs_work {
                        done = false;
                    }
                } else {
                    for (slot, earlier_net) in earlier.into_iter().enumerate() {
                        let Some(program) = earlier_net.program else {
                            continue;
                        };
                        if reads_used >= max_reads || std::time::Instant::now() >= total_deadline {
                            done = false;
                            break;
                        }
                        let file = discover::earlier_state_file(&program);
                        let scan_net = earlier_net.clone();
                        let scan = self.on_earlier(earlier_net, |m| {
                            m.scan_deployment(
                                &scan_net,
                                &file,
                                &mine,
                                &chain,
                                &mut pace,
                                total_deadline,
                                &mut reads_used,
                                max_reads,
                            )
                        })??;
                        found.extend(scan.found.iter().cloned());
                        for mut row in scan.new_rows.iter().cloned() {
                            if let Some(local) = row["id"].as_u64() {
                                row["id"] = json!(earlier_id(slot, local));
                                row["number"] = json!(local);
                            }
                            row["earlier"] = json!(true);
                            row["program"] = json!(b58(&program));
                            new_rows.push(row);
                        }
                        changed |= scan.changed;
                        done &= scan.done;
                        incoming += scan.incoming;
                        known += scan.known;
                        pending += scan.pending;
                        chain_id_backfill_pending += scan.chain_id_backfill_pending;
                        skipped_non_canonical.extend(scan.skipped.iter().cloned());
                        others.push(json!({
                            "program": b58(&program),
                            "from_block": scan.from_block,
                            "to_block": scan.to_block,
                            "floor": scan.floor,
                            "done": scan.done,
                            "known": scan.known,
                            "pending": scan.pending,
                        }));
                        if scan.error.is_some() {
                            error = scan.error.clone();
                            break;
                        }
                    }
                }
            }
            if changed || !found.is_empty() {
                self.forget_reads();
            }
            if let Some(error) = error {
                let mut failed: Value = serde_json::from_str(&fail(error)).unwrap_or_default();
                failed["to_block"] = json!(own.to_block);
                failed["tip"] = json!(tip);
                failed["found"] = json!(found);
                failed["changed"] = json!(changed);
                return Ok(failed.to_string());
            }
            let skipped_reason = (!skipped_non_canonical.is_empty())
                .then_some(names_backend::NON_CANONICAL_TOKEN_MSG);
            let mut reply = json!({
                "chain_id": served,
                "from_block": own.from_block,
                "to_block": own.to_block,
                "tip_scanned": own.tip_scanned,
                "tip": tip,
                "done": done,
                "own_done": own.done,
                "own_known": own.known,
                "own_pending": own.pending,
                "found": found,
                "new": new_rows,
                "changed": changed,
                "incoming": incoming,
                "known": known,
                "pending": pending,
                "chain_id_backfill_pending": chain_id_backfill_pending,
                "floor": own.floor,
                "skipped_non_canonical": skipped_non_canonical,
                "skipped_reason": skipped_reason,
            });
            if !others.is_empty() {
                reply["earlier"] = json!(others);
            }
            Ok(ok(reply))
        })
    }

    /// The first deployment's scan was saved as `vesting-discover.json` while it was the
    /// network's own program: once it is an earlier deployment, keep that scan under its own
    /// file, so its progress (and what it already imported and announced) carries over.
    fn adopt_earlier_scans(&self, earlier: &[Network]) {
        if earlier.is_empty() {
            return;
        }
        let Some(saved) = discover::ScanState::load(&self.dir) else {
            return;
        };
        for net in earlier {
            let Some(program) = net.program else {
                continue;
            };
            if saved.program != b58(&program) {
                continue;
            }
            let file = discover::earlier_state_file(&program);
            if discover::ScanState::load_from(&self.dir, &file).is_none() {
                let _ = saved.save_to(&self.dir, &file);
            }
        }
    }

    /// Fetch a contiguous block slice from `[start ..= end]`, shrinking on failure.
    ///
    /// - For `-32008` / "Response is too big" (`discover::is_response_too_big`), halves the range
    ///   down to 1 block and retries immediately within the same call (never bailing on `deadline`
    ///   while `span > 1` so the caller never sees a red error or waits a minute), and remembers
    ///   the working `span_cap` so subsequent ranges do not bounce back into oversized replies.
    /// - When `shrink_from_right` is true (newest-first tip/backlog), shrinking keeps `end` fixed
    ///   and moves `start` upward so the freshest block `end` is always scanned first.
    #[allow(clippy::too_many_arguments)]
    fn fetch_scan_range(
        state: &mut discover::ScanState,
        client: &RpcClient,
        pace: &mut discover::Pacer,
        start: u64,
        end: u64,
        shrink_from_right: bool,
        deadline: std::time::Instant,
        reads_used: &mut usize,
        max_reads: usize,
        dirty: &mut bool,
    ) -> Result<(Vec<common::block::Block>, u64, u64), String> {
        let mut cur_start = start;
        let mut cur_end = end;
        let blocks = loop {
            let attempt_span =
                (u128::from(cur_end) - u128::from(cur_start) + 1).min(u128::from(u64::MAX)) as u64;
            *reads_used = reads_used.saturating_add(1);
            match pace
                .call(client, "getBlockRange", json!([cur_start, cur_end]))
                .and_then(|answer| discover::decode_blocks(&answer))
            {
                Ok(blocks) => break blocks,
                Err(e) => {
                    let too_big = discover::is_response_too_big(&e);
                    let half = state.record_span_error(attempt_span, too_big);
                    *dirty = true;
                    let can_shrink = cur_end > cur_start;
                    let may_continue = if too_big {
                        // Always shrink `-32008` down to a working size (down to 1 block) at once;
                        // never fail and wait a minute on the same oversized range.
                        can_shrink
                    } else {
                        can_shrink
                            && *reads_used < max_reads
                            && std::time::Instant::now() < deadline
                    };
                    if may_continue {
                        if shrink_from_right {
                            cur_start = cur_end.saturating_sub(half - 1);
                        } else {
                            cur_end = cur_start.saturating_add(half - 1);
                        }
                    } else {
                        return Err(e);
                    }
                }
            }
        };
        let mut returned = std::collections::BTreeSet::new();
        for block in &blocks {
            let id = block.header.block_id;
            if id < cur_start || id > cur_end {
                return Err(format!(
                    "getBlockRange [{cur_start}, {cur_end}] answered block {id}"
                ));
            }
            returned.insert(id);
        }
        let (cov_lo, cov_hi) = if shrink_from_right {
            if !returned.contains(&cur_end) {
                return Err(format!(
                    "getBlockRange [{cur_start}, {cur_end}] did not return block {cur_end}"
                ));
            }
            let mut lo = cur_end;
            while lo > cur_start && returned.contains(&(lo - 1)) {
                lo -= 1;
            }
            (lo, cur_end)
        } else {
            if !returned.contains(&cur_start) {
                return Err(format!(
                    "getBlockRange [{cur_start}, {cur_end}] did not return block {cur_start}"
                ));
            }
            let mut hi = cur_start;
            while hi < cur_end && returned.contains(&(hi + 1)) {
                hi += 1;
            }
            (cur_start, hi)
        };
        let returned_span = cov_hi.saturating_sub(cov_lo).saturating_add(1);
        if state.record_span_ok(returned_span, RANGE_LEN) {
            *dirty = true;
        }
        Ok((blocks, cov_lo, cov_hi))
    }

    fn record_touched_blocks(
        state: &mut discover::ScanState,
        blocks: &[common::block::Block],
        cov_lo: u64,
        cov_hi: u64,
        program: &AccountId,
        mine: &[AccountId],
        force_priority: bool,
    ) {
        for block in blocks {
            let id = block.header.block_id;
            if id >= cov_lo && id <= cov_hi {
                for (account, tx, wallet_hit) in
                    discover::vest_accounts_with_priority(block, program, mine)
                {
                    state.touch_with_priority(
                        &b58(&account),
                        id,
                        &tx,
                        force_priority || wallet_hit,
                    );
                }
            }
        }
    }

    fn apply_scanned_view(
        state: &mut discover::ScanState,
        account: &str,
        found: Option<vesting_program::ScheduleState>,
        mine: &[AccountId],
        changed: &mut bool,
    ) -> bool {
        let prev = state.schedules.get(account).cloned();
        let prev_sched = prev.as_ref().and_then(discover::Known::decoded);
        let was_involved = prev_sched.as_ref().is_some_and(|s| involves(s, mine));
        let was_pays_me = prev_sched
            .as_ref()
            .is_some_and(|s| mine.contains(&s.beneficiary));
        let prev_ben = prev_sched.as_ref().map(|s| s.beneficiary);
        let block = state
            .touched
            .get(account)
            .and_then(|t| t.last())
            .map_or(0, |t| t.0);
        match found.as_ref().and_then(|s| discover::known_of(s, block)) {
            Some(mut known) => {
                let new_sched = known.decoded();
                if let Some(ref ns) = new_sched {
                    if ns.claimed > 0 {
                        let prev_claimed = prev_sched.as_ref().map(|s| s.claimed);
                        if prev_claimed == Some(ns.claimed) {
                            if let Some(prev_seen) =
                                prev.as_ref().and_then(|p| p.claimed_seen_block)
                            {
                                known.claimed_seen_block = Some(prev_seen);
                            }
                        } else {
                            let seen_at = if block > 0 { block } else { state.tip };
                            known.claimed_seen_block = (seen_at > 0).then_some(seen_at);
                        }
                    } else {
                        known.claimed_seen_block = None;
                    }
                }
                let now_involved = new_sched.as_ref().is_some_and(|s| involves(s, mine));
                let now_pays_me = new_sched
                    .as_ref()
                    .is_some_and(|s| mine.contains(&s.beneficiary));
                let new_ben = new_sched.as_ref().map(|s| s.beneficiary);
                if prev_ben.is_some() && prev_ben != new_ben {
                    state.announced.remove(account);
                }
                let same = prev
                    .as_ref()
                    .is_some_and(|p| p.schedule == known.schedule && p.native == known.native);
                if (was_involved || now_involved || mine.is_empty()) && !same {
                    *changed = true;
                }
                state.schedules.insert(account.to_string(), known);
                now_pays_me && !was_pays_me
            }
            // Being created (no schedule yet): read again when touched again.
            None if found.is_some() => false,
            None => {
                if was_involved || (mine.is_empty() && prev.is_some()) {
                    *changed = true;
                }
                state.schedules.remove(account);
                state.announced.remove(account);
                false
            }
        }
    }

    /// Drain `state.pending` (priority/wallet-relevant accounts first) using JSON-RPC batches when
    /// the endpoint supports them, falling back cleanly to paced single `getAccountView` reads.
    #[allow(clippy::too_many_arguments)]
    fn drain_scan_pending(
        &mut self,
        state: &mut discover::ScanState,
        file: &str,
        program: &AccountId,
        mine: &[AccountId],
        client: &RpcClient,
        pace: &mut discover::Pacer,
        deadline: std::time::Instant,
        reads_used: &mut usize,
        max_reads: usize,
        priority_only: bool,
        dirty: &mut bool,
        changed: &mut bool,
    ) -> Result<(), String> {
        state.prioritize_pending(mine);
        let mut drained = false;
        while !state.pending.is_empty() {
            if *reads_used >= max_reads || std::time::Instant::now() >= deadline {
                break;
            }
            if priority_only && !state.priority_pending.contains(&state.pending[0]) {
                break;
            }
            // Drop any malformed addresses at the front.
            if discover::parse_b58(&state.pending[0]).is_none() {
                let bad = state.pending.remove(0);
                state.priority_pending.remove(&bad);
                *dirty = true;
                drained = true;
                continue;
            }
            // Collect a batch of up to VIEW_BATCH_SIZE valid accounts from the front.
            let mut batch_accts: Vec<(String, AccountId)> = Vec::new();
            for acct in &state.pending {
                if batch_accts.len() >= discover::VIEW_BATCH_SIZE {
                    break;
                }
                if priority_only && !state.priority_pending.contains(acct) {
                    break;
                }
                let Some(id) = discover::parse_b58(acct) else {
                    break;
                };
                batch_accts.push((acct.clone(), id));
            }
            if batch_accts.len() > 1 && self.scan_batch_supported != Some(false) {
                let ids: Vec<AccountId> = batch_accts.iter().map(|(_, id)| *id).collect();
                pace.wait();
                let batch_res = discover::try_read_states_batch(client, &ids, program);
                pace.mark();
                match batch_res {
                    Ok(Some(views)) if views.len() == batch_accts.len() => {
                        *reads_used = reads_used.saturating_add(1);
                        self.scan_batch_supported = Some(true);
                        for ((acct, _), view) in batch_accts.iter().zip(views.into_iter()) {
                            if Self::apply_scanned_view(state, acct, view, mine, changed) {
                                self.session_discovered.insert(acct.clone());
                            }
                            state.priority_pending.remove(acct);
                        }
                        state.pending.drain(0..batch_accts.len());
                        *dirty = true;
                        drained = true;
                        continue;
                    }
                    Ok(None) | Ok(Some(_)) => {
                        self.scan_batch_supported = Some(false);
                    }
                    Err(e) => {
                        *reads_used = reads_used.saturating_add(1);
                        if drained {
                            state.save_to(&self.dir, file)?;
                            *dirty = false;
                        }
                        return Err(e);
                    }
                }
            }
            if *reads_used >= max_reads || std::time::Instant::now() >= deadline {
                break;
            }
            // Single-account read (either 1 item left or endpoint does not support batches).
            let (acct, id) = batch_accts.remove(0);
            *reads_used = reads_used.saturating_add(1);
            pace.wait();
            let view = discover::read_state(client, &id, program);
            pace.mark();
            match view {
                Ok(found) => {
                    if Self::apply_scanned_view(state, &acct, found, mine, changed) {
                        self.session_discovered.insert(acct.clone());
                    }
                    state.pending.remove(0);
                    state.priority_pending.remove(&acct);
                    *dirty = true;
                    drained = true;
                }
                Err(e) => {
                    if drained {
                        state.save_to(&self.dir, file)?;
                        *dirty = false;
                    }
                    return Err(e);
                }
            }
        }
        if drained {
            state.save_to(&self.dir, file)?;
            *dirty = false;
        }
        Ok(())
    }

    /// Lazily backfill `chain_id` (and cached `nonce`) for older `ScanState` entries where
    /// `chain_id_checked` is `false`.
    /// - Entries that already carry cached `nonce` bytes are decoded locally with 0 RPCs.
    /// - Remaining entries are read newest-first (by `known.block` descending) in JSON-RPC
    ///   batches of `VIEW_BATCH_LEN`, strictly respecting `pace`, `deadline`, and `max_reads`
    ///   so background backfill never blocks user clicks.
    #[allow(clippy::too_many_arguments)]
    fn backfill_chain_ids(
        &mut self,
        state: &mut discover::ScanState,
        file: &str,
        program: &AccountId,
        client: &RpcClient,
        pace: &mut discover::Pacer,
        deadline: std::time::Instant,
        reads_used: &mut usize,
        max_reads: usize,
        dirty: &mut bool,
        changed: &mut bool,
    ) -> Result<(), String> {
        let mut updated = false;
        let mut need_rpc: Vec<(u64, String, AccountId)> = Vec::new();
        for (addr_b58, known) in state.schedules.iter_mut() {
            if known.chain_id_checked {
                continue;
            }
            if let Some(cid) = known.effective_chain_id() {
                known.chain_id = Some(cid);
                known.chain_id_checked = true;
                *dirty = true;
                *changed = true;
                updated = true;
                continue;
            }
            if known.nonce.is_some() {
                known.chain_id_checked = true;
                *dirty = true;
                updated = true;
                continue;
            }
            if let Some(acct) = discover::parse_b58(addr_b58) {
                need_rpc.push((known.block, addr_b58.clone(), acct));
            } else {
                known.chain_id_checked = true;
                *dirty = true;
                updated = true;
            }
        }
        // Newest schedules first (highest block descending, deterministic address tie-break).
        need_rpc.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let mut cursor = 0usize;
        while cursor < need_rpc.len()
            && *reads_used < max_reads
            && std::time::Instant::now() < deadline
        {
            let batch_end = (cursor + discover::VIEW_BATCH_SIZE).min(need_rpc.len());
            let batch_slice = &need_rpc[cursor..batch_end];
            if batch_slice.len() > 1 && self.scan_batch_supported != Some(false) {
                let ids: Vec<AccountId> = batch_slice.iter().map(|(_, _, id)| *id).collect();
                pace.wait();
                let batch_res = discover::try_read_states_batch(client, &ids, program);
                pace.mark();
                match batch_res {
                    Ok(Some(views)) if views.len() == batch_slice.len() => {
                        *reads_used = reads_used.saturating_add(1);
                        self.scan_batch_supported = Some(true);
                        for ((_, addr_b58, _), view) in batch_slice.iter().zip(views.into_iter()) {
                            if let Some(known) = state.schedules.get_mut(addr_b58) {
                                if let Some(chain_state) = view {
                                    let cid = discover::chain_id_from_nonce(&chain_state.nonce);
                                    known.nonce = Some(hex::encode(chain_state.nonce));
                                    known.chain_id = cid;
                                    if let Some(sched) = chain_state.schedule {
                                        if let Ok(encoded) = borsh::to_vec(&sched) {
                                            known.schedule = hex::encode(encoded);
                                        }
                                    }
                                    if cid.is_some() {
                                        *changed = true;
                                    }
                                }
                                known.chain_id_checked = true;
                                *dirty = true;
                                updated = true;
                            }
                        }
                        cursor = batch_end;
                        continue;
                    }
                    Ok(None) | Ok(Some(_)) => {
                        self.scan_batch_supported = Some(false);
                    }
                    Err(e) => {
                        *reads_used = reads_used.saturating_add(1);
                        if updated {
                            state.save_to(&self.dir, file)?;
                            *dirty = false;
                        }
                        return Err(e);
                    }
                }
            }
            if *reads_used >= max_reads || std::time::Instant::now() >= deadline {
                break;
            }
            let (_, ref addr_b58, acct) = need_rpc[cursor];
            *reads_used = reads_used.saturating_add(1);
            pace.wait();
            let view = discover::read_state(client, &acct, program);
            pace.mark();
            match view {
                Ok(found) => {
                    if let Some(known) = state.schedules.get_mut(addr_b58) {
                        if let Some(chain_state) = found {
                            let cid = discover::chain_id_from_nonce(&chain_state.nonce);
                            known.nonce = Some(hex::encode(chain_state.nonce));
                            known.chain_id = cid;
                            if let Some(sched) = chain_state.schedule {
                                if let Ok(encoded) = borsh::to_vec(&sched) {
                                    known.schedule = hex::encode(encoded);
                                }
                            }
                            if cid.is_some() {
                                *changed = true;
                            }
                        }
                        known.chain_id_checked = true;
                        *dirty = true;
                        updated = true;
                    }
                    cursor += 1;
                }
                Err(e) => {
                    if updated {
                        state.save_to(&self.dir, file)?;
                        *dirty = false;
                    }
                    return Err(e);
                }
            }
        }
        if updated {
            state.save_to(&self.dir, file)?;
            *dirty = false;
        }
        Ok(())
    }

    /// Import known canonical schedules involving `mine` (beneficiary -> creator -> authority
    /// first), without re-syncing the wallet. Returns `(incoming, unimported_wallet, skipped)`.
    #[allow(clippy::too_many_arguments)]
    fn import_known_schedules(
        &mut self,
        net: &Network,
        program: &AccountId,
        state: &mut discover::ScanState,
        mine: &[AccountId],
        client: &RpcClient,
        pace: &mut discover::Pacer,
        deadline: std::time::Instant,
        reads_used: &mut usize,
        max_reads: usize,
        canonical_cache: &mut Option<Option<String>>,
        found: &mut Vec<Value>,
        new_rows: &mut Vec<Value>,
        imports: &mut usize,
        dirty: &mut bool,
        changed: &mut bool,
        error: &mut Option<String>,
    ) -> Result<(usize, usize, Vec<Value>), String> {
        let budget_done = |used: usize| used >= max_reads || std::time::Instant::now() >= deadline;
        let has_tokens = state.schedules.values().any(|k| !k.native);
        let canonical_b58: Option<String> = if has_tokens {
            if let Some(cached) = canonical_cache.as_ref() {
                cached.clone()
            } else if budget_done(*reads_used) {
                net.token_program.map(|p| b58(&p))
            } else {
                *reads_used = reads_used.saturating_add(1);
                pace.wait();
                let cfg_read = discover::read_config(client, program);
                pace.mark();
                let resolved = match cfg_read {
                    Ok(Some(cfg)) => {
                        let on_chain = cfg.token_program.into_value();
                        // This deployment's own token program (an earlier one keeps its own).
                        if net.token_program.map_or(true, |p| p == on_chain) {
                            Some(b58(&on_chain))
                        } else {
                            None
                        }
                    }
                    // Fail closed when config is uninitialized or unreadable.
                    Ok(None) | Err(_) => None,
                };
                *canonical_cache = Some(resolved.clone());
                resolved
            }
        } else {
            None
        };
        let mut candidates: Vec<(String, discover::Known, Schedule)> = state
            .schedules
            .iter()
            .filter_map(|(a, k)| k.decoded().map(|s| (a.clone(), k.clone(), s)))
            .collect();
        // Wallet-owned schedules first: beneficiary, then creator, then authority, then others.
        candidates.sort_by_key(|(_, _, s)| {
            if mine.contains(&s.beneficiary) {
                0u8
            } else if mine.contains(&s.creator) {
                1u8
            } else if mine.contains(&s.cancel_authority) || mine.contains(&s.milestone_authority) {
                2u8
            } else {
                3u8
            }
        });
        let mut incoming = 0usize;
        let mut unimported_wallet = 0usize;
        let mut skipped_non_canonical = Vec::new();
        for (address, known, schedule) in candidates {
            if !known.is_canonical(canonical_b58.as_deref()) {
                if involves(&schedule, mine) {
                    skipped_non_canonical.push(json!(address));
                }
                if state.announced.remove(&address) {
                    *dirty = true;
                }
                continue;
            }
            let pays_me = mine.contains(&schedule.beneficiary);
            if pays_me {
                incoming += 1;
            }
            let roles = involves(&schedule, mine);
            let Some(account) = discover::parse_b58(&address) else {
                continue;
            };
            if !roles {
                continue;
            }
            if !self.names_mode() && self.wallet_job_running() {
                // Register newly discovered canonical schedules into the local id map immediately
                // (0 RPCs, never touches WalletCore / storage.json), so new schedules never wait
                // in "still loading" while a wallet-folder send or private claim is in flight.
                let mut local_id = self
                    .client
                    .as_ref()
                    .and_then(|c| c.backend().schedule_id(&account));
                let mut freshly_registered = false;
                if local_id.is_none() {
                    if let Some(client) = self.client.as_mut() {
                        if client
                            .backend_mut()
                            .register_known_accounts(&[account])
                            .is_ok()
                        {
                            local_id = client.backend().schedule_id(&account);
                            freshly_registered = local_id.is_some();
                        }
                    }
                }
                if let Some(local_id) = local_id {
                    let previously_imported = state.imported.contains(&address);
                    if state.imported.insert(address.clone()) {
                        *dirty = true;
                    }
                    let is_session_new = self.session_discovered.remove(&address);
                    if freshly_registered {
                        *changed = true;
                    }
                    if pays_me && !state.announced.contains(&address) {
                        state.announced.insert(address.clone());
                        *dirty = true;
                        if freshly_registered || (previously_imported && is_session_new) {
                            *changed = true;
                            found.push(json!(address));
                            if is_session_new {
                                new_rows.push(json!({
                                    "id": local_id,
                                    "chain_id": known.effective_chain_id(),
                                    "address": hex::encode(account),
                                    "address_base58": address,
                                    "creator": hex::encode(schedule.creator),
                                    "beneficiary": hex::encode(schedule.beneficiary),
                                }));
                            }
                        }
                    }
                } else {
                    unimported_wallet += 1;
                }
                continue;
            }
            let backend = self.client()?.backend_mut();
            if backend.knows(&account) {
                let local_id = backend.schedule_id(&account);
                let previously_imported = state.imported.contains(&address);
                if state.imported.insert(address.clone()) {
                    *dirty = true;
                }
                let is_session_new = self.session_discovered.remove(&address);
                if pays_me && !state.announced.contains(&address) {
                    state.announced.insert(address.clone());
                    *dirty = true;
                    if previously_imported && is_session_new {
                        *changed = true;
                        found.push(json!(address));
                        new_rows.push(json!({
                            "id": local_id,
                            "chain_id": known.effective_chain_id(),
                            "address": hex::encode(account),
                            "address_base58": address,
                            "creator": hex::encode(schedule.creator),
                            "beneficiary": hex::encode(schedule.beneficiary),
                        }));
                    }
                }
                continue;
            }
            if *imports >= discover::IMPORTS_PER_CALL || budget_done(*reads_used) {
                unimported_wallet += 1;
                continue;
            }
            *imports += 1;
            *reads_used = reads_used.saturating_add(1);
            pace.wait();
            let imported = self.client()?.backend_mut().import_account(account);
            pace.mark();
            match imported {
                Ok(id) => {
                    *changed = true;
                    let imported_cid = self
                        .client
                        .as_ref()
                        .and_then(|c| c.backend().schedule_chain_id(id));
                    let mut effective_cid = known.effective_chain_id();
                    if let Some(entry) = state.schedules.get_mut(&address) {
                        if !entry.chain_id_checked
                            || (imported_cid.is_some() && entry.chain_id != imported_cid)
                        {
                            entry.chain_id = imported_cid.or(entry.chain_id);
                            entry.chain_id_checked = true;
                            *dirty = true;
                        }
                        effective_cid = entry.effective_chain_id();
                    }
                    if state.imported.insert(address.clone()) {
                        *dirty = true;
                    }
                    let is_session_new = self.session_discovered.remove(&address);
                    if pays_me && !state.announced.contains(&address) {
                        state.announced.insert(address.clone());
                        *dirty = true;
                        found.push(json!(address));
                        if is_session_new {
                            new_rows.push(json!({
                                "id": id,
                                "chain_id": effective_cid,
                                "address": hex::encode(account),
                                "address_base58": address,
                                "creator": hex::encode(schedule.creator),
                                "beneficiary": hex::encode(schedule.beneficiary),
                            }));
                        }
                    }
                }
                Err(e) => {
                    error.get_or_insert(e);
                    unimported_wallet += 1;
                    break;
                }
            }
        }
        Ok((incoming, unimported_wallet, skipped_non_canonical))
    }

    /// One deployment's scan (`net`, saved in `file` in the module's folder), with the open
    /// client being that deployment's (see [`Self::on_earlier`]):
    /// 1. **Newest first:** cover blocks from the last scanned tip to `tip` (or the newest window
    ///    at `tip`), immediately decoding freshly touched accounts;
    /// 2. **Wallet-owned imports first:** import known schedules involving the wallet before
    ///    spending budget on unrelated historical pending accounts or older backlog;
    /// 3. **Batched pending views:** drain remaining `state.pending` (wallet-priority first);
    /// 4. **Older backlog:** close any remaining gap newest-first, shrinking immediately on `-32008`
    ///    and remembering the working span;
    /// 5. **Final import pass** for any wallet schedules discovered in steps 3–4.
    #[allow(clippy::too_many_arguments)]
    fn scan_deployment(
        &mut self,
        net: &Network,
        file: &str,
        mine: &[AccountId],
        chain: &ScanChain<'_>,
        pace: &mut discover::Pacer,
        deadline: std::time::Instant,
        reads_used: &mut usize,
        max_reads: usize,
    ) -> Result<DeploymentScan, String> {
        let program = net
            .program
            .ok_or("this network names no vesting program: set one in Settings")?;
        let client = chain.client;
        let (served, served_zone, tip, max) =
            (chain.served, chain.served_zone, chain.tip, chain.max);
        let floor = net.vesting_floor.unwrap_or(0);
        let mut dirty = false;
        let mut state = match discover::ScanState::load_from(&self.dir, file) {
            Some(saved)
                if saved.chain_id == served
                    && saved.zone_id == served_zone
                    && saved.program == b58(&program) =>
            {
                saved
            }
            // Another chain (a reset), another zone, or another program: start over.
            _ => {
                dirty = true;
                discover::ScanState::fresh_in_zone(served, served_zone, &program, floor)
            }
        };
        match state.reconcile_tip_rollback(tip) {
            discover::TipRollback::None => {}
            discover::TipRollback::SteppedBack => {
                dirty = true;
            }
            discover::TipRollback::DeepReset => {
                state = discover::ScanState::fresh_in_zone(served, served_zone, &program, floor);
                dirty = true;
            }
        }
        if state.tip != tip {
            state.tip = tip;
            dirty = true;
        }
        let from_block = state.next_block();
        let out_of_budget =
            |used: usize| used >= max_reads || std::time::Instant::now() >= deadline;
        let mut error = None;
        let mut read = 0u64;
        let mut changed = false;

        // ── Phase 1: Newest first (tip catch-up) ────────────────────────────────────────
        // Always cover blocks from the last scanned tip to `tip` before draining older pending
        // accounts or historical backlog so newly created schedules appear within ~1 minute.
        if !out_of_budget(*reads_used) && read < max {
            match state.tip_scanned {
                Some(ts) if tip > ts => {
                    while state.tip_scanned.is_some_and(|h| h < tip)
                        && read < max
                        && !out_of_budget(*reads_used)
                    {
                        let cur = state.tip_scanned.unwrap().saturating_add(1);
                        let req_span = state.effective_span(RANGE_LEN);
                        let want_len = req_span.min(max - read);
                        let end = cur.saturating_add(want_len - 1).min(tip);
                        match Self::fetch_scan_range(
                            &mut state, client, pace, cur, end, false, deadline, reads_used,
                            max_reads, &mut dirty,
                        ) {
                            Ok((blocks, cov_lo, cov_hi)) => {
                                Self::record_touched_blocks(
                                    &mut state, &blocks, cov_lo, cov_hi, &program, mine, true,
                                );
                                read = read.saturating_add(cov_hi - cov_lo + 1);
                                state.tip_scanned = Some(cov_hi);
                                if state.head_floor.is_none() && state.next_block() == Some(cov_lo)
                                {
                                    state.last_block = Some(cov_hi);
                                }
                                state.merge_head_if_contiguous();
                                state.save_to(&self.dir, file)?;
                                dirty = false;
                            }
                            Err(e) => {
                                error = Some(e);
                                break;
                            }
                        }
                    }
                }
                None => {
                    if let Some(next_low) = state.next_block() {
                        if next_low <= tip {
                            let req_span = state.effective_span(RANGE_LEN);
                            let want_len = req_span.min(max - read);
                            let gap = u128::from(tip) - u128::from(next_low) + 1;
                            if gap <= u128::from(want_len) {
                                match Self::fetch_scan_range(
                                    &mut state, client, pace, next_low, tip, false, deadline,
                                    reads_used, max_reads, &mut dirty,
                                ) {
                                    Ok((blocks, cov_lo, cov_hi)) => {
                                        Self::record_touched_blocks(
                                            &mut state,
                                            &blocks,
                                            cov_lo,
                                            cov_hi,
                                            &program,
                                            mine,
                                            cov_hi == tip,
                                        );
                                        read = read.saturating_add(cov_hi - cov_lo + 1);
                                        state.last_block = Some(cov_hi);
                                        if cov_hi == tip {
                                            state.tip_scanned = Some(tip);
                                        }
                                        state.save_to(&self.dir, file)?;
                                        dirty = false;
                                    }
                                    Err(e) => {
                                        error = Some(e);
                                    }
                                }
                            } else {
                                // Tip is ahead of the backlog: jump to the newest window ending at
                                // `tip` first, shrinking toward `tip` on `-32008`.
                                let start = tip.saturating_sub(want_len - 1).max(next_low);
                                match Self::fetch_scan_range(
                                    &mut state, client, pace, start, tip, true, deadline,
                                    reads_used, max_reads, &mut dirty,
                                ) {
                                    Ok((blocks, cov_lo, cov_hi)) => {
                                        Self::record_touched_blocks(
                                            &mut state, &blocks, cov_lo, cov_hi, &program, mine,
                                            true,
                                        );
                                        read = read.saturating_add(cov_hi - cov_lo + 1);
                                        state.head_floor = Some(cov_lo);
                                        state.tip_scanned = Some(cov_hi);
                                        state.merge_head_if_contiguous();
                                        state.save_to(&self.dir, file)?;
                                        dirty = false;
                                    }
                                    Err(e) => {
                                        error = Some(e);
                                    }
                                }
                            }
                        }
                    }
                }
                Some(_) => {}
            }
        }
        // Immediately decode views touched in Phase 1 (priority_pending) so a fresh schedule at
        // the tip is known and imported right away.
        if error.is_none() && !state.priority_pending.is_empty() && !out_of_budget(*reads_used) {
            if let Err(e) = self.drain_scan_pending(
                &mut state,
                file,
                &program,
                mine,
                client,
                pace,
                deadline,
                reads_used,
                max_reads,
                true,
                &mut dirty,
                &mut changed,
            ) {
                error = Some(e);
            }
        }

        // ── Phase 2: Wallet-owned imports FIRST when a wallet is open ───────────────────
        let mut found = Vec::new();
        let mut new_rows = Vec::new();
        let mut imports = 0usize;
        let mut canonical_cache: Option<Option<String>> = None;
        let mut incoming = 0usize;
        let mut unimported_wallet = 0usize;
        let mut skipped_non_canonical = Vec::new();
        if error.is_none() && !mine.is_empty() {
            let (inc, unimp, skipped) = self.import_known_schedules(
                net,
                &program,
                &mut state,
                mine,
                client,
                pace,
                deadline,
                reads_used,
                max_reads,
                &mut canonical_cache,
                &mut found,
                &mut new_rows,
                &mut imports,
                &mut dirty,
                &mut changed,
                &mut error,
            )?;
            incoming = inc;
            unimported_wallet = unimp;
            skipped_non_canonical = skipped;
            if dirty {
                state.save_to(&self.dir, file)?;
                dirty = false;
            }
        }

        // ── Phase 3: Drain remaining pending views (batched) ────────────────────────────
        if error.is_none() && !state.pending.is_empty() && !out_of_budget(*reads_used) {
            if let Err(e) = self.drain_scan_pending(
                &mut state,
                file,
                &program,
                mine,
                client,
                pace,
                deadline,
                reads_used,
                max_reads,
                false,
                &mut dirty,
                &mut changed,
            ) {
                error = Some(e);
            }
        }

        // ── Phase 4: Older backlog (newest-first downward when head_floor is set) ───────
        while error.is_none()
            && !state.blocks_done(tip)
            && read < max
            && !out_of_budget(*reads_used)
        {
            if !state.pending.is_empty() {
                if let Err(e) = self.drain_scan_pending(
                    &mut state,
                    file,
                    &program,
                    mine,
                    client,
                    pace,
                    deadline,
                    reads_used,
                    max_reads,
                    false,
                    &mut dirty,
                    &mut changed,
                ) {
                    error = Some(e);
                    break;
                }
                if !state.pending.is_empty() || out_of_budget(*reads_used) {
                    break;
                }
            }
            if let Some(hf) = state.head_floor {
                let next_low = state.next_block().unwrap_or(state.floor);
                if next_low >= hf {
                    state.merge_head_if_contiguous();
                    dirty = true;
                    continue;
                }
                let end = hf - 1;
                let req_span = state.effective_span(RANGE_LEN);
                let want_len = req_span.min(max - read).min(hf - next_low);
                let start = end.saturating_sub(want_len - 1);
                match Self::fetch_scan_range(
                    &mut state, client, pace, start, end, true, deadline, reads_used, max_reads,
                    &mut dirty,
                ) {
                    Ok((blocks, cov_lo, cov_hi)) => {
                        Self::record_touched_blocks(
                            &mut state, &blocks, cov_lo, cov_hi, &program, mine, false,
                        );
                        read = read.saturating_add(cov_hi - cov_lo + 1);
                        state.head_floor = Some(cov_lo);
                        state.merge_head_if_contiguous();
                        state.save_to(&self.dir, file)?;
                        dirty = false;
                    }
                    Err(e) => {
                        error = Some(e);
                        break;
                    }
                }
            } else {
                let Some(next) = state.next_block() else {
                    break;
                };
                if next > tip {
                    break;
                }
                let req_span = state.effective_span(RANGE_LEN);
                let want_len = req_span.min(max - read);
                let end = next.saturating_add(want_len - 1).min(tip);
                match Self::fetch_scan_range(
                    &mut state, client, pace, next, end, false, deadline, reads_used, max_reads,
                    &mut dirty,
                ) {
                    Ok((blocks, cov_lo, cov_hi)) => {
                        Self::record_touched_blocks(
                            &mut state, &blocks, cov_lo, cov_hi, &program, mine, false,
                        );
                        read = read.saturating_add(cov_hi - cov_lo + 1);
                        state.last_block = Some(cov_hi);
                        if cov_hi == tip {
                            state.tip_scanned = Some(tip);
                        }
                        state.save_to(&self.dir, file)?;
                        dirty = false;
                    }
                    Err(e) => {
                        error = Some(e);
                        break;
                    }
                }
            }
            if !state.pending.is_empty() && !out_of_budget(*reads_used) {
                if let Err(e) = self.drain_scan_pending(
                    &mut state,
                    file,
                    &program,
                    mine,
                    client,
                    pace,
                    deadline,
                    reads_used,
                    max_reads,
                    false,
                    &mut dirty,
                    &mut changed,
                ) {
                    error = Some(e);
                    break;
                }
            }
        }
        if dirty {
            state.save_to(&self.dir, file)?;
            dirty = false;
        }

        // ── Phase 5: Final import pass & exact counts ───────────────────────────────────
        if error.is_none() {
            let (inc, unimp, skipped) = self.import_known_schedules(
                net,
                &program,
                &mut state,
                mine,
                client,
                pace,
                deadline,
                reads_used,
                max_reads,
                &mut canonical_cache,
                &mut found,
                &mut new_rows,
                &mut imports,
                &mut dirty,
                &mut changed,
                &mut error,
            )?;
            incoming = inc;
            unimported_wallet = unimp;
            skipped_non_canonical = skipped;
        }

        // ── Phase 6: Lazy background backfill of `chain_id` for pre-0.11.1 cached schedules ──
        // Runs only after live block scanning and wallet imports are caught up, newest-first,
        // bounded by `deadline` / `max_reads`, and best-effort (never failing the scan itself).
        let mut backfill_ok = true;
        if error.is_none()
            && state.pending.is_empty()
            && state.blocks_done(tip)
            && unimported_wallet == 0
            && !out_of_budget(*reads_used)
            && state.schedules.values().any(|k| !k.chain_id_checked)
        {
            if self
                .backfill_chain_ids(
                    &mut state,
                    file,
                    &program,
                    client,
                    pace,
                    deadline,
                    reads_used,
                    max_reads,
                    &mut dirty,
                    &mut changed,
                )
                .is_err()
            {
                backfill_ok = false;
            }
        }
        if dirty {
            state.save_to(&self.dir, file)?;
        }
        let unchecked_chain_ids = if backfill_ok {
            state
                .schedules
                .values()
                .filter(|k| !k.chain_id_checked)
                .count()
        } else {
            0
        };
        Ok(DeploymentScan {
            from_block,
            to_block: state.progress_block(),
            tip_scanned: state.tip_scanned,
            floor: state.floor,
            done: state.pending.is_empty() && state.blocks_done(tip) && unimported_wallet == 0,
            found,
            new_rows,
            changed,
            incoming,
            known: state.schedules.len(),
            pending: state.pending.len().saturating_add(unimported_wallet),
            chain_id_backfill_pending: unchecked_chain_ids,
            skipped: skipped_non_canonical,
            error,
        })
    }

    /// For another app (Names Wallet): the known schedules paying any of `accounts_json` (a JSON
    /// array of account ids, base58 or hex), from the scan state only (no new scanning):
    /// `{to_block, tip, time, schedules: [{address, creator, beneficiary, total_display,
    /// claimed_display, claimable_display, next_unlock_ms, status, program, earlier, ...}]}`,
    /// status `unvested`, `claimable` or `closed`. Times use this computer's clock (no network
    /// read). Schedules of the network's earlier deployments are included (`earlier: true`),
    /// each checked against its own deployment's token program; `to_block` and `tip` are the
    /// network's own scan's.
    pub fn incoming(&mut self, accounts_json: &str) -> String {
        answer(|| {
            let rows: Vec<Value> = serde_json::from_str(accounts_json)
                .map_err(|e| format!("accounts must be a JSON array of account ids: {e}"))?;
            let mut wanted = Vec::new();
            for row in rows {
                let text = row.as_str().unwrap_or("");
                wanted.push(
                    names::parse_address(text)
                        .ok_or_else(|| format!("'{text}' is not an account (base58 or hex)"))?,
                );
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let net = self.effective_network()?;
            display::set_decimals(self.settings.decimals.unwrap_or(net.native_decimals));
            display::set_tokens(&net.tokens);
            let mut deployments: Vec<(Network, String, bool)> =
                vec![(net.clone(), discover::STATE_FILE.to_string(), false)];
            for earlier in self.earlier_networks(&net) {
                if let Some(program) = earlier.program {
                    deployments.push((earlier, discover::earlier_state_file(&program), true));
                }
            }
            let mut head: Option<discover::ScanState> = None;
            let mut schedules = Vec::new();
            let mut skipped_non_canonical = Vec::new();
            for (dep, file, is_earlier) in deployments {
                let state = discover::ScanState::load_from(&self.dir, &file).filter(|s| {
                    dep.program.map(|p| b58(&p)) == Some(s.program.clone())
                        && (dep.chain_id.is_empty() || dep.chain_id == s.chain_id)
                        && (dep.zone_id.is_empty() || dep.zone_id == s.zone_id)
                });
                let Some(state) = state else {
                    continue;
                };
                let canonical_b58 = dep.token_program.map(|p| b58(&p));
                for (address, known) in &state.schedules {
                    let (Some(account), Some(schedule)) =
                        (discover::parse_b58(address), known.decoded())
                    else {
                        continue;
                    };
                    if wanted.contains(&schedule.beneficiary) {
                        if !known.is_canonical(canonical_b58.as_deref()) {
                            skipped_non_canonical.push(json!(address));
                            continue;
                        }
                        let cached_name = self.token_names.get(&schedule.token).map(String::as_str);
                        if let Some(mut row) =
                            discover::incoming_row_named(&account, known, now, cached_name)
                        {
                            row["program"] = json!(state.program);
                            row["earlier"] = json!(is_earlier);
                            schedules.push(row);
                        }
                    }
                }
                if head.is_none() {
                    head = Some(state);
                }
            }
            let Some(state) = head else {
                return Ok(ok(json!({
                    "to_block": Value::Null, "tip": Value::Null, "time": now, "schedules": [],
                })));
            };
            let skipped_reason = (!skipped_non_canonical.is_empty())
                .then_some(names_backend::NON_CANONICAL_TOKEN_MSG);
            Ok(ok(json!({
                "chain_id": state.chain_id, "to_block": state.last_block, "tip": state.tip,
                "time": now, "schedules": schedules,
                "skipped_non_canonical": skipped_non_canonical,
                "skipped_reason": skipped_reason,
            })))
        })
    }
}

/// Mark a `list()` row with the deployment it lives in: `program`, `token_program`, `earlier`,
/// and for an earlier deployment the id its own map gave it (`number`).
fn mark_deployment(row: &mut Value, net: &Network, earlier_local: Option<u64>) {
    row["program"] = json!(net.program.map(|p| b58(&p)));
    row["token_program"] = json!(net.token_program.map(|p| b58(&p)));
    // Settings naming an earlier deployment make it the one open: its rows are earlier too.
    row["earlier"] = json!(earlier_local.is_some() || net.earlier_than.is_some());
    if let Some(local) = earlier_local {
        row["number"] = json!(local);
    }
}

/// Blocks per `getBlockRange` of a scan.
const RANGE_LEN: u64 = discover::RANGE;

fn involves(s: &Schedule, mine: &[AccountId]) -> bool {
    mine.contains(&s.beneficiary)
        || mine.contains(&s.creator)
        || mine.contains(&s.cancel_authority)
        || mine.contains(&s.milestone_authority)
}

/// What one `discover` call reads once for every deployment: the scan client, the chain id and
/// zone id it serves, its tip, and the most blocks a deployment's scan reads in this call.
struct ScanChain<'a> {
    client: &'a std::sync::Arc<RpcClient>,
    served: &'a str,
    served_zone: &'a str,
    tip: u64,
    max: u64,
}

/// One deployment's part of a `discover` call.
struct DeploymentScan {
    from_block: Option<u64>,
    to_block: Option<u64>,
    tip_scanned: Option<u64>,
    floor: u64,
    done: bool,
    found: Vec<Value>,
    new_rows: Vec<Value>,
    changed: bool,
    incoming: usize,
    known: usize,
    pending: usize,
    chain_id_backfill_pending: usize,
    skipped: Vec<Value>,
    error: Option<String>,
}

#[cfg(all(test, not(feature = "lez")))]
mod tests;
#[cfg(all(test, not(feature = "lez")))]
mod tests_discover;
