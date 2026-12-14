//! Editable network profiles for LEZ v0.4.1 (feature `names`).
//!
//! Default profile: the official Logos LEZ v0.4.1 testnet (`networks/lez-testnet.json`),
//! with RPC URL, channel ID, zone ID, LEZ version and program IDs in one editable JSON
//! profile rather than hard-coded constants. Supports both the `lez-testnet.json` schema
//! (`lez_version`, `channel_id`, `zone_id`, `programs`) and the `names-network/1` / `/2`
//! schema.

use crate::names::{parse_address, RpcClient};
use serde_json::Value;
use vesting_core::AccountId;

/// Built-in default profile: official Logos LEZ v0.4.1 testnet (`networks/lez-testnet.json`).
pub const DEFAULT_PROFILE_JSON: &str = include_str!("../../networks/lez-testnet.json");

/// Supported LEZ versions metadata (`networks/lez-versions.json`).
pub const LEZ_VERSIONS_JSON: &str = include_str!("../../networks/lez-versions.json");

/// The LEZ protocol version this build targets.
pub const LEZ_VERSION: &str = "0.4.1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkProfile {
    pub name: String,
    pub lez_version: String,
    pub rpc: String,
    pub channel_id: String,
    pub zone_id: String,
    pub vesting: Option<AccountId>,
    pub token: Option<AccountId>,
    pub ata: Option<AccountId>,
    pub lns_registry: Option<AccountId>,
    pub nft: Option<AccountId>,
    pub vesting_floor: Option<u64>,
    /// Earlier Vest deployments (`programs.vesting_legacy`): their schedules are read, claimed and
    /// cancelled with their own token program, and no new schedule is made there.
    pub vesting_legacy: Vec<LegacyVesting>,
    pub source: String,
}

/// One earlier Vest deployment of a network (`programs.vesting_legacy[]`:
/// `{id, floor_block, token}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacyVesting {
    /// The Vest program.
    pub id: AccountId,
    /// No transaction of this program before this block (`floor_block`).
    pub floor: Option<u64>,
    /// The token program its write-once config pins (`token`).
    pub token: Option<AccountId>,
}

impl NetworkProfile {
    /// The earlier deployment whose Vest program is `program`, if `program` is one.
    pub fn legacy(&self, program: &AccountId) -> Option<&LegacyVesting> {
        if self.vesting.as_ref() == Some(program) {
            return None;
        }
        self.vesting_legacy.iter().find(|l| &l.id == program)
    }

    /// True when `program` is one of this network's earlier Vest deployments.
    pub fn is_legacy(&self, program: &AccountId) -> bool {
        self.legacy(program).is_some()
    }

    /// The token program of the Vest program in use: an earlier deployment's own (`token` of its
    /// `vesting_legacy` entry), else the network's `programs.token`. `None` (no program given)
    /// is the default deployment.
    pub fn token_for(&self, program: Option<&AccountId>) -> Option<AccountId> {
        match program.and_then(|p| self.legacy(p)) {
            Some(legacy) => legacy.token,
            None => self.token,
        }
    }

    /// Parse `zone_id` as 32 bytes when pinned, or `None` if empty.
    pub fn zone_id_bytes(&self) -> Result<Option<[u8; 32]>, String> {
        if self.zone_id.is_empty() {
            return Ok(None);
        }
        parse_hex32(&self.zone_id, "zone_id").map(Some)
    }
}

/// Parse a 64-character hex identifier (optional `0x` prefix) into 32 bytes.
pub fn parse_hex32(text: &str, field: &str) -> Result<[u8; 32], String> {
    let bare = text
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    let bytes = hex::decode(bare).map_err(|e| format!("{field}: invalid hex '{text}': {e}"))?;
    bytes
        .try_into()
        .map_err(|_| format!("{field}: expected 32 bytes (64 hex chars), got '{text}'"))
}

fn parse_program_entry(file: &Value, role: &str) -> Result<Option<AccountId>, String> {
    let entry = file.pointer(&format!("/programs/{role}"));
    let raw = match entry {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(id)) => id.trim(),
        Some(Value::Object(map)) => match map.get("id") {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::String(id)) => id.trim(),
            Some(_) => return Err(format!("programs.{role}.id must be a string")),
        },
        Some(_) => return Err(format!("programs.{role} must be a string or object")),
    };
    if raw.is_empty() {
        return Ok(None);
    }
    parse_address(raw)
        .map(Some)
        .ok_or_else(|| format!("programs.{role} '{raw}' is not a 32-byte account"))
}

