//! Schedules arrive by themselves: the module finds them by reading blocks.
//!
//! The chain has no lookup by beneficiary, so `discover` reads the blocks after the last one it
//! read (`getBlockRange`, base64 borsh `common::block::Block`), keeps every account the Vest
//! program touched (an actor whose program account is Vest's: compared as 32 bytes, never as
//! text, since the chain's JSON writes program ids in base58), and reads each of those accounts
//! (`getAccountView`). An account holding a schedule is remembered with its last decoded state;
//! one whose current beneficiary is one of the wallet's accounts is imported, so `list()` shows
//! it. A schedule touched again later is read again: a transferable position can move to you,
//! or away from you.
//!
//! Paced: one RPC call at a time, at least [`GAP`] apart (the public door allows 50 per 10 s per
//! address, shared with the person's browser). Bounded: at most `max_blocks` blocks and
//! [`BUDGET`] of wall time per call, so a call stays inside the app's call timeout and the
//! module (one call at a time) answers the person's own presses soon; the app calls again until
//! `done`. The state lives in `vesting-discover.json` in the module's folder, keyed by chain id
//! and program: another chain or program starts over from the program's first block. An earlier
//! Vest deployment of the network (`programs.vesting_legacy`) has its own state file,
//! [`earlier_state_file`].

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use vesting_core::{AccountId, Schedule, Timestamp};
use vesting_program::{
    config_address, Asset, ConfigState, ScheduleState, CONFIG_STATE_TAG, CONFIG_VERSION,
};
use vesting_sdk::names::{base58, RpcClient};

pub const STATE_FILE: &str = "vesting-discover.json";

/// The scan state file of an earlier Vest deployment `program`:
/// `vesting-discover-<program base58>.json`.
pub fn earlier_state_file(program: &AccountId) -> String {
    format!("vesting-discover-{}.json", base58(program))
}
const FORMAT: &str = "vest-discover/1";
/// Blocks per call when the app gives none.
pub const DEFAULT_MAX_BLOCKS: u64 = 2000;
/// The most blocks one call reads, whatever it is asked.
pub const MAX_BLOCKS_CAP: u64 = 10_000;
/// Blocks per `getBlockRange`.
pub const RANGE: u64 = 100;
/// Between two RPC calls of a scan (safely within rpc_guard's 3 req/s and the public 50/10 s limit).
pub const GAP: Duration = Duration::from_millis(350);
/// Schedules one call imports (each reads the account directly via RPC with no wallet sync).
/// Kept within [`MAX_READS_PER_CALL`] and [`BUDGET`] so large wallets never starve user reads.
pub const IMPORTS_PER_CALL: usize = 8;
/// Maximum network RPC reads one `discover()` call may issue (at `rpc_guard`'s 3 req/s this stays
/// inside [`BUDGET`] = 4 s whatever the wallet size, and keeps mocked/fast RPC tests bounded too).
pub const MAX_READS_PER_CALL: usize = 12;
/// Maximum imported schedules read live per `list()` call when a fresh chain scan already holds
/// the decoded schedule states; larger wallets serve clean schedules from the scan state in 0 RPCs
/// and only live-read recently acted or missing schedules.
pub const LIST_LIVE_THRESHOLD: usize = 10;
/// Maximum `getAccountView` requests combined into a single JSON-RPC batch call.
pub const VIEW_BATCH_SIZE: usize = 10;
/// Maximum tip step-back (reorg or lagging RPC node) handled by stepping the scan cursor back
/// in place without resetting or dropping found schedules.
pub const TIP_ROLLBACK_WINDOW: u64 = 64;
/// Consecutive successful `getBlockRange` calls at `span_cap` before probing upward toward
/// [`RANGE`], so a single heavy block never locks thousands of empty historical blocks to a
/// tiny range size.
pub const SPAN_RECOVERY_STREAK: u32 = 12;
/// Wall time one call may spend reading before it answers (the app calls again). Kept short so
/// user-initiated reads never queue for long behind a scan chunk on the single-threaded module.
pub const BUDGET: Duration = Duration::from_secs(4);

/// Whether an RPC error means the requested `getBlockRange` response exceeded the server/relay
/// size limit (e.g. JSON-RPC `-32008: Response is too big` or relay `TOO_LARGE`).
pub fn is_response_too_big(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("-32008")
        || lower.contains("response is too big")
        || lower.contains("too big")
        || lower.contains("too large")
}

