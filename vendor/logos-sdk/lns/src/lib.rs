//! Logos Name Service: name ↔ account, ported from the program registry SDK.
//!
//! Read-only. Derivation follows logos-names v5–v8 (Argon2id + SHA-256), slot
//! identifiers follow v7/v8 tiered hashing (`logos-names/v7/tier/`), records
//! are version 1–8 (LNS v8), and sealed profiles are AES-256-GCM with the
//! `logos-names/v5/record` AAD. The LNS program id is a required argument:
//! there is no default anywhere in our repos.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use borsh::BorshDeserialize;
use logos_accounts::AccountId;
use logos_rpc::{Client, RpcError};
use sha2::{Digest, Sha256};
use std::fmt;

const DERIVATION_SALT: &[u8] = b"logos-names/v5";
const DERIVATION_MEMORY_KIB: u32 = 65_536;
const DERIVATION_PASSES: u32 = 3;
const DERIVATION_LANES: u32 = 1;
const ID_DOMAIN: &[u8] = b"logos-names/v5/id";
const KEY_DOMAIN: &[u8] = b"logos-names/v5/key";
const NAME_SEED_DOMAIN: &[u8] = b"logos-names/v5/name/";
const TIER_ID_DOMAIN: &[u8] = b"logos-names/v7/tier/";
const SUBNAME_SEED_DOMAIN: &[u8] = b"logos-names/v7/subname/";
const RECORD_SEAL: &[u8] = b"logos-names/v5/record";
const PDA_PREFIX: &[u8; 32] = b"/LEE/v0.2/AccountId/PDA/\x00\x00\x00\x00\x00\x00\x00\x00";
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const MAX_SEALED_RECORD_LEN: usize = 12 * 1024;
const MAX_NAME_LEN: usize = 32;
const GRACE_MS: u64 = 30 * 24 * 60 * 60 * 1000;
pub const NEVER: u64 = u64::MAX;

/// Number of length-based pricing tiers in LNS v7/v8: 5 chars (and admin-placed
/// 1–4), 6–7 chars, 8+ chars.
pub const PRICE_TIERS: usize = 3;
pub const PRICE_TIER_5: u8 = 0;
pub const PRICE_TIER_6_7: u8 = 1;
pub const PRICE_TIER_8_PLUS: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Derived {
    pub id: [u8; 32],
    pub key: [u8; 32],
}

/// Derive a name's base id and profile key. Deliberately slow (64 MiB, 3 passes);
/// cache the result.
pub fn derive(name: &str) -> Derived {
    let params = Params::new(
        DERIVATION_MEMORY_KIB,
        DERIVATION_PASSES,
        DERIVATION_LANES,
        Some(32),
    )
    .expect("the Argon2 parameters are valid");
    let mut master = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(name.as_bytes(), DERIVATION_SALT, &mut master)
        .expect("Argon2 accepts these inputs");
    let mut id = Sha256::new();
    id.update(ID_DOMAIN);
    id.update(master);
    let mut key = Sha256::new();
    key.update(KEY_DOMAIN);
    key.update(master);
    Derived {
        id: id.finalize().into(),
        key: key.finalize().into(),
    }
}

/// The pricing tier for a top-level name of byte length `len` (LNS v7/v8):
/// `0` (`PRICE_TIER_5`) for <=5 chars, `1` (`PRICE_TIER_6_7`) for 6–7 chars,
/// `2` (`PRICE_TIER_8_PLUS`) for 8+ chars.
pub const fn price_tier_for_len(len: usize) -> u8 {
    if len <= 5 {
        PRICE_TIER_5
    } else if len <= 7 {
        PRICE_TIER_6_7
    } else {
        PRICE_TIER_8_PLUS
    }
}

/// Derives the on-chain slot identifier of a top-level name from its base
/// identifier (`derive(name).id`) and length-based `price_tier` (LNS v7/v8).
pub fn tiered_id(base_id: &[u8; 32], price_tier: u8) -> [u8; 32] {
    assert!(
        usize::from(price_tier) < PRICE_TIERS,
        "price tier must be 0 (<=5 chars), 1 (6-7 chars), or 2 (8+ chars)"
    );
    let mut bytes = Vec::with_capacity(TIER_ID_DOMAIN.len() + 1 + 32);
    bytes.extend_from_slice(TIER_ID_DOMAIN);
    bytes.push(price_tier);
    bytes.extend_from_slice(base_id);
    sha256(&bytes)
}