/// `programs.vesting_legacy`: a list of `{id, floor_block?, token?}` (ids base58 or hex).
fn parse_legacy(file: &Value) -> Result<Vec<LegacyVesting>, String> {
    let list = match file.pointer("/programs/vesting_legacy") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(list)) => list,
        Some(_) => return Err("programs.vesting_legacy must be a list".into()),
    };
    let mut out = Vec::with_capacity(list.len());
    for (index, entry) in list.iter().enumerate() {
        let field = |key: &str| -> Result<Option<AccountId>, String> {
            match entry.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
                Some(Value::String(text)) => {
                    parse_address(text.trim()).map(Some).ok_or_else(|| {
                        format!(
                            "programs.vesting_legacy[{index}].{key} '{}' is not a 32-byte account",
                            text.trim()
                        )
                    })
                }
                Some(_) => Err(format!(
                    "programs.vesting_legacy[{index}].{key} must be a string"
                )),
            }
        };
        if !entry.is_object() {
            return Err(format!(
                "programs.vesting_legacy[{index}] must be an object"
            ));
        }
        let id =
            field("id")?.ok_or_else(|| format!("programs.vesting_legacy[{index}] needs an id"))?;
        out.push(LegacyVesting {
            id,
            floor: entry.get("floor_block").and_then(Value::as_u64),
            token: field("token")?,
        });
    }
    Ok(out)
}

/// Parse a network profile JSON document (`lez-testnet.json` or `names-network/1` / `/2`).
/// Refuses profiles targeting another LEZ version or incompatible wire family.
pub fn parse_profile(text: &str, source: &str) -> Result<NetworkProfile, String> {
    let file: Value =
        serde_json::from_str(text).map_err(|e| format!("network profile {source}: {e}"))?;
    let text_field = |key: &str| {
        file.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };

    let format = text_field("format");
    if !format.is_empty() && !matches!(format.as_str(), "names-network/1" | "names-network/2") {
        return Err(format!(
            "network profile {source}: format '{format}' is not supported"
        ));
    }

    let lez_version = text_field("lez_version");
    let lez_line = text_field("lez");
    if !lez_version.is_empty() && lez_version != LEZ_VERSION {
        return Err(format!(
            "network profile {source}: LEZ {lez_version} (this build speaks LEZ {LEZ_VERSION} only)"
        ));
    }
    if !lez_line.is_empty() && lez_line != "0.4" && lez_line != LEZ_VERSION {
        return Err(format!(
            "network profile {source}: LEZ {lez_line} (this build speaks LEZ {LEZ_VERSION} only)"
        ));
    }
    if let Some(wire) = file.pointer("/lez_release/wire").and_then(Value::as_str) {
        if wire != LEZ_VERSION {
            return Err(format!(
                "this build can't use this network (wire '{wire}'); expected '{LEZ_VERSION}'"
            ));
        }
    }

    let channel_id = {
        let ch = text_field("channel_id");
        if !ch.is_empty() {
            ch
        } else {
            text_field("chain_id")
        }
    }
    .trim_start_matches("0x")
    .to_lowercase();

    let zone_id = text_field("zone_id")
        .trim_start_matches("0x")
        .to_lowercase();
    if !zone_id.is_empty() {
        parse_hex32(&zone_id, "zone_id")?;
    }

    let lns_registry = match parse_program_entry(&file, "lns_registry")? {
        Some(id) => Some(id),
        None => match parse_program_entry(&file, "registry")? {
            Some(id) => Some(id),
            None => file
                .get("registry")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(parse_address),
        },
    };

    let vesting = parse_program_entry(&file, "vesting")?;
    // The default deployment is never also an earlier one.
    let vesting_legacy: Vec<LegacyVesting> = parse_legacy(&file)?
        .into_iter()
        .filter(|l| Some(l.id) != vesting)
        .collect();

    Ok(NetworkProfile {
        name: text_field("name"),
        lez_version: if lez_version.is_empty() {
            LEZ_VERSION.to_string()
        } else {
            lez_version
        },
        rpc: text_field("rpc"),
        channel_id,
        zone_id,
        vesting,
        token: parse_program_entry(&file, "token")?,
        ata: parse_program_entry(&file, "ata")?,
        lns_registry,
        nft: parse_program_entry(&file, "nft")?,
        vesting_floor: file
            .pointer("/programs/vesting/floor_block")
            .and_then(Value::as_u64),
        vesting_legacy,
        source: source.to_string(),
    })
}

/// The built-in default profile (official LEZ v0.4.1 testnet).
pub fn default_profile() -> NetworkProfile {
    parse_profile(DEFAULT_PROFILE_JSON, "built-in")
        .expect("the built-in lez-testnet profile parses")
}