/// Extract the on-chain schedule id (`u64`) embedded in a structured `ScheduleState.nonce`
/// (bytes 25..=32 of the Borsh `ScheduleState` record, i.e. `nonce[24..32]` little-endian).
/// Structured nonces produced by the CLI/SDK write a tag (up to 16 bytes) at `nonce[0..16]`,
/// zeros at `nonce[16..24]`, and `id.to_le_bytes()` at `nonce[24..32]`. Random 32-byte nonces
/// (e.g. from Names Wallet `random_nonce()`) have non-zero bytes in `nonce[16..24]` and return `None`.
pub fn chain_id_from_nonce(nonce: &[u8; 32]) -> Option<u64> {
    if nonce[16..24] != [0u8; 8] {
        return None;
    }
    let bytes: [u8; 8] = nonce[24..32].try_into().ok()?;
    Some(u64::from_le_bytes(bytes))
}

/// What the scan remembers of one schedule account.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Known {
    /// hex(borsh(Schedule)) as last read.
    pub schedule: String,
    /// Native LEZ (the zero token), not a token schedule.
    pub native: bool,
    /// Token program id (base58) for token schedules; `None` for native LEZ or older scans.
    #[serde(default)]
    pub token_program: Option<String>,
    /// The block whose transaction made the scan read it last.
    pub block: u64,
    /// hex(ScheduleState.nonce) (32 bytes) when read from on-chain state.
    #[serde(default)]
    pub nonce: Option<String>,
    /// On-chain schedule id decoded from `ScheduleState.nonce[24..32]` when structured.
    #[serde(default)]
    pub chain_id: Option<u64>,
    /// True once `chain_id` has been read from on-chain `ScheduleState` (older scan files default
    /// to `false` so one lazy background backfill pass populates `chain_id`).
    #[serde(default)]
    pub chain_id_checked: bool,
    /// The block at which the module first saw the current `schedule.claimed` amount (when
    /// `claimed > 0`). Used as a 6-block finality fallback when no pending-send record is present.
    #[serde(default)]
    pub claimed_seen_block: Option<u64>,
}

impl Known {
    pub fn decoded(&self) -> Option<Schedule> {
        let bytes = hex::decode(&self.schedule).ok()?;
        borsh::from_slice(&bytes).ok()
    }

    /// Return `chain_id`, decoding it from cached `nonce` bytes if `chain_id` wasn't saved yet.
    pub fn effective_chain_id(&self) -> Option<u64> {
        if self.chain_id.is_some() {
            return self.chain_id;
        }
        let hex_nonce = self.nonce.as_deref()?;
        let bytes: [u8; 32] = hex::decode(hex_nonce).ok()?.try_into().ok()?;
        chain_id_from_nonce(&bytes)
    }

    /// True for native LEZ schedules, or token schedules whose token program equals `canonical`.
    /// Fails closed for token schedules when `canonical` is `None` or `token_program` is missing.
    pub fn is_canonical(&self, canonical: Option<&str>) -> bool {
        if self.native {
            return true;
        }
        match (&self.token_program, canonical) {
            (Some(tp), Some(canon)) => tp == canon,
            _ => false,
        }
    }
}

/// Result of reconciling a chain tip that is lower than [`ScanState::highest_scanned`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipRollback {
    /// Tip did not move below the scanned cursor.
    None,
    /// Tip moved back by at most [`TIP_ROLLBACK_WINDOW`] blocks; cursors stepped back in place
    /// and all found schedules were preserved.
    SteppedBack,
    /// Tip dropped deeper than [`TIP_ROLLBACK_WINDOW`] (e.g., devnet chain reset).
    DeepReset,
}

