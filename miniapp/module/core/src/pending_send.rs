//! Persistent on-disk tracking of submitted wallet-folder transactions and plain-English mapping
//! for sequencer `"nonce … already pending"` refusals (Job I items A, B, C).
//!
//! A transaction that has been accepted by the sequencer mempool is written to
//! `<data_dir>/pending-sends.json` the moment its hash is known, and removed only once it lands
//! on chain (applied or reverted). Reopening the app or wallet folder finds the persisted record
//! and resumes polling it indefinitely (backing off to 15 s) until it lands.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;

pub const PENDING_SENDS_FILE: &str = "pending-sends.json";

static FILE_LOCK: Mutex<()> = Mutex::new(());

/// One submitted wallet-folder send persisted on disk until the network includes it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PendingSend {
    pub job_id: String,
    pub kind: String,
    pub tx_hash: String,
    pub signer: String,
    pub nonce: Option<u64>,
    pub submitted_at: u64,
    /// Block where this transaction was last seen included while waiting for finality
    /// (`TX_FINALITY_DEPTH` blocks deep). Cleared back to `None` if the block is un-done.
    #[serde(default)]
    pub included_block: Option<u64>,
    /// True after the person pressed "Stop waiting here" (after 3+ minutes without block
    /// inclusion): unlocks the rest of Vest while keeping this record alive so the result still
    /// appears if it lands and the same action stays blocked until inclusion or nonce reuse.
    #[serde(default)]
    pub detached: bool,
    pub wallet_dir: String,
    pub network_rpc: String,
    pub schedule_id: Option<u64>,
    /// Canonical action key (`add_token:<owner>:<def>`, `claim:<id>:<to>`, etc.) so a duplicate
    /// attempt for the same action attaches to this pending send instead of failing or resending.
    pub action_key: String,
    pub definition: Option<String>,
    pub owner: Option<String>,
    pub account: Option<String>,
    pub token_label: Option<String>,
    pub schedule_address: Option<String>,
    pub to: Option<String>,
    pub index: Option<u64>,
    pub new_beneficiary: Option<String>,
}

/// Parsed sequencer mempool `"Account <acct> nonce <n> is already pending"` refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlreadyPendingInfo {
    pub account: Option<String>,
    pub nonce: Option<u64>,
    pub message: String,
}

fn short_account(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 14 {
        text.to_string()
    } else {
        let head: String = chars[..6].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}…{tail}")
    }
}

pub fn action_key_add_token(owner: &str, definition: &str) -> String {
    format!("add_token:{}:{}", owner.trim(), definition.trim())
}

pub fn action_key_claim(id: u64, to: Option<&str>) -> String {
    format!("claim:{}:{}", id, to.unwrap_or("").trim())
}

pub fn action_key_cancel(id: u64) -> String {
    format!("cancel:{id}")
}

pub fn action_key_irrevocable(id: u64) -> String {
    format!("make_irrevocable:{id}")
}

pub fn action_key_signal(id: u64, index: u64) -> String {
    format!("signal_milestone:{id}:{index}")
}

pub fn action_key_transfer(id: u64, new_beneficiary: &str) -> String {
    format!("transfer:{id}:{}", new_beneficiary.trim())
}

pub fn action_key_create(creator: &str, beneficiary: &str, token: &str, total: &str) -> String {
    format!(
        "create:{}:{}:{}:{}",
        creator.trim(),
        beneficiary.trim(),
        token.trim(),
        total.trim()
    )
}

/// Load all persisted pending sends from `<dir>/pending-sends.json`. Returns an empty `Vec` if the
/// file does not exist or cannot be parsed.
pub fn load(dir: &Path) -> Vec<PendingSend> {
    let _guard = FILE_LOCK.lock().ok();
    load_unlocked(dir)
}