/// Load a named built-in profile (`"lez-testnet"`, `"testnet"`, `"default"`) or a JSON file path.
pub fn load_profile(name_or_path: &str) -> Result<NetworkProfile, String> {
    let trimmed = name_or_path.trim();
    if matches!(trimmed, "" | "default" | "lez-testnet" | "testnet") {
        return Ok(default_profile());
    }
    let text = std::fs::read_to_string(trimmed).map_err(|e| format!("{trimmed}: {e}"))?;
    parse_profile(&text, trimmed)
}

fn decode_hex_rpc(answer: Value, method: &str) -> Result<String, String> {
    match answer {
        Value::String(id) => Ok(id.trim_start_matches("0x").to_lowercase()),
        Value::Array(bytes) => Ok(bytes
            .iter()
            .filter_map(Value::as_u64)
            .map(|b| format!("{:02x}", b as u8))
            .collect()),
        other => Err(format!("{method}: unexpected answer {other}")),
    }
}

/// Query `getChannelId` from an RPC client, returning lower-case hex.
pub fn fetch_channel_id(client: &RpcClient) -> Result<String, String> {
    let answer = client
        .call("getChannelId", serde_json::json!([]))
        .map_err(|e| format!("getChannelId: {e}"))?;
    decode_hex_rpc(answer, "getChannelId")
}

/// Query `getZoneId` from an RPC client (LEZ v0.4.1), returning lower-case hex.
pub fn fetch_zone_id(client: &RpcClient) -> Result<String, String> {
    let answer = client
        .call("getZoneId", serde_json::json!([]))
        .map_err(|e| format!("getZoneId: {e}"))?;
    decode_hex_rpc(answer, "getZoneId")
}