/// The scan state, saved after every block range.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ScanState {
    pub format: String,
    pub chain_id: String,
    /// The LEZ v0.4.1 zone id (hex), empty when the network pins none.
    pub zone_id: String,
    /// The Vest program, base58.
    pub program: String,
    /// Where this chain's scan started.
    pub floor: u64,
    /// The last block read contiguously from `floor`; `None` before the first.
    pub last_block: Option<u64>,
    /// Lowest block of the tip-first scanned window `[head_floor ..= tip_scanned]` when older
    /// backlog `[next_block ..= head_floor - 1]` still remains. `None` once merged into `last_block`.
    #[serde(default)]
    pub head_floor: Option<u64>,
    /// Highest block already scanned near the tip (advanced newest-first on every call).
    #[serde(default)]
    pub tip_scanned: Option<u64>,
    /// The chain's tip at the last call.
    pub tip: u64,
    /// Current `getBlockRange` span (blocks per request); halved on failure and grown up to
    /// `span_cap` (or [`RANGE`]). `None` uses [`RANGE`].
    #[serde(default)]
    pub span: Option<u64>,
    /// Working `getBlockRange` size remembered after a `-32008` / "Response is too big" failure
    /// so the scan does not immediately bounce back into oversized ranges.
    #[serde(default)]
    pub span_cap: Option<u64>,
    /// Consecutive successful `getBlockRange` calls at `span_cap` (used to gently recover toward
    /// [`RANGE`] after passing an isolated heavy block).
    #[serde(default)]
    pub span_ok_streak: u32,
    /// Every account the Vest program touched (base58) -> `[block, transaction hash]`.
    pub touched: BTreeMap<String, Vec<(u64, String)>>,
    /// Accounts touched in blocks already read whose view is still to read (a call that ran out
    /// of time or met an RPC error); priority accounts sit at the front.
    pub pending: Vec<String>,
    /// Accounts in `pending` touched at the tip or in transactions involving the wallet; drained
    /// ahead of unrelated historical pending accounts.
    #[serde(default)]
    pub priority_pending: BTreeSet<String>,
    /// Schedule accounts (base58) with their last decoded state.
    pub schedules: BTreeMap<String, Known>,
    /// Schedules this scan imported (base58), so it never imports one twice.
    pub imported: BTreeSet<String>,
    /// Schedules already announced as paying the wallet (`found` / `new`), base58.
    pub announced: BTreeSet<String>,
}

impl ScanState {
    pub fn fresh(chain_id: &str, program: &AccountId, floor: u64) -> Self {
        Self::fresh_in_zone(chain_id, "", program, floor)
    }

    pub fn fresh_in_zone(chain_id: &str, zone_id: &str, program: &AccountId, floor: u64) -> Self {
        Self {
            format: FORMAT.into(),
            chain_id: chain_id.into(),
            zone_id: zone_id.into(),
            program: base58(program),
            floor,
            ..Self::default()
        }
    }

    pub fn path(dir: &Path) -> PathBuf {
        dir.join(STATE_FILE)
    }

    /// The saved state of the network's own program, or `None` (no file, or one this build
    /// can't read).
    pub fn load(dir: &Path) -> Option<Self> {
        Self::load_from(dir, STATE_FILE)
    }

    /// The saved state in `name` (in `dir`), or `None`.
    pub fn load_from(dir: &Path, name: &str) -> Option<Self> {
        let bytes = std::fs::read(dir.join(name)).ok()?;
        let state: Self = serde_json::from_slice(&bytes).ok()?;
        (state.format == FORMAT).then_some(state)
    }

