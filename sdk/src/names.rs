//! LNS names for account arguments (feature `names`), shared by the CLI and the Basecamp module.
//!
//! An account argument may be an address (64 hex characters, or base58 with or without a
//! `Public/` / `Private/` prefix) or an LNS v8 name. Names are resolved at the moment of
//! the action through the LNS registry (`logos-sdk`'s `lns` crate, vendored); only the resolved
//! address is stored on chain. A small local book remembers name → address so `show`, `list` and
//! events can display names when a reverse lookup exists.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use borsh::BorshDeserialize;
use logos_lns::{decode_record, derive, normalize_name, price_tier_for_len, tiered_record_address};
use logos_rpc::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;
use vesting_core::AccountId;

const RECORD_SEAL: &[u8] = b"logos-names/v5/record";
const NONCE_LEN: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameError {
    InvalidName { name: String },
    LnsNotConfigured { name: String },
    UnknownName { name: String },
    ExpiredName { name: String, expires: u64 },
    NoOwner { name: String },
    Rpc(String),
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NameError::InvalidName { name } => write!(f, "invalid LNS name '{}'", name),
            NameError::LnsNotConfigured { name } => write!(
                f,
                "'{}' is a name, and no LNS registry is set to resolve it (CLI: --lns <program> \
                 and --lns-rpc <url>; module: the lns_registry setting)",
                name
            ),
            NameError::UnknownName { name } => write!(f, "unknown LNS name '{}'", name),
            NameError::ExpiredName { name, expires } => {
                write!(f, "LNS name '{}' expired at {} ms", name, expires)
            }
            NameError::NoOwner { name } => {
                write!(f, "LNS name '{}' publishes no account to pay", name)
            }
            NameError::Rpc(message) => write!(f, "LNS lookup failed: {}", message),
        }
    }
}

impl std::error::Error for NameError {}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct NameBook {
    /// base58 address -> name, so display can show `alice (5T7Az…)`.
    names: HashMap<String, String>,
}

impl NameBook {
    pub fn open(path: &Path) -> Result<Self, String> {
        match fs::read(path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|error| format!("names file: {}", error))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("names file: {}", error)),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        fs::write(path, bytes).map_err(|error| format!("names file: {}", error))
    }

    pub fn remember(&mut self, account: &AccountId, name: &str) {
        self.names.insert(base58(account), name.to_string());
    }

    /// Reverse lookup, if we have seen this name before.
    pub fn label(&self, account: &AccountId) -> Option<&str> {
        self.names.get(&base58(account)).map(String::as_str)
    }

    /// A short display form: `alice (5T7Az…)` when known, else the address.
    pub fn display(&self, account: &AccountId) -> String {
        match self.label(account) {
            Some(name) => {
                let address = base58(account);
                let short = &address[..address.len().min(6)];
                format!("{} ({}…)", name, short)
            }
            None => base58(account),
        }
    }
}

/// An LNS RPC client over HTTP(S), for [`resolve`].
pub fn http_client(url: &str) -> Client {
    Client::new(std::sync::Arc::new(logos_rpc::HttpTransport::new(url)))
}

pub use logos_rpc::{decode_actor_state_value, Client as RpcClient};
#[doc(hidden)]
pub use logos_rpc::{MockRpc, RpcError, Transport};

pub fn base58(account: &AccountId) -> String {
    bs58::encode(account).into_string()
}

fn base58_lee(account: &logos_accounts::AccountId) -> String {
    bs58::encode(account.value()).into_string()
}

/// An address written as 64 hex characters, or as base58 (32 bytes) with an optional
/// `Public/` or `Private/` prefix, as the LEZ wallet and the explorer print them.
pub fn parse_address(text: &str) -> Option<AccountId> {
    let text = text.trim();
    let bare = text
        .strip_prefix("Public/")
        .or_else(|| text.strip_prefix("Private/"))
        .unwrap_or(text);
    if bare.len() == 64 {
        if let Ok(bytes) = hex::decode(bare) {
            return bytes.try_into().ok();
        }
    }
    // A base58 account id is 32-44 characters; LNS names are shorter or contain characters
    // base58 lacks, and a name that happened to decode to exactly 32 bytes would need 32+
    // characters of base58's alphabet only.
    if (32..=44).contains(&bare.len()) {
        if let Ok(bytes) = bs58::decode(bare).into_vec() {
            return bytes.try_into().ok();
        }
    }
    None
}