/// True when `url` points to a loopback host (`localhost`, `127.0.0.1`, `[::1]`).
pub fn is_loopback_rpc(url: &str) -> bool {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    let authority = without_scheme.split('/').next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

/// True when `url` targets the official Logos LEZ v0.4.1 testnet RPC from the built-in profile.
pub fn is_official_testnet_rpc(url: &str) -> bool {
    let trimmed = url.trim().trim_end_matches('/');
    let official = default_profile().rpc;
    !trimmed.is_empty() && trimmed.eq_ignore_ascii_case(official.trim_end_matches('/'))
}

/// Resolve the effective canonical token program id, refusing overrides when targeting a pinned
/// network profile or the official testnet RPC (`docs/CANONICAL-TOKEN-DESIGN.md` §2).
///
/// Overrides are permitted only on local loopback RPCs or custom profiles without a pinned
/// `programs.token` entry.
pub fn resolve_token_program(
    explicit: Option<AccountId>,
    profile: Option<&NetworkProfile>,
    rpc: Option<&str>,
    rpc_overridden: bool,
) -> Result<Option<AccountId>, String> {
    resolve_token_program_for(explicit, profile, rpc, rpc_overridden, None)
}

/// [`resolve_token_program`] for the Vest program in use (`None`: the default deployment). An
/// earlier deployment listed in `programs.vesting_legacy` pins its own token program (the
/// first Vest deployment on the testnet: DtFUN7), and an override is checked against that one.
pub fn resolve_token_program_for(
    explicit: Option<AccountId>,
    profile: Option<&NetworkProfile>,
    rpc: Option<&str>,
    rpc_overridden: bool,
    program: Option<&AccountId>,
) -> Result<Option<AccountId>, String> {
    let pinned = if rpc.is_some_and(is_official_testnet_rpc) {
        default_profile().token_for(program)
    } else if let Some(p) = profile {
        let same_rpc = !rpc_overridden
            || rpc.is_some_and(|r| {
                r.trim()
                    .trim_end_matches('/')
                    .eq_ignore_ascii_case(p.rpc.trim().trim_end_matches('/'))
            });
        if same_rpc {
            p.token_for(program)
        } else {
            None
        }
    } else {
        None
    };

    if let Some(requested) = explicit {
        if let Some(expected) = pinned {
            if requested != expected {
                return Err(format!(
                    "Vest only accepts tokens made with the network's token program: cannot override --token-program on this network (pinned to {}, got {}).",
                    crate::names::base58(&expected),
                    crate::names::base58(&requested)
                ));
            }
        }
        return Ok(Some(requested));
    }

    Ok(pinned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_is_official_v041_testnet() {
        let p = default_profile();
        assert_eq!(p.name, "lez-testnet");
        assert_eq!(p.lez_version, "0.4.1");
        assert_eq!(p.rpc, "https://testnet.lez.logos.co");
        assert_eq!(
            p.channel_id,
            "0404040404040404040404040404040404040404040404040404040404040404"
        );
        assert_eq!(
            p.zone_id,
            "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb"
        );
        assert!(p.zone_id_bytes().unwrap().is_some());
        // Every new schedule goes to Vest Ag79c (2026-12-10).
        assert_eq!(
            p.vesting.map(|id| crate::names::base58(&id)),
            Some("Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE".to_string())
        );
        assert_eq!(p.vesting_floor, Some(12604));
        assert_eq!(
            // Logos's official token program since 2026-12-10 (the first deployment, on DtFUN7,
            // is in programs.vesting_legacy).
            p.token.map(|id| crate::names::base58(&id)),
            Some("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y".to_string())
        );
        assert_eq!(
            p.lns_registry.map(|id| crate::names::base58(&id)),
            Some("7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U".to_string())
        );
    }

    const NEW_VEST: &str = "Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE";
    const OLD_VEST: &str = "H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN";
    const OFFICIAL_TOKEN: &str = "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y";
    const OLD_TOKEN: &str = "DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD";

    fn id(text: &str) -> AccountId {
        parse_address(text).unwrap()
    }

    #[test]
    fn default_profile_lists_the_first_deployment_as_legacy() {
        let p = default_profile();
        assert_eq!(
            p.vesting_legacy,
            vec![LegacyVesting {
                id: id(OLD_VEST),
                floor: Some(2690),
                token: Some(id(OLD_TOKEN)),
            }]
        );
        assert!(p.is_legacy(&id(OLD_VEST)));
        assert!(!p.is_legacy(&id(NEW_VEST)));
        // Token resolution is per program: the old deployment keeps DtFUN7, the new one and the
        // default use FWX7CE.
        assert_eq!(p.token_for(Some(&id(OLD_VEST))), Some(id(OLD_TOKEN)));
        assert_eq!(p.token_for(Some(&id(NEW_VEST))), Some(id(OFFICIAL_TOKEN)));
        assert_eq!(p.token_for(None), Some(id(OFFICIAL_TOKEN)));
        // A program the profile doesn't list falls back to programs.token.
        assert_eq!(p.token_for(Some(&[0x42u8; 32])), Some(id(OFFICIAL_TOKEN)));
    }

    #[test]
    fn vesting_legacy_parses_and_refuses_bad_entries() {
        let text = format!(
            r#"{{"name":"x","lez_version":"0.4.1","rpc":"https://x",
                "programs":{{"vesting":{{"id":"{NEW_VEST}","floor_block":5}},"token":"{OFFICIAL_TOKEN}",
                "vesting_legacy":[{{"id":"{OLD_VEST}","floor_block":2,"token":"{OLD_TOKEN}"}},
                                  {{"id":"{NEW_VEST}","floor_block":9}}]}}}}"#
        );
        let p = parse_profile(&text, "t").unwrap();
        // The default deployment listed again under vesting_legacy is dropped from it.
        assert_eq!(p.vesting_legacy.len(), 1);
        assert_eq!(p.vesting_legacy[0].id, id(OLD_VEST));
        assert_eq!(p.vesting_legacy[0].floor, Some(2));
        assert_eq!(p.vesting_floor, Some(5));

        // No vesting_legacy: none.
        let plain = r#"{"name":"x","lez_version":"0.4.1","rpc":"https://x"}"#;
        assert!(parse_profile(plain, "p").unwrap().vesting_legacy.is_empty());

        let not_list = r#"{"lez_version":"0.4.1","programs":{"vesting_legacy":{"id":"x"}}}"#;
        assert!(parse_profile(not_list, "n")
            .unwrap_err()
            .contains("must be a list"));
        let no_id = r#"{"lez_version":"0.4.1","programs":{"vesting_legacy":[{"floor_block":1}]}}"#;
        assert!(parse_profile(no_id, "n")
            .unwrap_err()
            .contains("needs an id"));
        let bad_token = format!(
            r#"{{"lez_version":"0.4.1","programs":{{"vesting_legacy":[{{"id":"{OLD_VEST}","token":"nope"}}]}}}}"#
        );
        assert!(parse_profile(&bad_token, "n")
            .unwrap_err()
            .contains("not a 32-byte account"));
    }

    #[test]
    fn token_program_is_resolved_per_vest_program() {
        let def = default_profile();
        let (old_vest, new_vest) = (id(OLD_VEST), id(NEW_VEST));
        let (old_token, official) = (id(OLD_TOKEN), id(OFFICIAL_TOKEN));

        // The pinned profile: the legacy program uses its own token program.
        assert_eq!(
            resolve_token_program_for(None, Some(&def), Some(&def.rpc), false, Some(&old_vest))
                .unwrap(),
            Some(old_token)
        );
        assert_eq!(
            resolve_token_program_for(None, Some(&def), Some(&def.rpc), false, Some(&new_vest))
                .unwrap(),
            Some(official)
        );
        assert_eq!(
            resolve_token_program_for(None, Some(&def), Some(&def.rpc), false, None).unwrap(),
            Some(official)
        );
        // The pinned check compares against the legacy program's own token program.
        assert_eq!(
            resolve_token_program_for(
                Some(old_token),
                Some(&def),
                Some(&def.rpc),
                false,
                Some(&old_vest)
            )
            .unwrap(),
            Some(old_token)
        );
        let err = resolve_token_program_for(
            Some(official),
            Some(&def),
            Some(&def.rpc),
            false,
            Some(&old_vest),
        )
        .unwrap_err();
        assert!(err.contains("cannot override --token-program"), "{err}");
        let err = resolve_token_program_for(
            Some(old_token),
            Some(&def),
            Some(&def.rpc),
            false,
            Some(&new_vest),
        )
        .unwrap_err();
        assert!(err.contains("cannot override --token-program"), "{err}");

        // The official RPC without a profile: the built-in profile's legacy list still applies.
        assert_eq!(
            resolve_token_program_for(
                None,
                None,
                Some("https://testnet.lez.logos.co/"),
                true,
                Some(&old_vest)
            )
            .unwrap(),
            Some(old_token)
        );
        assert_eq!(
            resolve_token_program(None, None, Some("https://testnet.lez.logos.co"), true).unwrap(),
            Some(official)
        );
    }

    #[test]
    fn refuses_rc3_wire_and_wrong_lez_version() {
        let rc3 = r#"{"format":"names-network/1","lez":"0.4","lez_release":{"wire":"rc3"}}"#;
        assert!(parse_profile(rc3, "rc3")
            .unwrap_err()
            .contains("wire 'rc3'"));
        let wrong_ver = r#"{"name":"x","lez_version":"0.4.0","rpc":"https://x"}"#;
        assert!(parse_profile(wrong_ver, "v")
            .unwrap_err()
            .contains("0.4.1 only"));
    }

    #[test]
    fn resolve_token_program_refuses_override_on_pinned_profile_and_official_testnet() {
        let def = default_profile();
        let canonical = def.token.unwrap();
        let rogue = [0x99u8; 32];

        // Built-in profile pins canonical token program: matching override or None is accepted.
        assert_eq!(
            resolve_token_program(None, Some(&def), Some(&def.rpc), false).unwrap(),
            Some(canonical)
        );
        assert_eq!(
            resolve_token_program(Some(canonical), Some(&def), Some(&def.rpc), false).unwrap(),
            Some(canonical)
        );

        // Overriding with another token program against the pinned profile is refused.
        let err =
            resolve_token_program(Some(rogue), Some(&def), Some(&def.rpc), false).unwrap_err();
        assert!(err.contains("cannot override --token-program"), "{err}");

        // Targeting the official testnet RPC without a profile still refuses overrides.
        let err = resolve_token_program(
            Some(rogue),
            None,
            Some("https://testnet.lez.logos.co/"),
            true,
        )
        .unwrap_err();
        assert!(err.contains("cannot override --token-program"), "{err}");

        // Loopback devnet RPC allows an explicit --token-program.
        assert!(is_loopback_rpc("http://127.0.0.1:18080"));
        assert!(is_loopback_rpc("http://localhost:8080/"));
        assert!(is_loopback_rpc("http://[::1]:8080"));
        assert!(!is_loopback_rpc("https://testnet.lez.logos.co"));
        assert_eq!(
            resolve_token_program(Some(rogue), None, Some("http://127.0.0.1:18080"), true).unwrap(),
            Some(rogue)
        );
        // Overriding RPC away from a pinned profile to a local node allows explicit --token-program.
        assert_eq!(
            resolve_token_program(
                Some(rogue),
                Some(&def),
                Some("http://127.0.0.1:18080"),
                true
            )
            .unwrap(),
            Some(rogue)
        );
    }

    #[test]
    fn default_profile_pins_ata_program() {
        let def = default_profile();
        let ata = def.ata.expect("built-in testnet profile sets programs.ata");
        assert_eq!(
            crate::names::base58(&ata),
            "CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ"
        );
    }
}