    /// Save as the network's own program's state ([`STATE_FILE`]).
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        self.save_to(dir, STATE_FILE)
    }

    /// Written to a temporary name, synced, then renamed to `name`: never half a file.
    pub fn save_to(&self, dir: &Path, name: &str) -> Result<(), String> {
        use std::io::Write as _;
        std::fs::create_dir_all(dir).map_err(|e| format!("could not save the scan: {e}"))?;
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let tmp = dir.join(format!("{name}.tmp"));
        let mut file =
            std::fs::File::create(&tmp).map_err(|e| format!("could not save the scan: {e}"))?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("could not save the scan: {e}"))?;
        drop(file);
        std::fs::rename(&tmp, dir.join(name)).map_err(|e| format!("could not save the scan: {e}"))
    }

    /// The first block the next backlog call reads, or `None` after block `u64::MAX`.
    pub fn next_block(&self) -> Option<u64> {
        match self.last_block {
            None => Some(self.floor),
            Some(b) => b.checked_add(1).map(|n| n.max(self.floor)),
        }
    }

    /// Highest block scanned so far (either the tip-first cursor or the contiguous low cursor).
    pub fn highest_scanned(&self) -> Option<u64> {
        match (self.tip_scanned, self.last_block) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    /// Merge `[head_floor ..= tip_scanned]` into `last_block` once no gap remains between them.
    pub fn merge_head_if_contiguous(&mut self) {
        if let (Some(hf), Some(ts)) = (self.head_floor, self.tip_scanned) {
            let next_low = self.next_block().unwrap_or(self.floor);
            if hf <= next_low {
                self.last_block = Some(self.last_block.map_or(ts, |lb| lb.max(ts)));
                self.head_floor = None;
            }
        }
    }

    /// True when every block in `[floor ..= tip]` has been scanned (both tip and backlog).
    pub fn blocks_done(&self, tip: u64) -> bool {
        self.head_floor.is_none() && self.next_block().map_or(true, |n| n > tip)
    }

    /// Total number of blocks scanned within `[floor ..= tip]`.
    pub fn scanned_blocks(&self) -> u64 {
        let low = match self.last_block {
            Some(lb) if lb >= self.floor => lb - self.floor + 1,
            _ => 0,
        };
        let head = match (self.head_floor, self.tip_scanned) {
            (Some(hf), Some(ts)) if ts >= hf => ts - hf + 1,
            _ => 0,
        };
        low.saturating_add(head)
    }

    /// Monotonically advancing progress pointer (`to_block`) that increases on both tip scans
    /// and backlog scans, reaching `tip` once every block in `[floor ..= tip]` is covered.
    pub fn progress_block(&self) -> Option<u64> {
        if self.head_floor.is_none() {
            return self.last_block;
        }
        let count = self.scanned_blocks();
        if count == 0 {
            return None;
        }
        let cap = self.tip_scanned.unwrap_or(self.tip).max(self.floor);
        Some(self.floor.saturating_add(count - 1).min(cap))
    }

    /// Working `getBlockRange` span clamped to `[1, max_span]` and any remembered `span_cap`.
    pub fn effective_span(&self, max_span: u64) -> u64 {
        let ceiling = self.span_cap.unwrap_or(max_span).clamp(1, max_span);
        self.span.unwrap_or(ceiling).clamp(1, ceiling)
    }

    /// Reconcile a tip that is lower than [`Self::highest_scanned`]:
    /// - A small rollback or lagging RPC node (`hi - tip <= TIP_ROLLBACK_WINDOW`) steps the scan
    ///   cursors back at most the difference and NEVER clears found schedules.
    /// - A deep drop (`hi - tip > TIP_ROLLBACK_WINDOW`, e.g. a devnet reset) signals a reset.
    pub fn reconcile_tip_rollback(&mut self, tip: u64) -> TipRollback {
        let Some(hi) = self.highest_scanned() else {
            return TipRollback::None;
        };
        if tip >= hi {
            return TipRollback::None;
        }
        let diff = hi - tip;
        if diff > TIP_ROLLBACK_WINDOW {
            return TipRollback::DeepReset;
        }
        if let Some(lb) = self.last_block {
            if lb > tip {
                self.last_block = (tip >= self.floor).then_some(tip);
            }
        }
        if let Some(ts) = self.tip_scanned {
            if ts > tip {
                self.tip_scanned = (tip >= self.floor).then_some(tip);
            }
        }
        if let Some(hf) = self.head_floor {
            if hf > tip {
                self.head_floor = None;
                self.tip_scanned = None;
            }
        }
        self.merge_head_if_contiguous();
        TipRollback::SteppedBack
    }

    /// Record a `getBlockRange` failure of `attempt_span` blocks: halve `span`, reset
    /// `span_ok_streak`, and clamp `span_cap` on `-32008` / oversized-response errors.
    pub fn record_span_error(&mut self, attempt_span: u64, too_big: bool) -> u64 {
        let half = (attempt_span / 2).max(1);
        self.span = Some(half);
        self.span_ok_streak = 0;
        if too_big {
            self.span_cap = Some(self.span_cap.map_or(half, |c| c.min(half)));
        }
        half
    }

    /// Record a successful `getBlockRange` returning `returned_span` blocks. Doubles `span` up to
    /// `span_cap`, and after [`SPAN_RECOVERY_STREAK`] consecutive clean calls at `span_cap`,
    /// probes `span_cap` upward toward `max_span` so isolated heavy blocks do not permanently slow
    /// historical scans.
    pub fn record_span_ok(&mut self, returned_span: u64, max_span: u64) -> bool {
        let mut changed = false;
        if let Some(cap) = self.span_cap {
            if returned_span >= cap && cap < max_span {
                self.span_ok_streak = self.span_ok_streak.saturating_add(1);
                changed = true;
                if self.span_ok_streak >= SPAN_RECOVERY_STREAK {
                    let raised = cap.saturating_mul(2).min(max_span);
                    self.span_cap = (raised < max_span).then_some(raised);
                    self.span = (raised < max_span).then_some(raised);
                    self.span_ok_streak = 0;
                    return true;
                }
            }
        }
        if let Some(current) = self.span {
            let ceiling = self.span_cap.unwrap_or(max_span).clamp(1, max_span);
            let next_span = current.saturating_mul(2).min(ceiling);
            let next_opt = (next_span < max_span).then_some(next_span);
            if self.span != next_opt {
                self.span = next_opt;
                changed = true;
            }
        }
        changed
    }

    pub fn touch(&mut self, account: &str, block: u64, tx: &str) {
        self.touch_with_priority(account, block, tx, false);
    }

    pub fn touch_with_priority(&mut self, account: &str, block: u64, tx: &str, priority: bool) {
        let seen = self.touched.entry(account.to_string()).or_default();
        if !seen.iter().any(|(b, t)| *b == block && t == tx) {
            seen.push((block, tx.to_string()));
        }
        if priority {
            self.priority_pending.insert(account.to_string());
        }
        if !self.pending.iter().any(|p| p == account) {
            self.pending.push(account.to_string());
        }
    }

    /// Move priority and wallet-relevant pending accounts ahead of unrelated accounts while
    /// preserving relative order within each group.
    pub fn prioritize_pending(&mut self, mine: &[AccountId]) {
        if self.pending.len() <= 1 {
            return;
        }
        let mut front = Vec::new();
        let mut back = Vec::new();
        for acct in self.pending.drain(..) {
            let is_wallet_known = !mine.is_empty()
                && self
                    .schedules
                    .get(&acct)
                    .and_then(Known::decoded)
                    .is_some_and(|s| {
                        mine.contains(&s.beneficiary)
                            || mine.contains(&s.creator)
                            || mine.contains(&s.cancel_authority)
                            || mine.contains(&s.milestone_authority)
                    });
            if self.priority_pending.contains(&acct) || is_wallet_known {
                front.push(acct);
            } else {
                back.push(acct);
            }
        }
        front.extend(back);
        self.pending = front;
    }
}