#[derive(BorshDeserialize, borsh::BorshSerialize)]
struct ProfileWire {
    #[allow(dead_code)]
    name: String,
    account: Option<[u8; 32]>,
    #[allow(dead_code)]
    npk: Option<[u8; 32]>,
    #[allow(dead_code)]
    vpk: Vec<u8>,
    #[allow(dead_code)]
    texts: Vec<(String, String)>,
}

fn fetch_profile(
    client: &Client,
    lns: AccountId,
    name: &str,
    now: u64,
) -> Result<logos_lns::Profile, NameError> {
    let derived = derive(name);
    let record_account = tiered_record_address(&lee_account(&lns), name, &derived.id);
    let bytes = client
        .get_actor_state(&base58_lee(&record_account), &base58(&lns))
        .map_err(|error| NameError::Rpc(error.to_string()))?;
    if bytes.is_empty() {
        return Err(NameError::UnknownName {
            name: name.to_string(),
        });
    }
    let record = decode_record(&bytes, &derived.key, name)
        .map_err(|error| NameError::Rpc(error.to_string()))?;
    if record.gone(now) {
        return Err(NameError::ExpiredName {
            name: name.to_string(),
            expires: record.expires,
        });
    }
    record.profile.ok_or_else(|| NameError::NoOwner {
        name: name.to_string(),
    })
}

/// Resolve one argument. A name is looked up now against LNS v8 (tiered slot ID),
/// following a `forward` text record one hop (SPEC.md §7); an address is returned as-is.
pub fn resolve(
    client: Option<&Client>,
    lns: Option<AccountId>,
    book: &mut NameBook,
    raw: &str,
    now: u64,
) -> Result<(AccountId, Option<String>), NameError> {
    if let Some(account) = parse_address(raw) {
        return Ok((account, book.label(&account).map(str::to_string)));
    }

    let name = normalize_name(raw);
    if name.is_empty() || !logos_lns::is_valid_name(&name) {
        return Err(NameError::InvalidName {
            name: raw.to_string(),
        });
    }
    let (Some(client), Some(lns)) = (client, lns) else {
        return Err(NameError::LnsNotConfigured { name });
    };

    let profile = fetch_profile(client, lns, &name, now)?;
    let forward = profile
        .text("forward")
        .map(normalize_name)
        .filter(|target| !target.is_empty() && logos_lns::is_valid_name(target) && target != &name);
    let (resolved_name, resolved_profile) = match forward {
        Some(target) => {
            let forwarded = fetch_profile(client, lns, &target, now)?;
            (target, forwarded)
        }
        None => (name.clone(), profile),
    };
    let account = resolved_profile.account.ok_or_else(|| NameError::NoOwner {
        name: resolved_name,
    })?;
    book.remember(&account, &name);
    Ok((account, Some(name)))
}

fn lee_account(account: &AccountId) -> logos_accounts::AccountId {
    logos_accounts::AccountId::new(*account)
}

