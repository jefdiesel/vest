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
    pub lns_registry: Option<AccountId>,
    pub nft: Option<AccountId>,
    pub vesting_floor: Option<u64>,
    pub source: String,
}

impl NetworkProfile {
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
        vesting: parse_program_entry(&file, "vesting")?,
        token: parse_program_entry(&file, "token")?,
        lns_registry,
        nft: parse_program_entry(&file, "nft")?,
        vesting_floor: file
            .pointer("/programs/vesting/floor_block")
            .and_then(Value::as_u64),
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
        assert_eq!(
            p.vesting.map(|id| crate::names::base58(&id)),
            Some("H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN".to_string())
        );
        assert_eq!(
            p.token.map(|id| crate::names::base58(&id)),
            Some("DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD".to_string())
        );
        assert_eq!(
            p.lns_registry.map(|id| crate::names::base58(&id)),
            Some("7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U".to_string())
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
}
