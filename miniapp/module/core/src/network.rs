//! The chain the module talks to: a network profile JSON (`lez-testnet.json` / `lez_version`
//! format, or `names-network/1` or `/2`), or the built-in profile of the official LEZ v0.4.1
//! testnet (`https://testnet.lez.logos.co`).
//!
//! The file names the channel id, the zone id, the RPC and the program ids (`programs.vesting`,
//! `programs.token`, `programs.registry` / `programs.lns_registry`; base58 or hex). Settings may
//! override single fields; a non-loopback RPC is always checked against the pinned channel id
//! (`getChannelId`) and zone id (`getZoneId`) before anything is read or sent.

use serde_json::Value;
use vesting_core::AccountId;
use vesting_sdk::names::parse_address;

/// The built-in profile: the official LEZ v0.4.1 testnet (`https://testnet.lez.logos.co`).
pub const BUILT_IN: &str = include_str!("../network/lez-testnet.json");

/// The LEZ versions / wire families this build speaks.
const WIRES: &[&str] = &["0.4.1"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub name: String,
    pub lez_version: String,
    /// Decimal places for native LEZ (`native_decimals` in the network profile; default 0 = whole units).
    pub native_decimals: u8,
    pub chain_id: String,
    pub zone_id: String,
    pub rpc: String,
    pub program: Option<AccountId>,
    pub token_program: Option<AccountId>,
    /// True when the network profile (or official testnet RPC) pins `token_program` and refuses
    /// client-side overrides (`docs/CANONICAL-TOKEN-DESIGN.md` §2).
    pub token_program_pinned: bool,
    pub lns_registry: Option<AccountId>,
    /// No Vest transaction before this block (`programs.vesting.floor_block`): where `discover`
    /// starts reading. Only for the file's own chain and program; `None` reads from block 0.
    pub vesting_floor: Option<u64>,
    /// "built-in" or the file it came from.
    pub source: String,
}

fn program(file: &Value, role: &str) -> Result<Option<AccountId>, String> {
    let Some(entry) = file.pointer(&format!("/programs/{role}")) else {
        return Ok(None);
    };
    let raw = match entry {
        Value::Null => return Ok(None),
        Value::String(id) => Some(id.as_str()),
        Value::Object(map) => match map.get("id") {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::String(id)) => Some(id.as_str()),
            Some(_) => return Err(format!("programs.{role}.id must be a string")),
        },
        _ => return Err(format!("programs.{role} must be a string or object")),
    };
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(id) => parse_address(id)
            .map(Some)
            .ok_or_else(|| format!("programs.{role} '{id}' is not a 32-byte account")),
    }
}

fn hex_field(file: &Value, key: &str) -> String {
    file.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X")
        .to_lowercase()
}

/// Read a network profile. Refuses a file for another LEZ line or a wire this build can't speak.
pub fn parse(text: &str, source: &str) -> Result<Network, String> {
    let file: Value =
        serde_json::from_str(text).map_err(|e| format!("network file {source}: {e}"))?;
    let format = file.get("format").and_then(Value::as_str).unwrap_or("");
    let lez_version = file
        .get("lez_version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(version) = lez_version {
        if !WIRES.contains(&version) {
            return Err(format!(
                "this build can't use this network (LEZ '{version}', need 0.4.1); update the Vesting module"
            ));
        }
    } else if matches!(format, "names-network/1" | "names-network/2") {
        let lez = file.get("lez").and_then(Value::as_str).unwrap_or("");
        if lez != "0.4" {
            return Err(format!(
                "network file {source}: LEZ {lez} (this build speaks LEZ 0.4 only)"
            ));
        }
    } else {
        return Err(format!(
            "network file {source}: format '{format}' is not a network profile (lez_version) or names-network/1 or /2"
        ));
    }

    if let Some(wire) = file.pointer("/lez_release/wire").and_then(Value::as_str) {
        if !WIRES.contains(&wire) {
            return Err(format!(
                "this build can't use this network (wire '{wire}'); update the Vesting module"
            ));
        }
    }
    let text_field = |key: &str| {
        file.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let chain_id = {
        let ch = hex_field(&file, "channel_id");
        if ch.is_empty() {
            hex_field(&file, "chain_id")
        } else {
            ch
        }
    };
    let zone_id = hex_field(&file, "zone_id");
    // Support `programs.lns_registry`, `programs.registry`, and v1 top-level `registry`.
    let lns_registry = match program(&file, "lns_registry")? {
        Some(id) => Some(id),
        None => match program(&file, "registry")? {
            Some(id) => Some(id),
            None => file
                .get("registry")
                .and_then(Value::as_str)
                .and_then(parse_address),
        },
    };
    let resolved_version = lez_version
        .or_else(|| file.pointer("/lez_release/wire").and_then(Value::as_str))
        .unwrap_or("0.4.1")
        .to_string();
    let native_decimals = match file.get("native_decimals") {
        None | Some(Value::Null) => 0,
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|v| u8::try_from(v).ok())
            .filter(|&v| v <= 18)
            .ok_or_else(|| format!("network file {source}: native_decimals must be 0..=18"))?,
        Some(_) => {
            return Err(format!(
                "network file {source}: native_decimals must be an integer"
            ))
        }
    };
    let token_program = program(&file, "token")?;
    Ok(Network {
        name: text_field("name"),
        lez_version: resolved_version,
        native_decimals,
        chain_id,
        zone_id,
        rpc: text_field("rpc"),
        program: program(&file, "vesting")?,
        token_program,
        token_program_pinned: token_program.is_some(),
        lns_registry,
        vesting_floor: file
            .pointer("/programs/vesting/floor_block")
            .and_then(Value::as_u64),
        source: source.to_string(),
    })
}