/// Convenience: derives the LNS v7/v8 slot identifier for a normalized top-level `name`.
pub fn slot_id(name: &str, base_id: &[u8; 32]) -> [u8; 32] {
    tiered_id(base_id, price_tier_for_len(name.len()))
}

pub fn is_valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_NAME_LEN
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
        && bytes[0] != b'-'
        && bytes[bytes.len() - 1] != b'-'
        && !bytes.windows(2).any(|w| w == b"--")
}

fn is_shared_space(byte: char) -> bool {
    matches!(byte, ' ' | '\t' | '\n' | '\u{000b}' | '\u{000c}' | '\r')
}

/// Normalise a user-typed name: ASCII trim, lower-case, one `lns://` or `lns:` prefix,
/// one `@` prefix and one `.lez` suffix.
pub fn normalize_name(input: &str) -> String {
    let trimmed = input.trim_matches(is_shared_space);
    let mut text = trimmed.to_ascii_lowercase();
    if let Some(rest) = text
        .strip_prefix("lns://")
        .or_else(|| text.strip_prefix("lns:"))
    {
        text = rest.to_string();
    }
    if let Some(rest) = text.strip_prefix('@') {
        text = rest.to_string();
    }
    if let Some(rest) = text.strip_suffix(".lez") {
        text = rest.to_string();
    }
    text
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    Invalid,
    AccountId,
    Ambiguous,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NameError::Invalid => write!(f, "invalid name"),
            NameError::AccountId => write!(f, "a name cannot look like a 32-byte account id"),
            NameError::Ambiguous => write!(f, "ambiguous whitespace in the name"),
        }
    }
}

impl std::error::Error for NameError {}

pub fn parse_name(input: &str) -> Result<String, NameError> {
    let trimmed = input.trim_matches(is_shared_space);
    if trimmed
        .chars()
        .next()
        .is_some_and(|c| is_shared_space(c) || c == '\u{feff}')
        || trimmed
            .chars()
            .last()
            .is_some_and(|c| is_shared_space(c) || c == '\u{feff}')
    {
        return Err(NameError::Ambiguous);
    }
    let name = normalize_name(input);
    if !is_valid_name(&name) {
        return Err(NameError::Invalid);
    }
    if name.parse::<AccountId>().is_ok() {
        return Err(NameError::AccountId);
    }
    Ok(name)
}

fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// The name record is a public PDA under the LNS program for `id` (the tiered `slot_id` in v7/v8).
pub fn record_address(lns: &AccountId, id: &[u8; 32]) -> AccountId {
    let seed = sha256(&[NAME_SEED_DOMAIN, id].concat());
    let mut hash = Sha256::new();
    hash.update(PDA_PREFIX);
    hash.update(lns.value());
    hash.update(seed);
    AccountId::new(hash.finalize().into())
}

/// LNS v7/v8 record address for a normalized top-level `name` and its `derive(name).id`.
pub fn tiered_record_address(lns: &AccountId, name: &str, base_id: &[u8; 32]) -> AccountId {
    record_address(lns, &slot_id(name, base_id))
}

/// LNS v7/v8 subname record PDA under `lns` for `(parent_slot_id, sub_id)`.
pub fn subname_record_address(
    lns: &AccountId,
    parent_slot_id: &[u8; 32],
    sub_id: &[u8; 32],
) -> AccountId {
    let mut seed_input = Vec::with_capacity(SUBNAME_SEED_DOMAIN.len() + 64);
    seed_input.extend_from_slice(SUBNAME_SEED_DOMAIN);
    seed_input.extend_from_slice(parent_slot_id);
    seed_input.extend_from_slice(sub_id);
    let seed = sha256(&seed_input);
    let mut hash = Sha256::new();
    hash.update(PDA_PREFIX);
    hash.update(lns.value());
    hash.update(seed);
    AccountId::new(hash.finalize().into())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub account: Option<[u8; 32]>,
    pub texts: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry<'a> {
    Absent,
    One(&'a str),
    Duplicate,
}

impl Profile {
    pub fn text(&self, key: &str) -> Option<&str> {
        match self.entry(key) {
            Entry::One(value) => Some(value),
            _ => None,
        }
    }

    /// Duplicate keys fail closed: clients disagree on which one wins.
    pub fn entry(&self, key: &str) -> Entry<'_> {
        let mut found = None;
        for (candidate, value) in &self.texts {
            if candidate == key {
                if found.is_some() {
                    return Entry::Duplicate;
                }
                found = Some(value.as_str());
            }
        }
        found.map(Entry::One).unwrap_or(Entry::Absent)
    }
}