fn load_unlocked(dir: &Path) -> Vec<PendingSend> {
    let path = dir.join(PENDING_SENDS_FILE);
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save_unlocked(dir: &Path, records: &[PendingSend]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create pending-sends dir: {e}"))?;
    let path = dir.join(PENDING_SENDS_FILE);
    let tmp = dir.join(format!("{PENDING_SENDS_FILE}.tmp"));
    let bytes = serde_json::to_vec_pretty(records)
        .map_err(|e| format!("encode pending-sends.json: {e}"))?;
    std::fs::write(&tmp, bytes).map_err(|e| format!("write pending-sends.json: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("save pending-sends.json: {e}"))
}

/// Persist or update a submitted pending send on disk (deduplicating by `job_id` or `tx_hash`).
pub fn upsert(dir: &Path, record: PendingSend) -> Result<(), String> {
    let _guard = FILE_LOCK.lock().ok();
    let mut records = load_unlocked(dir);
    records.retain(|r| {
        r.job_id != record.job_id && (record.tx_hash.is_empty() || r.tx_hash != record.tx_hash)
    });
    records.push(record);
    save_unlocked(dir, &records)
}

/// Update `included_block` on a persisted pending send (set to `Some(block)` when seen included,
/// or back to `None` if an earlier block was un-done by the network).
pub fn set_included_block(
    dir: &Path,
    job_id: &str,
    tx_hash: Option<&str>,
    block: Option<u64>,
) -> Result<(), String> {
    let _guard = FILE_LOCK.lock().ok();
    let mut records = load_unlocked(dir);
    let mut changed = false;
    for r in &mut records {
        let same_job = !job_id.is_empty() && r.job_id == job_id;
        let same_hash = tx_hash.is_some_and(|h| !h.is_empty() && r.tx_hash == h);
        if (same_job || same_hash) && r.included_block != block {
            r.included_block = block;
            changed = true;
        }
    }
    if changed {
        save_unlocked(dir, &records)?;
    }
    Ok(())
}

/// Mark a persisted pending send as detached ("Stop waiting here") so it stays detached across
/// restarts while still tracking inclusion and blocking a duplicate send of the same action.
pub fn set_detached(
    dir: &Path,
    job_id: &str,
    tx_hash: Option<&str>,
    detached: bool,
) -> Result<(), String> {
    let _guard = FILE_LOCK.lock().ok();
    let mut records = load_unlocked(dir);
    let mut changed = false;
    for r in &mut records {
        let same_job = !job_id.is_empty() && r.job_id == job_id;
        let same_hash = tx_hash.is_some_and(|h| !h.is_empty() && r.tx_hash == h);
        if (same_job || same_hash) && r.detached != detached {
            r.detached = detached;
            changed = true;
        }
    }
    if changed {
        save_unlocked(dir, &records)?;
    }
    Ok(())
}

/// Remove a pending send from disk once it has landed on chain (applied or reverted).
pub fn remove_by_job_or_hash(
    dir: &Path,
    job_id: &str,
    tx_hash: Option<&str>,
) -> Result<(), String> {
    let _guard = FILE_LOCK.lock().ok();
    let mut records = load_unlocked(dir);
    let before = records.len();
    records.retain(|r| {
        let same_job = !job_id.is_empty() && r.job_id == job_id;
        let same_hash = tx_hash.is_some_and(|h| !h.is_empty() && r.tx_hash == h);
        !(same_job || same_hash)
    });
    if records.len() != before {
        save_unlocked(dir, &records)?;
    }
    Ok(())
}

/// Return all persisted pending sends belonging to `wallet_dir`.
pub fn find_for_wallet(dir: &Path, wallet_dir: &str) -> Vec<PendingSend> {
    let target = wallet_dir.trim();
    load(dir)
        .into_iter()
        .filter(|r| r.wallet_dir.trim() == target)
        .collect()
}

/// Find a pending send matching the exact `action_key`.
pub fn find_by_action<'a>(records: &'a [PendingSend], action_key: &str) -> Option<&'a PendingSend> {
    if action_key.is_empty() {
        return None;
    }
    records.iter().find(|r| r.action_key == action_key)
}

/// Find any pending send from `signer` (base58).
pub fn find_by_signer<'a>(records: &'a [PendingSend], signer: &str) -> Option<&'a PendingSend> {
    let s = signer.trim();
    if s.is_empty() {
        return None;
    }
    records.iter().find(|r| r.signer.trim() == s)
}

/// Format the plain-English waiting line when an earlier transaction from `account` is still
/// pending in the mempool.
pub fn already_pending_message(account: Option<&str>) -> String {
    let who = account
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(short_account)
        .unwrap_or_else(|| "your account".to_string());
    format!(
        "An earlier transaction from {who} is still waiting for the network. Vest will continue when it lands."
    )
}