pub fn built_in() -> Network {
    parse(BUILT_IN, "built-in").expect("the built-in network profile parses")
}

/// True when `rpc` points to the official Logos LEZ v0.4.1 testnet RPC from the built-in profile.
pub fn is_official_testnet(rpc: &str) -> bool {
    let trimmed = rpc.trim().trim_end_matches('/');
    let official = built_in().rpc;
    !trimmed.is_empty() && trimmed.eq_ignore_ascii_case(official.trim_end_matches('/'))
}

/// `http://127.0.0.1…` / `http://localhost…`: a local test chain, allowed without a chain id.
/// The host itself must be loopback: `http://localhost.example.com` or `http://localhost@host`
/// is not.
pub fn is_loopback(rpc: &str) -> bool {
    let rest = rpc
        .strip_prefix("http://")
        .or_else(|| rpc.strip_prefix("https://"))
        .unwrap_or(rpc);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let host = if authority.starts_with('[') {
        authority.split_inclusive(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let port = &authority[host.len()..];
    (port.is_empty() || port.starts_with(':'))
        && matches!(
            host.to_ascii_lowercase().as_str(),
            "127.0.0.1" | "localhost" | "[::1]"
        )
}

fn decode_hex_id(method: &str, answer: Value) -> Result<String, String> {
    match answer {
        Value::String(id) => Ok(id
            .trim()
            .trim_start_matches("0x")
            .trim_start_matches("0X")
            .to_lowercase()),
        Value::Array(bytes) => Ok(bytes
            .iter()
            .filter_map(Value::as_u64)
            .map(|b| format!("{:02x}", b as u8))
            .collect()),
        other => Err(format!("{method}: unexpected answer {other}")),
    }
}

/// The chain id an RPC serves (`getChannelId`), lower-case hex.
pub fn channel_id(client: &vesting_sdk::names::RpcClient) -> Result<String, String> {
    let answer = client
        .call("getChannelId", serde_json::json!([]))
        .map_err(|e| format!("getChannelId: {e}"))?;
    decode_hex_id("getChannelId", answer)
}

/// The zone id an RPC serves (`getZoneId`), lower-case hex.
pub fn zone_id(client: &vesting_sdk::names::RpcClient) -> Result<String, String> {
    let answer = client
        .call("getZoneId", serde_json::json!([]))
        .map_err(|e| format!("getZoneId: {e}"))?;
    decode_hex_id("getZoneId", answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_is_the_host_itself() {
        for local in [
            "http://127.0.0.1:3040",
            "http://localhost:3040/",
            "localhost",
            "https://[::1]:3040/rpc",
            "http://LOCALHOST:1",
        ] {
            assert!(is_loopback(local), "{local}");
        }
        for remote in [
            "https://localhost.evil.com/",
            "https://127.0.0.1.evil.com/",
            "http://localhost@evil.com/",
            "http://evil.com/?localhost",
            "http://[::1].evil.com/",
            "https://rpc.example.org",
        ] {
            assert!(!is_loopback(remote), "{remote}");
        }
    }

    #[test]
    fn the_built_in_profile_names_this_deployment() {
        let net = built_in();
        assert_eq!(net.name, "lez-testnet");
        assert_eq!(net.lez_version, "0.4.1");
        assert_eq!(net.native_decimals, 0);
        assert_eq!(net.rpc, "https://testnet.lez.logos.co");
        assert_eq!(
            net.chain_id,
            "0404040404040404040404040404040404040404040404040404040404040404"
        );
        assert_eq!(
            net.zone_id,
            "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb"
        );
        // New schedules: Vest Ag79c on Logos's official token program FWX7CE (2026-12-10).
        assert_eq!(
            net.program,
            parse_address("Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE")
        );
        assert_eq!(
            net.token_program,
            parse_address("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y")
        );
        assert_eq!(
            net.lns_registry,
            parse_address("7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U")
        );
        assert_eq!(net.vesting_floor, Some(12604));
    }

    #[test]
    fn a_v1_file_and_refusals() {
        let v1 = r#"{"format":"names-network/1","lez":"0.4","chain_id":"AB","rpc":"https://x/",
                     "registry":"7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U"}"#;
        let net = parse(v1, "v1.json").unwrap();
        assert_eq!(net.chain_id, "ab");
        assert!(net.lns_registry.is_some());
        assert_eq!(net.program, None);
        assert_eq!(net.vesting_floor, None);
        assert_eq!(net.native_decimals, 0);
        let with_dec =
            r#"{"name":"custom","lez_version":"0.4.1","native_decimals":6,"rpc":"https://x/"}"#;
        assert_eq!(parse(with_dec, "dec.json").unwrap().native_decimals, 6);
        let bad_dec =
            r#"{"name":"custom","lez_version":"0.4.1","native_decimals":19,"rpc":"https://x/"}"#;
        assert!(parse(bad_dec, "bad.json")
            .unwrap_err()
            .contains("native_decimals"));
        let other_line = r#"{"format":"names-network/2","lez":"0.5"}"#;
        assert!(parse(other_line, "x").unwrap_err().contains("0.4 only"));
        let other_wire = r#"{"format":"names-network/1","lez":"0.4","lez_release":{"wire":"rc3"}}"#;
        assert!(parse(other_wire, "x").unwrap_err().contains("can't use"));
        let old_profile = r#"{"name":"rc3","lez_version":"0.4.0-rc3","rpc":"https://x/"}"#;
        assert!(parse(old_profile, "x").unwrap_err().contains("can't use"));
        assert!(is_loopback("http://127.0.0.1:3071"));
        assert!(!is_loopback("https://testnet.lez.logos.co"));
    }
}