/// Subname primary sales settings on an LNS v8 `NameRecord`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubnameSale {
    pub price: u128,
    pub payout: [u8; 32],
}

/// Active secondary resale listing on an LNS v8 `NameRecord`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listing {
    pub price: u128,
    pub pay_to: [u8; 32],
    pub expires_at: Option<u64>,
    pub nonce: u64,
    pub in_market: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameRecord {
    pub version: u8,
    pub owner_tag: [u8; 32],
    pub expires: u64,
    pub profile: Option<Profile>,
    pub claimed: bool,
    /// Legacy v7 deed `(definition, nonce)`; `None` on v8 (which uses `nft_token_id`).
    pub deed: Option<([u8; 32], [u8; 32])>,
    /// LNS v8 length-based pricing tier (`0`, `1`, or `2`).
    pub price_tier: Option<u8>,
    /// LNS v8 hold generation token.
    pub generation: Option<[u8; 32]>,
    /// LNS v8 subname sale settings.
    pub subname_sale: Option<SubnameSale>,
    /// LNS v8 tied 1-of-1 NFT token ID (`lez_nft` v3).
    pub nft_token_id: Option<[u8; 32]>,
    /// LNS v8 LP-0001 deed shielding flag.
    pub nft_shielded: bool,
    /// LNS v8 secondary resale listing.
    pub listing: Option<Listing>,
    /// LNS v8 strictly monotonic listing counter.
    pub listing_nonce: u64,
    /// LNS v8 sites directory page index if currently listed.
    pub site_listed: Option<u16>,
}

impl NameRecord {
    pub fn gone(&self, now_ms: u64) -> bool {
        self.expires != NEVER && now_ms >= self.expires.saturating_add(GRACE_MS)
    }
}

#[derive(Debug)]
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(len)?;
        let slice = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }
    fn bool(&mut self, label: &str) -> Result<bool, RpcError> {
        match self
            .u8()
            .ok_or_else(|| RpcError::Parse(format!("name record has no {label}")))?
        {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(RpcError::Parse(format!("invalid {label}"))),
        }
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2)
            .map(|bytes| u16::from_le_bytes(bytes.try_into().unwrap()))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8)
            .map(|bytes| u64::from_le_bytes(bytes.try_into().unwrap()))
    }
    fn u128(&mut self) -> Option<u128> {
        self.take(16)
            .map(|bytes| u128::from_le_bytes(bytes.try_into().unwrap()))
    }
    fn array32(&mut self) -> Option<[u8; 32]> {
        self.take(32).map(|bytes| bytes.try_into().unwrap())
    }
    fn done(&self) -> bool {
        self.at == self.bytes.len()
    }
}

#[derive(BorshDeserialize, borsh::BorshSerialize)]
struct ProfileWire {
    name: String,
    account: Option<[u8; 32]>,
    npk: Option<[u8; 32]>,
    vpk: Vec<u8>,
    texts: Vec<(String, String)>,
}

/// Open a sealed profile. A wrong key or a wrong name reads as `None` rather
/// than as a different person's data.
pub fn open_profile(key: &[u8; 32], sealed: &[u8], name: &str) -> Option<Profile> {
    if sealed.len() < NONCE_LEN + TAG_LEN || sealed.len() > MAX_SEALED_RECORD_LEN {
        return None;
    }
    let (nonce, body) = sealed.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: body,
                aad: RECORD_SEAL,
            },
        )
        .ok()?;
    // Plaintext is zero-padded to a 256-byte multiple; find the longest valid Borsh
    // prefix rather than trimming trailing zeroes (an empty `texts` vec ends in 0u32).
    let mut decoded = None;
    for end in (1..=plaintext.len()).rev() {
        if let Ok(wire) = ProfileWire::try_from_slice(&plaintext[..end]) {
            decoded = Some(wire);
            break;
        }
    }
    let wire = decoded?;
    (wire.name == name).then_some(Profile {
        name: wire.name,
        account: wire.account,
        texts: wire.texts,
    })
}