/// Detect a raw sequencer `"nonce … already pending"` error and map it to a structured
/// [`AlreadyPendingInfo`] so raw mempool/nonce errors are never shown to the user.
pub fn parse_already_pending(
    raw: &str,
    fallback_account: Option<&str>,
) -> Option<AlreadyPendingInfo> {
    let lower = raw.to_ascii_lowercase();
    if !(lower.contains("already pending") && lower.contains("nonce")) {
        return None;
    }
    let mut account: Option<String> = None;
    let mut nonce: Option<u64> = None;
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    for i in 0..tokens.len() {
        let word = tokens[i]
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_ascii_lowercase();
        if word == "account" && account.is_none() {
            if let Some(next) = tokens.get(i + 1) {
                let cleaned = next.trim_matches(|c: char| !c.is_alphanumeric());
                if !cleaned.is_empty() && !cleaned.eq_ignore_ascii_case("nonce") {
                    account = Some(cleaned.to_string());
                }
            }
        } else if word == "nonce" && nonce.is_none() {
            if let Some(next) = tokens.get(i + 1) {
                let cleaned = next.trim_matches(|c: char| !c.is_ascii_digit());
                if let Ok(n) = cleaned.parse::<u64>() {
                    nonce = Some(n);
                }
            }
        }
    }
    let resolved_account = account.or_else(|| {
        fallback_account
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    });
    let message = already_pending_message(resolved_account.as_deref());
    Some(AlreadyPendingInfo {
        account: resolved_account,
        nonce,
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Guard(std::path::PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> (std::path::PathBuf, Guard) {
        let dir = std::env::temp_dir().join(format!(
            "vest-pending-send-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        (dir.clone(), Guard(dir))
    }

    #[test]
    fn pending_send_persists_reopens_attaches_and_clears_on_land() {
        let (dir, _guard) = temp_dir("lifecycle");
        let signer = "4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME";
        let def = "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk";
        let key = action_key_add_token(signer, def);

        // 1. Submitted: recorded immediately on disk with {kind, tx_hash, signer, nonce, submitted_at}.
        let rec = PendingSend {
            job_id: "ws-1".into(),
            kind: "add_token".into(),
            tx_hash: "abcdef0123456789abcdef0123456789".into(),
            signer: signer.into(),
            nonce: Some(0),
            submitted_at: 1_765_660_000_000,
            wallet_dir: "/tmp/wallet-a".into(),
            network_rpc: "https://testnet.lez.logos.co".into(),
            schedule_id: Some(3),
            action_key: key.clone(),
            definition: Some(def.into()),
            owner: Some(signer.into()),
            account: Some("ATA1111111111111111111111111111111111111111".into()),
            token_label: Some("Names".into()),
            ..Default::default()
        };
        upsert(&dir, rec.clone()).unwrap();

        // 2. Reopen: found again for the same wallet folder, not leaked to another wallet folder.
        let reloaded = find_for_wallet(&dir, "/tmp/wallet-a");
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0], rec);
        assert!(find_for_wallet(&dir, "/tmp/wallet-b").is_empty());

        // 3. Attach: same action matches by action_key; another action from same signer matches by signer.
        let attached = find_by_action(&reloaded, &key).expect("same action must attach");
        assert_eq!(attached.job_id, "ws-1");
        assert_eq!(attached.tx_hash, rec.tx_hash);
        assert!(find_by_action(&reloaded, &action_key_claim(3, None)).is_none());
        let same_signer = find_by_signer(&reloaded, signer).expect("same signer blocked");
        assert_eq!(same_signer.job_id, "ws-1");

        // 4. Lands: removed cleanly from disk.
        remove_by_job_or_hash(&dir, "ws-1", Some(&rec.tx_hash)).unwrap();
        assert!(find_for_wallet(&dir, "/tmp/wallet-a").is_empty());

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn already_pending_error_is_mapped_cleanly_and_never_raw() {
        let raw = "Backend I/O error: Sequencer client error: Refused by the mempool: Account 4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME nonce 0 is already pending.";
        let parsed = parse_already_pending(raw, None).expect("must detect already pending");
        assert_eq!(
            parsed.account.as_deref(),
            Some("4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME")
        );
        assert_eq!(parsed.nonce, Some(0));
        assert_eq!(
            parsed.message,
            "An earlier transaction from 4AfzbX…C6ME is still waiting for the network. Vest will continue when it lands."
        );
        assert!(!parsed.message.contains("Sequencer"));
        assert!(!parsed.message.contains("mempool"));
        assert!(!parsed.message.contains("nonce"));

        // Fallback account when raw error omits the account address.
        let bare = "Refused by the mempool: nonce 3 is already pending";
        let parsed_fallback =
            parse_already_pending(bare, Some("C9AWKV37TC5Nq9LJp961Yv31qY6qBxhyZQsbutsa7aQm"))
                .expect("must detect bare nonce already pending");
        assert_eq!(parsed_fallback.nonce, Some(3));
        assert_eq!(
            parsed_fallback.message,
            "An earlier transaction from C9AWKV…7aQm is still waiting for the network. Vest will continue when it lands."
        );

        // Unrelated errors return None.
        assert!(parse_already_pending("insufficient balance for fee", None).is_none());
    }
}