/// Encode an LNS v8 `NameRecord` with optional account and text entries (matches `names_core::NameRecord`).
fn encode_v8_record_with_texts(
    name: &str,
    account: Option<&AccountId>,
    expires: u64,
    texts: &[(&str, &str)],
) -> Vec<u8> {
    let derived = derive(name);
    let wire = ProfileWire {
        name: name.to_string(),
        account: account.copied(),
        npk: None,
        vpk: Vec::new(),
        texts: texts
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
    };
    let mut plain = borsh::to_vec(&wire).expect("borsh");
    while !plain.len().is_multiple_of(256) {
        plain.push(0);
    }
    let nonce = [0u8; NONCE_LEN];
    let sealed = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&derived.key))
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &plain,
                aad: RECORD_SEAL,
            },
        )
        .expect("seal");
    let mut bytes = vec![8u8]; // version = 8
    bytes.extend_from_slice(&[1u8; 32]); // owner
    bytes.extend_from_slice(&expires.to_le_bytes()); // expires
    bytes.extend_from_slice(&((nonce.len() + sealed.len()) as u32).to_le_bytes());
    bytes.extend_from_slice(&nonce);
    bytes.extend_from_slice(&sealed);
    bytes.push(0); // claimed = false
    bytes.push(price_tier_for_len(name.len())); // price_tier
    bytes.extend_from_slice(&[2u8; 32]); // generation
    bytes.push(0); // subname_sale = None
    bytes.extend_from_slice(&[3u8; 32]); // nft_token_id
    bytes.push(0); // nft_shielded = false
    bytes.push(0); // listing = None
    bytes.extend_from_slice(&0u64.to_le_bytes()); // listing_nonce = 0
    bytes.push(0); // site_listed = None
    bytes
}

/// Encode an LNS v8 `NameRecord` for tests (matches `names_core::NameRecord`).
fn encode_v8_record(name: &str, account: &AccountId, expires: u64) -> Vec<u8> {
    encode_v8_record_with_texts(name, Some(account), expires, &[])
}