/// Decode a version 1–8 name record. Version 6 adds `claimed`; version 7 adds
/// a legacy deed; version 8 matches `names_core::NameRecord` (`price_tier`,
/// `generation`, `subname_sale`, `nft_token_id`, `nft_shielded`, `listing`,
/// `listing_nonce`, `site_listed`). Trailing bytes are always rejected.
pub fn decode_record(bytes: &[u8], key: &[u8; 32], name: &str) -> Result<NameRecord, RpcError> {
    let mut reader = Reader { bytes, at: 0 };
    let version = reader
        .u8()
        .ok_or_else(|| RpcError::Parse("empty name record".into()))?;
    if !(1..=8).contains(&version) {
        return Err(RpcError::Parse(format!(
            "unknown name record version {}",
            version
        )));
    }
    let owner_tag = reader
        .array32()
        .ok_or_else(|| RpcError::Parse("name record has no owner tag".into()))?;
    let expires = reader
        .u64()
        .ok_or_else(|| RpcError::Parse("name record has no expiry".into()))?;
    let sealed_len = reader
        .u32()
        .ok_or_else(|| RpcError::Parse("name record has no profile length".into()))?
        as usize;
    let sealed = reader
        .take(sealed_len)
        .ok_or_else(|| RpcError::Parse("name record profile is truncated".into()))?;
    let claimed = if version >= 6 {
        reader.bool("claimed flag")?
    } else {
        false
    };

    let mut deed = None;
    let mut price_tier = None;
    let mut generation = None;
    let mut subname_sale = None;
    let mut nft_token_id = None;
    let mut nft_shielded = false;
    let mut listing = None;
    let mut listing_nonce = 0;
    let mut site_listed = None;

    if version == 7 {
        deed = match reader
            .u8()
            .ok_or_else(|| RpcError::Parse("name record has no deed tag".into()))?
        {
            0 => None,
            1 => Some((
                reader
                    .array32()
                    .ok_or_else(|| RpcError::Parse("bad deed definition".into()))?,
                reader
                    .array32()
                    .ok_or_else(|| RpcError::Parse("bad deed nonce".into()))?,
            )),
            other => return Err(RpcError::Parse(format!("bad deed tag {}", other))),
        };
    } else if version == 8 {
        let tier = reader
            .u8()
            .ok_or_else(|| RpcError::Parse("name record has no price_tier".into()))?;
        if usize::from(tier) >= PRICE_TIERS {
            return Err(RpcError::Parse(format!("invalid price_tier {}", tier)));
        }
        price_tier = Some(tier);
        generation = Some(
            reader
                .array32()
                .ok_or_else(|| RpcError::Parse("name record has no generation".into()))?,
        );
        subname_sale = match reader
            .u8()
            .ok_or_else(|| RpcError::Parse("name record has no subname_sale tag".into()))?
        {
            0 => None,
            1 => Some(SubnameSale {
                price: reader
                    .u128()
                    .ok_or_else(|| RpcError::Parse("bad subname_sale price".into()))?,
                payout: reader
                    .array32()
                    .ok_or_else(|| RpcError::Parse("bad subname_sale payout".into()))?,
            }),
            other => return Err(RpcError::Parse(format!("bad subname_sale tag {}", other))),
        };
        nft_token_id = Some(
            reader
                .array32()
                .ok_or_else(|| RpcError::Parse("name record has no nft_token_id".into()))?,
        );
        nft_shielded = reader.bool("nft_shielded flag")?;
        listing = match reader
            .u8()
            .ok_or_else(|| RpcError::Parse("name record has no listing tag".into()))?
        {
            0 => None,
            1 => {
                let price = reader
                    .u128()
                    .ok_or_else(|| RpcError::Parse("bad listing price".into()))?;
                let pay_to = reader
                    .array32()
                    .ok_or_else(|| RpcError::Parse("bad listing pay_to".into()))?;
                let expires_at = match reader
                    .u8()
                    .ok_or_else(|| RpcError::Parse("bad listing expires_at tag".into()))?
                {
                    0 => None,
                    1 => Some(
                        reader
                            .u64()
                            .ok_or_else(|| RpcError::Parse("bad listing expires_at".into()))?,
                    ),
                    other => {
                        return Err(RpcError::Parse(format!(
                            "bad listing expires_at tag {}",
                            other
                        )));
                    }
                };
                let nonce = reader
                    .u64()
                    .ok_or_else(|| RpcError::Parse("bad listing nonce".into()))?;
                let in_market = reader.bool("listing in_market flag")?;
                Some(Listing {
                    price,
                    pay_to,
                    expires_at,
                    nonce,
                    in_market,
                })
            }
            other => return Err(RpcError::Parse(format!("bad listing tag {}", other))),
        };
        listing_nonce = reader
            .u64()
            .ok_or_else(|| RpcError::Parse("name record has no listing_nonce".into()))?;
        site_listed = match reader
            .u8()
            .ok_or_else(|| RpcError::Parse("name record has no site_listed tag".into()))?
        {
            0 => None,
            1 => Some(
                reader
                    .u16()
                    .ok_or_else(|| RpcError::Parse("bad site_listed page".into()))?,
            ),
            other => return Err(RpcError::Parse(format!("bad site_listed tag {}", other))),
        };
    }

    if !reader.done() {
        return Err(RpcError::Parse("trailing bytes in name record".into()));
    }
    let profile = open_profile(key, sealed, name);
    Ok(NameRecord {
        version,
        owner_tag,
        expires,
        profile,
        claimed,
        deed,
        price_tier,
        generation,
        subname_sale,
        nft_token_id,
        nft_shielded,
        listing,
        listing_nonce,
        site_listed,
    })
}