/// The accounts the Vest program `program` touched in `block`, each with the transaction's hash
/// (hex), in the block's order: the actors whose program account is Vest's.
pub fn vest_accounts(
    block: &common::block::Block,
    program: &AccountId,
) -> Vec<(AccountId, String)> {
    vest_accounts_with_priority(block, program, &[])
        .into_iter()
        .map(|(a, h, _)| (a, h))
        .collect()
}

/// Like [`vest_accounts`], also flagging (`true`) accounts touched in transactions that involve
/// any account in `mine` (as a transaction actor, or as beneficiary/authority in a Vest
/// `Create` / `TransferBeneficiary` instruction).
pub fn vest_accounts_with_priority(
    block: &common::block::Block,
    program: &AccountId,
    mine: &[AccountId],
) -> Vec<(AccountId, String, bool)> {
    let mut out: Vec<(AccountId, String, bool)> = Vec::new();
    for tx in &block.body.transactions {
        let context = match tx {
            common::transaction::LeeTransaction::Public(t) => &t.message.public_context,
            common::transaction::LeeTransaction::PrivacyPreserving(t) => &t.message.public_context,
        };
        let hash = hex::encode(tx.hash().0);
        let mut wallet_hit = !mine.is_empty()
            && context
                .actors
                .iter()
                .any(|(actor, _)| mine.contains(actor.account_id.value()));
        if !wallet_hit && !mine.is_empty() {
            if let Some((to, msg)) = tx.public_call() {
                if to.program_account_id.value() == program {
                    if let Ok(instr) = borsh::from_slice::<vesting_program::Instruction>(msg) {
                        wallet_hit = match instr {
                            vesting_program::Instruction::Create { schedules } => {
                                schedules.iter().any(|n| {
                                    mine.contains(n.beneficiary.value())
                                        || n.cancel_authority
                                            .as_ref()
                                            .is_some_and(|a| mine.contains(a.value()))
                                        || n.milestone_authority
                                            .as_ref()
                                            .is_some_and(|a| mine.contains(a.value()))
                                })
                            }
                            vesting_program::Instruction::TransferBeneficiary {
                                new_beneficiary,
                                ..
                            } => mine.contains(new_beneficiary.value()),
                            _ => false,
                        };
                    }
                }
            }
        }
        // LEZ v0.4.1: the public context maps each actor to its authority.
        for (actor, _) in &context.actors {
            if actor.program_account_id.value() == program {
                let account = *actor.account_id.value();
                if let Some(existing) = out
                    .iter_mut()
                    .find(|(a, h, _): &&mut (AccountId, String, bool)| *a == account && *h == hash)
                {
                    existing.2 |= wallet_hit;
                } else {
                    out.push((account, hash.clone(), wallet_hit));
                }
            }
        }
    }
    out
}