/// Test support for crates that resolve names (the module's tests): the RPC answer an LNS v8
/// registry gives for `name` held by `account` until `expires` (ms; `u64::MAX`: never), for a
/// `logos_rpc::MockRpc` queued with `push_ok("getAccountView", ...)`.
#[doc(hidden)]
pub fn mock_record_answer(
    lns: &AccountId,
    name: &str,
    account: &AccountId,
    expires: u64,
) -> serde_json::Value {
    let bytes = encode_v8_record(name, account, expires);
    serde_json::json!({ "data": { "actor_states": { base58(lns): bytes } } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use logos_rpc::{json, MockRpc};
    use std::sync::Arc;

    const GRACE_MS: u64 = 30 * 24 * 60 * 60 * 1000;

    fn client_with(_name: &str, lns: &AccountId, record: Vec<u8>) -> Client {
        let rpc = Arc::new(MockRpc::new());
        let program = base58(lns);
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: record } } }),
        );
        // Keep the Arc alive only through the Client.
        Client::new(rpc)
    }

    #[test]
    fn addresses_parse_as_hex_and_base58() {
        let account = [7u8; 32];
        let b58 = base58(&account);
        assert_eq!(parse_address(&hex::encode(account)), Some(account));
        assert_eq!(parse_address(&b58), Some(account));
        assert_eq!(parse_address(&format!("Public/{b58}")), Some(account));
        assert_eq!(parse_address(&format!("Private/{b58}")), Some(account));
        assert_eq!(parse_address("alice"), None);
        assert_eq!(parse_address("0707"), None);
    }

    #[test]
    fn address_arguments_do_not_need_lns() {
        let address = [7u8; 32];
        let text = hex::encode(address);
        let mut book = NameBook::default();
        let (found, name) = resolve(None, None, &mut book, &text, 0).unwrap();
        assert_eq!(found, address);
        assert_eq!(name, None);
    }

    #[test]
    fn a_name_resolves_and_is_remembered() {
        let lns = [0x07u8; 32];
        let target = [2u8; 32];
        let record = encode_v8_record("alice", &target, u64::MAX);
        let client = client_with("alice", &lns, record);
        let mut book = NameBook::default();
        let (found, name) = resolve(Some(&client), Some(lns), &mut book, "alice", 1_000).unwrap();
        assert_eq!(found, target);
        assert_eq!(name.as_deref(), Some("alice"));
        assert_eq!(book.label(&target), Some("alice"));
        assert!(book.display(&target).starts_with("alice ("));
    }

    #[test]
    fn unknown_expired_and_ownerless_names_fail_clearly() {
        let lns = [0x07u8; 32];
        let rpc = Arc::new(MockRpc::new());
        let program = base58(&lns);
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: Vec::<u8>::new() } } }),
        );
        rpc.push_ok("getAccountView", json!(null));
        let client = Client::new(rpc);
        let mut book = NameBook::default();
        assert_eq!(
            resolve(Some(&client), Some(lns), &mut book, "nobody", 0).unwrap_err(),
            NameError::UnknownName {
                name: "nobody".into()
            }
        );

        // A name nobody registered: its record account doesn't exist, the RPC answers null.
        assert_eq!(
            resolve(Some(&client), Some(lns), &mut book, "nobody", 0).unwrap_err(),
            NameError::UnknownName {
                name: "nobody".into()
            }
        );

        let expired = encode_v8_record("old", &[3u8; 32], 1_000);
        let client = client_with("old", &lns, expired);
        assert!(matches!(
            resolve(Some(&client), Some(lns), &mut book, "old", 1_001 + GRACE_MS).unwrap_err(),
            NameError::ExpiredName { .. }
        ));
    }

    #[test]
    fn a_name_without_lns_config_is_a_clear_error() {
        let mut book = NameBook::default();
        let error = resolve(None, None, &mut book, "alice", 0).unwrap_err();
        assert!(error.to_string().contains("--lns"));
    }

    #[test]
    fn forward_is_followed_one_hop_and_overrides_old_account() {
        let lns = [0x07u8; 32];
        let old_alice = [1u8; 32];
        let bob = [2u8; 32];
        let program_owned = base58(&lns);
        let program = program_owned.as_str();

        // alice still has an old account AND forward = "bob.lez": must resolve to bob.
        let rpc = Arc::new(MockRpc::new());
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: encode_v8_record_with_texts("alice", Some(&old_alice), u64::MAX, &[("forward", "Bob.LEZ")]) } } }),
        );
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: encode_v8_record("bob", &bob, u64::MAX) } } }),
        );
        let client = Client::new(rpc);
        let mut book = NameBook::default();
        let (found, name) = resolve(Some(&client), Some(lns), &mut book, "alice", 1_000).unwrap();
        assert_eq!(found, bob);
        assert_eq!(name.as_deref(), Some("alice"));
        assert_eq!(book.label(&bob), Some("alice"));

        // alice has account: None and forward = "bob": succeeds instead of NoOwner.
        let rpc = Arc::new(MockRpc::new());
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: encode_v8_record_with_texts("alice", None, u64::MAX, &[("forward", "bob")]) } } }),
        );
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: encode_v8_record("bob", &bob, u64::MAX) } } }),
        );
        let client = Client::new(rpc);
        let (found, _) = resolve(Some(&client), Some(lns), &mut book, "alice", 1_000).unwrap();
        assert_eq!(found, bob);

        // Self-forward is ignored and falls back to own account.
        let rpc = Arc::new(MockRpc::new());
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: encode_v8_record_with_texts("alice", Some(&old_alice), u64::MAX, &[("forward", "alice")]) } } }),
        );
        let client = Client::new(rpc);
        let (found, _) = resolve(Some(&client), Some(lns), &mut book, "alice", 1_000).unwrap();
        assert_eq!(found, old_alice);

        // Only one hop is followed: alice -> bob -> carol stops at bob.
        let rpc = Arc::new(MockRpc::new());
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: encode_v8_record_with_texts("alice", None, u64::MAX, &[("forward", "bob")]) } } }),
        );
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: encode_v8_record_with_texts("bob", Some(&bob), u64::MAX, &[("forward", "carol")]) } } }),
        );
        let client = Client::new(rpc);
        let (found, _) = resolve(Some(&client), Some(lns), &mut book, "alice", 1_000).unwrap();
        assert_eq!(found, bob);

        // Forwarding to an unregistered target fails with UnknownName(target).
        let rpc = Arc::new(MockRpc::new());
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: encode_v8_record_with_texts("alice", Some(&old_alice), u64::MAX, &[("forward", "ghost")]) } } }),
        );
        rpc.push_ok("getAccountView", json!(null));
        let client = Client::new(rpc);
        assert_eq!(
            resolve(Some(&client), Some(lns), &mut book, "alice", 1_000).unwrap_err(),
            NameError::UnknownName {
                name: "ghost".into()
            }
        );
    }
}