/// Resolve a top-level LNS v8 name with one `getAccountView` call using its
/// tiered slot ID. Returns `None` for an absent, empty or lapsed record.
pub fn resolve(
    client: &Client,
    lns: &AccountId,
    name: &str,
    derived: &Derived,
    now_ms: u64,
) -> Result<Option<NameRecord>, RpcError> {
    let record = tiered_record_address(lns, name, &derived.id);
    let bytes = client.get_actor_state(
        &logos_accounts::format_account(&record),
        &logos_accounts::format_account(lns),
    )?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let record = decode_record(&bytes, &derived.key, name)?;
    Ok((!record.gone(now_ms)).then_some(record))
}

#[cfg(test)]
mod tests {
    use super::*;
    use logos_rpc::{json, MockRpc};
    use std::sync::Arc;

    #[test]
    fn derivation_matches_spec_vectors() {
        // SPEC section 10 vectors shared with the registry SDK's lns.rs tests.
        let cases = [
            (
                "jef",
                "7041d9e447f06bdfe327d870402b1524cfe38bd03445b8fc3d0e87bc978eb763",
                "aad91a1a3dd0fb56a213212fbea58fe25d9139db42fc59ce2116c3cfa3440088",
            ),
            (
                "logos",
                "4a8bf61b00dbc63907a935aa15ed534bb32d866978aa1f2128f9b6f37e0c4025",
                "d67dd628fa51fa62bd32ea82c3e9ff1b67f93b01103be956eaebc52f1699df44",
            ),
        ];
        for (name, id, key) in cases {
            let derived = derive(name);
            assert_eq!(hex::encode(derived.id), id, "id for {}", name);
            assert_eq!(hex::encode(derived.key), key, "key for {}", name);
        }
    }

    #[test]
    fn record_address_matches_the_pda_rule() {
        let program = AccountId::new([0x07; 32]);
        let derived = derive("jef");
        assert_eq!(
            logos_accounts::format_account(&record_address(&program, &derived.id)),
            "5b5xVGob2GYvrq21MSuxm1MfieucDEy9yxhDwdXndbpD"
        );
    }

    #[test]
    fn tiered_slot_ids_follow_length_tiers() {
        assert_eq!(price_tier_for_len(3), PRICE_TIER_5);
        assert_eq!(price_tier_for_len(5), PRICE_TIER_5);
        assert_eq!(price_tier_for_len(6), PRICE_TIER_6_7);
        assert_eq!(price_tier_for_len(7), PRICE_TIER_6_7);
        assert_eq!(price_tier_for_len(8), PRICE_TIER_8_PLUS);

        let base = [0x42u8; 32];
        let tier0 = tiered_id(&base, PRICE_TIER_5);
        let tier1 = tiered_id(&base, PRICE_TIER_6_7);
        let expected0 = sha256(&[TIER_ID_DOMAIN, &[0u8], &base].concat());
        assert_eq!(tier0, expected0);
        assert_ne!(tier0, tier1);
        assert_eq!(slot_id("alice", &base), tier0);
        assert_eq!(slot_id("alicia", &base), tier1);
        assert_eq!(
            tiered_record_address(&AccountId::new([0x07; 32]), "alice", &base),
            record_address(&AccountId::new([0x07; 32]), &tier0)
        );
    }