/// A `getBlockRange` answer: a list of base64 borsh blocks.
pub fn decode_blocks(answer: &Value) -> Result<Vec<common::block::Block>, String> {
    let list = answer
        .as_array()
        .ok_or("getBlockRange: expected a list of blocks")?;
    list.iter()
        .map(|b| {
            serde_json::from_value::<common::block::Block>(b.clone())
                .map_err(|e| format!("getBlockRange: a block this build can't read: {e}"))
        })
        .collect()
}

/// Batch-read the Vest state of `accounts` in a single JSON-RPC batch call.
/// Returns `Ok(None)` when the endpoint does not support JSON-RPC batches (so the caller can
/// fall back to individual `read_state` calls incrementally within its time budget).
pub fn try_read_states_batch(
    client: &RpcClient,
    accounts: &[AccountId],
    program: &AccountId,
) -> Result<Option<Vec<Option<ScheduleState>>>, String> {
    if accounts.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let prog_b58 = base58(program);
    let params: Vec<Value> = accounts
        .iter()
        .map(|a| json!([{ "account_id": base58(a), "program_account_id": prog_b58 }]))
        .collect();
    let results = match client.try_batch("getAccountView", &params) {
        Ok(vals) => vals,
        Err(
            vesting_sdk::names::RpcError::BatchUnsupported
            | vesting_sdk::names::RpcError::BatchRejected,
        ) => return Ok(None),
        Err(error) => return Err(format!("getAccountView: {error}")),
    };
    let mut out = Vec::with_capacity(results.len());
    for value in &results {
        let bytes = match vesting_sdk::names::decode_actor_state_value(value, &prog_b58) {
            Ok(bytes) => bytes,
            Err(error) if error.to_string().contains("no state for the program") => Vec::new(),
            Err(error) => return Err(format!("getAccountView: {error}")),
        };
        if bytes.is_empty() {
            out.push(None);
        } else {
            out.push(borsh::from_slice::<ScheduleState>(&bytes).ok());
        }
    }
    Ok(Some(out))
}

/// The Vest state of `account`, `None` when it holds none (a creator's or a payee's own account,
/// or nothing at all). Text that isn't a Vest state counts as none.
pub fn read_state(
    client: &RpcClient,
    account: &AccountId,
    program: &AccountId,
) -> Result<Option<ScheduleState>, String> {
    let bytes = match client.get_actor_state(&base58(account), &base58(program)) {
        Ok(bytes) => bytes,
        Err(error) if error.to_string().contains("no state for the program") => Vec::new(),
        Err(error) => return Err(format!("getAccountView: {error}")),
    };
    if bytes.is_empty() {
        return Ok(None);
    }
    Ok(borsh::from_slice::<ScheduleState>(&bytes).ok())
}

/// Read the vesting program's write-once config PDA `(C, V)`, returning `Ok(None)` if empty.
pub fn read_config(client: &RpcClient, program: &AccountId) -> Result<Option<ConfigState>, String> {
    let cfg_addr = config_address(&lee_core::account::AccountId::new(*program)).into_value();
    let bytes = match client.get_actor_state(&base58(&cfg_addr), &base58(program)) {
        Ok(bytes) => bytes,
        Err(error) if error.to_string().contains("no state for the program") => Vec::new(),
        Err(error) => return Err(format!("getAccountView: {error}")),
    };
    if bytes.is_empty() {
        return Ok(None);
    }
    let cfg: ConfigState =
        borsh::from_slice(&bytes).map_err(|e| format!("could not decode config state: {e}"))?;
    if cfg.tag != CONFIG_STATE_TAG || cfg.version != CONFIG_VERSION {
        return Err(format!(
            "unexpected config state (tag={}, version={})",
            cfg.tag, cfg.version
        ));
    }
    Ok(Some(cfg))
}

/// One RPC call at a time, at least `gap` after the previous one.
pub struct Pacer {
    pub gap: Duration,
    last: Option<Instant>,
}

impl Pacer {
    pub fn new(gap: Duration) -> Self {
        Self { gap, last: None }
    }

    /// Sleep until `gap` has passed since the previous call ended.
    pub fn wait(&mut self) {
        if let Some(last) = self.last {
            let since = last.elapsed();
            if since < self.gap {
                std::thread::sleep(self.gap - since);
            }
        }
    }

    /// A call just ended.
    pub fn mark(&mut self) {
        self.last = Some(Instant::now());
    }

    pub fn call(
        &mut self,
        client: &RpcClient,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        self.wait();
        let answer = client.call(method, params);
        self.mark();
        answer.map_err(|e| format!("{method}: {e}"))
    }
}

/// `max_blocks` as the app sends it: empty is the default, at most [`MAX_BLOCKS_CAP`].
pub fn parse_max_blocks(text: &str) -> Result<u64, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(DEFAULT_MAX_BLOCKS);
    }
    match text.parse::<u64>() {
        Ok(0) | Err(_) => Err(format!(
            "max_blocks must be a whole number of blocks above 0, got '{text}'"
        )),
        Ok(n) => Ok(n.min(MAX_BLOCKS_CAP)),
    }
}

/// `unvested` (nothing claimable now, more to come), `claimable`, or `closed` (all claimed, or
/// cancelled with nothing left), at `now`.
pub fn status(schedule: &Schedule, now: Timestamp) -> &'static str {
    if schedule.claimable_at(now) > 0 {
        "claimable"
    } else if schedule.cancelled.is_some() || schedule.claimed >= schedule.total {
        "closed"
    } else {
        "unvested"
    }
}

/// One schedule as `incoming()` answers it (the same field meanings as `list()`).
pub fn incoming_row(address: &AccountId, known: &Known, now: Timestamp) -> Option<Value> {
    incoming_row_named(address, known, now, None)
}

/// One schedule as `incoming()` answers it, naming non-native tokens when cached.
pub fn incoming_row_named(
    address: &AccountId,
    known: &Known,
    now: Timestamp,
    token_name: Option<&str>,
) -> Option<Value> {
    let s = known.decoded()?;
    let claimable = s.claimable_at(now);
    let is_token = s.token != [0u8; 32];
    let listed = if is_token {
        crate::display::listed(&s.token)
    } else {
        None
    };
    Some(json!({
        "chain_id": known.effective_chain_id(),
        "address": hex::encode(address),
        "address_base58": base58(address),
        "creator": hex::encode(s.creator),
        "creator_base58": base58(&s.creator),
        "beneficiary": hex::encode(s.beneficiary),
        "beneficiary_base58": base58(&s.beneficiary),
        "native": known.native,
        "token_name": if is_token { crate::display::token_label(&s.token, token_name) } else { None },
        "symbol": listed.as_ref().map(|t| t.symbol.clone()),
        "decimals": if is_token { listed.as_ref().map(|t| t.decimals) } else { Some(crate::display::decimals()) },
        "total": s.total.to_string(),
        "total_display": crate::display::amount_of_named(s.total, &s.token, token_name),
        "claimed": s.claimed.to_string(),
        "claimed_display": crate::display::amount_of_named(s.claimed, &s.token, token_name),
        "claimable": claimable.to_string(),
        "claimable_display": crate::display::amount_of_named(claimable, &s.token, token_name),
        "next_unlock_ms": s.next_unlock_after(now),
        "status": status(&s, now),
    }))
}

pub fn known_of(state: &ScheduleState, block: u64) -> Option<Known> {
    let schedule = state.schedule.as_ref()?;
    let (native, token_program) = match state.asset {
        Asset::Native => (true, None),
        Asset::Token { program, .. } => (false, Some(base58(program.value()))),
    };
    let chain_id = chain_id_from_nonce(&state.nonce);
    let claimed_seen_block = (schedule.claimed > 0 && block > 0).then_some(block);
    Some(Known {
        schedule: hex::encode(borsh::to_vec(schedule).ok()?),
        native,
        token_program,
        block,
        nonce: Some(hex::encode(state.nonce)),
        chain_id,
        chain_id_checked: true,
        claimed_seen_block,
    })
}

pub fn parse_b58(text: &str) -> Option<AccountId> {
    vesting_sdk::names::parse_address(text)
}