    #[test]
    fn name_normalisation_and_validation() {
        for input in [
            "Jef",
            "@jef",
            "lns:jef",
            "lns://jef",
            "Jef.LEZ",
            " jef \n",
            "LNS:@JEF.lez",
        ] {
            assert_eq!(normalize_name(input), "jef", "{}", input);
        }
        assert!(parse_name("jef").is_ok());
        assert!(parse_name("a-b-c").is_ok());
        assert_eq!(parse_name("jef.eth").unwrap_err(), NameError::Invalid);
        assert_eq!(parse_name("-jef").unwrap_err(), NameError::Invalid);
        assert_eq!(parse_name("a--b").unwrap_err(), NameError::Invalid);
        assert_eq!(parse_name("\u{feff}jef").unwrap_err(), NameError::Ambiguous);
    }

    fn seal(
        name: &str,
        key: &[u8; 32],
        account: Option<[u8; 32]>,
        texts: &[(&str, &str)],
    ) -> Vec<u8> {
        let wire = ProfileWire {
            name: name.to_string(),
            account,
            npk: None,
            vpk: Vec::new(),
            texts: texts
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        };
        let mut plain = borsh::to_vec(&wire).unwrap();
        while plain.len() % 256 != 0 {
            plain.push(0);
        }
        let nonce = [0u8; NONCE_LEN];
        let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
        let sealed = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &plain,
                    aad: RECORD_SEAL,
                },
            )
            .unwrap();
        [nonce.as_slice(), sealed.as_slice()].concat()
    }

    fn record_bytes_v7(
        version: u8,
        sealed: &[u8],
        claimed: Option<u8>,
        deed: Option<u8>,
    ) -> Vec<u8> {
        let mut bytes = vec![version];
        bytes.extend_from_slice(&[1u8; 32]);
        bytes.extend_from_slice(&10_000u64.to_le_bytes());
        bytes.extend_from_slice(&(sealed.len() as u32).to_le_bytes());
        bytes.extend_from_slice(sealed);
        if version >= 6 {
            bytes.push(claimed.unwrap_or(0));
        }
        if version >= 7 {
            bytes.push(deed.unwrap_or(0));
        }
        bytes
    }

    fn record_bytes_v8(
        sealed: &[u8],
        expires: u64,
        price_tier: u8,
        sale: Option<SubnameSale>,
        listing: Option<Listing>,
        site_listed: Option<u16>,
    ) -> Vec<u8> {
        let mut bytes = vec![8u8];
        bytes.extend_from_slice(&[1u8; 32]); // owner
        bytes.extend_from_slice(&expires.to_le_bytes());
        bytes.extend_from_slice(&(sealed.len() as u32).to_le_bytes());
        bytes.extend_from_slice(sealed);
        bytes.push(0); // claimed
        bytes.push(price_tier);
        bytes.extend_from_slice(&[2u8; 32]); // generation
        match sale {
            None => bytes.push(0),
            Some(s) => {
                bytes.push(1);
                bytes.extend_from_slice(&s.price.to_le_bytes());
                bytes.extend_from_slice(&s.payout);
            }
        }
        bytes.extend_from_slice(&[3u8; 32]); // nft_token_id
        bytes.push(0); // nft_shielded
        match listing {
            None => bytes.push(0),
            Some(l) => {
                bytes.push(1);
                bytes.extend_from_slice(&l.price.to_le_bytes());
                bytes.extend_from_slice(&l.pay_to);
                match l.expires_at {
                    None => bytes.push(0),
                    Some(exp) => {
                        bytes.push(1);
                        bytes.extend_from_slice(&exp.to_le_bytes());
                    }
                }
                bytes.extend_from_slice(&l.nonce.to_le_bytes());
                bytes.push(u8::from(l.in_market));
            }
        }
        bytes.extend_from_slice(&5u64.to_le_bytes()); // listing_nonce
        match site_listed {
            None => bytes.push(0),
            Some(page) => {
                bytes.push(1);
                bytes.extend_from_slice(&page.to_le_bytes());
            }
        }
        bytes
    }

    #[test]
    fn sealed_profile_opens_only_with_the_right_key_and_name() {
        let derived = derive("jef");
        let target = [9u8; 32];
        let sealed = seal("jef", &derived.key, Some(target), &[("chat", "hi")]);
        let profile = open_profile(&derived.key, &sealed, "jef").unwrap();
        assert_eq!(profile.text("chat"), Some("hi"));
        assert_eq!(profile.account, Some(target));
        assert!(open_profile(&derived.key, &sealed, "ada").is_none());
        assert!(open_profile(&[0u8; 32], &sealed, "jef").is_none());

        // Empty texts ends in 4 zero bytes in Borsh; unpadding must keep them.
        let empty_texts = seal("jef", &derived.key, Some(target), &[]);
        let profile = open_profile(&derived.key, &empty_texts, "jef").unwrap();
        assert_eq!(profile.account, Some(target));
        assert!(profile.texts.is_empty());
    }

    #[test]
    fn record_decoding_accepts_v7_and_v8_and_fails_closed() {
        let derived = derive("logos");
        let sealed = seal("logos", &derived.key, None, &[]);
        let record = decode_record(
            &record_bytes_v7(7, &sealed, Some(0), Some(0)),
            &derived.key,
            "logos",
        )
        .unwrap();
        assert_eq!(record.version, 7);
        assert_eq!(record.owner_tag, [1u8; 32]);
        assert!(record.deed.is_none());

        // v8 minimal (all Option fields None).
        let v8_min = decode_record(
            &record_bytes_v8(&sealed, 10_000, PRICE_TIER_5, None, None, None),
            &derived.key,
            "logos",
        )
        .unwrap();
        assert_eq!(v8_min.version, 8);
        assert_eq!(v8_min.price_tier, Some(PRICE_TIER_5));
        assert_eq!(v8_min.generation, Some([2u8; 32]));
        assert_eq!(v8_min.nft_token_id, Some([3u8; 32]));
        assert_eq!(v8_min.listing_nonce, 5);
        assert!(v8_min.listing.is_none());
        assert!(v8_min.site_listed.is_none());

        // v8 full (all Option fields Some).
        let sale = SubnameSale {
            price: 500,
            payout: [4u8; 32],
        };
        let listing = Listing {
            price: 9_999,
            pay_to: [5u8; 32],
            expires_at: Some(20_000),
            nonce: 5,
            in_market: true,
        };
        let v8_full = decode_record(
            &record_bytes_v8(
                &sealed,
                10_000,
                PRICE_TIER_5,
                Some(sale),
                Some(listing),
                Some(2),
            ),
            &derived.key,
            "logos",
        )
        .unwrap();
        assert_eq!(v8_full.subname_sale, Some(sale));
        assert_eq!(v8_full.listing, Some(listing));
        assert_eq!(v8_full.site_listed, Some(2));

        // Fail closed on bad tags, bad tier, trailing bytes, unknown version.
        assert!(decode_record(
            &record_bytes_v7(7, &sealed, Some(0), Some(2)),
            &derived.key,
            "logos"
        )
        .is_err());
        assert!(decode_record(
            &record_bytes_v8(&sealed, 10_000, 3, None, None, None),
            &derived.key,
            "logos"
        )
        .is_err());
        let mut trailing = record_bytes_v8(&sealed, 10_000, PRICE_TIER_5, None, None, None);
        trailing.push(9);
        assert!(decode_record(&trailing, &derived.key, "logos").is_err());
        assert!(decode_record(
            &record_bytes_v7(99, &sealed, Some(0), None),
            &derived.key,
            "logos"
        )
        .is_err());
    }

    #[test]
    fn resolve_uses_tiered_slot_id_and_decodes_v8() {
        let rpc = Arc::new(MockRpc::new());
        let derived = derive("jef");
        let lns = AccountId::new([0x07; 32]);
        let target = [8u8; 32];
        let sealed = seal("jef", &derived.key, Some(target), &[("chat", "hi")]);
        let record = record_bytes_v8(&sealed, 10_000, PRICE_TIER_5, None, None, None);
        let program = logos_accounts::format_account(&lns);
        rpc.push_ok(
            "getAccountView",
            json!({ "data": { "actor_states": { program: record } } }),
        );
        let client = Client::new(rpc.clone());
        let found = resolve(&client, &lns, "jef", &derived, 1_000)
            .unwrap()
            .unwrap();
        let profile = found.profile.unwrap();
        assert_eq!(profile.text("chat"), Some("hi"));
        assert_eq!(profile.account, Some(target));
        assert_eq!(rpc.call_count("getAccountView"), 1);
        let asked_account = rpc.calls()[0].params[0]["account_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            asked_account,
            logos_accounts::format_account(&tiered_record_address(&lns, "jef", &derived.id))
        );
    }
}
