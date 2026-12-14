//! The chain the module talks to: a network profile JSON (`lez-testnet.json` / `lez_version`
//! format, or `names-network/1` or `/2`), or the built-in profile of the official LEZ v0.4.1
//! testnet (`https://testnet.lez.logos.co`).
//!
//! The file names the channel id, the zone id, the RPC and the program ids (`programs.vesting`,
//! `programs.token`, `programs.registry` / `programs.lns_registry`; base58 or hex), and earlier
//! Vest deployments (`programs.vesting_legacy`: `[{id, floor_block, token}]`) whose schedules are
//! still read, claimed and cancelled with their own token program, and the tokens it knows
//! (`tokens: [{symbol, name, definitionId, decimals}]`, shown in whole tokens). Settings may
//! override single fields; a non-loopback RPC is always checked against the pinned channel id
//! (`getChannelId`) and zone id (`getZoneId`) before anything is read or sent.

use crate::display::Listed;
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
    /// Logos Associated Token Account (ATA) program (`programs.ata`): gives every (owner, token)
    /// pair one fixed receive account under the token program.
    pub ata_program: Option<AccountId>,
    /// True when the network profile (or official testnet RPC) pins `token_program` and refuses
    /// client-side overrides (`docs/CANONICAL-TOKEN-DESIGN.md` §2).
    pub token_program_pinned: bool,
    pub lns_registry: Option<AccountId>,
    /// No Vest transaction before this block (`programs.vesting.floor_block`): where `discover`
    /// starts reading. Only for the file's own chain and program; `None` reads from block 0.
    pub vesting_floor: Option<u64>,
    /// Earlier Vest deployments (`programs.vesting_legacy`), in the file's order. Their
    /// schedules are listed, claimed and cancelled; no new schedule is made there.
    pub legacy: Vec<Legacy>,
    /// Set when `program` is an earlier deployment: the program new schedules go to instead
    /// (create is refused here).
    pub earlier_than: Option<AccountId>,
    /// The tokens the profile lists (`tokens`): amounts of these show in whole tokens with the
    /// symbol; any other token's in base units.
    pub tokens: Vec<Listed>,
    /// "built-in" or the file it came from.
    pub source: String,
}

/// One earlier Vest deployment (`programs.vesting_legacy[]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Legacy {
    /// Its Vest program (`id`).
    pub program: AccountId,
    /// No transaction of it before this block (`floor_block`).
    pub floor: Option<u64>,
    /// The token program its write-once config pins (`token`).
    pub token_program: Option<AccountId>,
}

impl Network {
    /// This network as its earlier deployment `program` sees it: that program, its own token
    /// program (pinned), its own first block, no earlier deployments of its own, and
    /// `earlier_than` naming the program new schedules go to. `None` when `program` is not one
    /// of `legacy` (the network's own program never is).
    pub fn earlier(&self, program: &AccountId) -> Option<Network> {
        if self.program.as_ref() == Some(program) {
            return None;
        }
        let entry = self.legacy.iter().find(|l| &l.program == program)?;
        let mut net = self.clone();
        net.program = Some(entry.program);
        net.token_program = entry.token_program;
        net.token_program_pinned = entry.token_program.is_some();
        net.vesting_floor = entry.floor;
        net.legacy = Vec::new();
        net.earlier_than = self.earlier_than.or(self.program);
        Some(net)
    }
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

/// `programs.vesting_legacy`: `[{id, floor_block?, token?}]`, ids base58 or hex.
fn legacy(file: &Value) -> Result<Vec<Legacy>, String> {
    let list = match file.pointer("/programs/vesting_legacy") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(list)) => list,
        Some(_) => return Err("programs.vesting_legacy must be a list".into()),
    };
    let mut out = Vec::with_capacity(list.len());
    for (index, entry) in list.iter().enumerate() {
        if !entry.is_object() {
            return Err(format!(
                "programs.vesting_legacy[{index}] must be an object"
            ));
        }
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
        out.push(Legacy {
            program: field("id")?
                .ok_or_else(|| format!("programs.vesting_legacy[{index}] needs an id"))?,
            floor: entry.get("floor_block").and_then(Value::as_u64),
            token_program: field("token")?,
        });
    }
    Ok(out)
}

/// `tokens`: `[{symbol, name?, definitionId, decimals, token_program?}]` (Logos's AMM registry
/// shape, as Names Wallet 0.22 reads it). `definitionId` base58 or hex, `symbol` a plain word
/// that isn't "LEZ", `decimals` 0..=38 (a u128 has 39 digits). A repeated definition keeps its
/// first entry.
fn tokens(file: &Value) -> Result<Vec<Listed>, String> {
    let list = match file.get("tokens") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(list)) => list,
        Some(_) => return Err("tokens must be a list".into()),
    };
    let mut out: Vec<Listed> = Vec::with_capacity(list.len());
    for (index, entry) in list.iter().enumerate() {
        let id = entry
            .get("definitionId")
            .and_then(Value::as_str)
            .map(str::trim)
            .ok_or_else(|| format!("tokens[{index}] needs a definitionId"))?;
        let definition = parse_address(id).ok_or_else(|| {
            format!("tokens[{index}].definitionId '{id}' is not a 32-byte account")
        })?;
        let symbol = entry
            .get("symbol")
            .and_then(Value::as_str)
            .and_then(crate::display::clean_token_name)
            .filter(|s| !s.eq_ignore_ascii_case("LEZ"))
            .ok_or_else(|| format!("tokens[{index}] needs a symbol (not LEZ)"))?;
        let decimals = entry
            .get("decimals")
            .and_then(Value::as_u64)
            .filter(|&d| d <= 38)
            .ok_or_else(|| format!("tokens[{index}].decimals must be an integer 0..=38"))?
            as u8;
        if !out.iter().any(|t| t.definition == definition) {
            out.push(Listed {
                definition,
                symbol,
                decimals,
            });
        }
    }
    Ok(out)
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
    let ata_program = program(&file, "ata")?;
    let vesting = program(&file, "vesting")?;
    // The network's own program is never also an earlier one; each earlier one once.
    let mut earlier: Vec<Legacy> = Vec::new();
    for entry in legacy(&file)? {
        if Some(entry.program) != vesting && !earlier.iter().any(|e| e.program == entry.program) {
            earlier.push(entry);
        }
    }
    Ok(Network {
        name: text_field("name"),
        lez_version: resolved_version,
        native_decimals,
        chain_id,
        zone_id,
        rpc: text_field("rpc"),
        program: vesting,
        token_program,
        ata_program,
        token_program_pinned: token_program.is_some(),
        lns_registry,
        vesting_floor: file
            .pointer("/programs/vesting/floor_block")
            .and_then(Value::as_u64),
        legacy: earlier,
        earlier_than: None,
        tokens: tokens(&file)?,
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
    fn the_built_in_profile_keeps_the_first_deployment_as_an_earlier_one() {
        let net = built_in();
        let old = parse_address("H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN").unwrap();
        let old_token = parse_address("DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD");
        assert_eq!(
            net.legacy,
            vec![Legacy {
                program: old,
                floor: Some(2690),
                token_program: old_token,
            }]
        );
        assert_eq!(net.earlier_than, None);
        // As the earlier deployment sees it: its program, DtFUN7 pinned, block 2690 first, and
        // new schedules go to Ag79c.
        let earlier = net.earlier(&old).unwrap();
        assert_eq!(earlier.program, Some(old));
        assert_eq!(earlier.token_program, old_token);
        assert!(earlier.token_program_pinned);
        assert_eq!(earlier.vesting_floor, Some(2690));
        assert!(earlier.legacy.is_empty());
        assert_eq!(earlier.earlier_than, net.program);
        assert_eq!(earlier.rpc, net.rpc);
        assert_eq!(earlier.zone_id, net.zone_id);
        // The network's own program, or one it doesn't list, is not an earlier deployment.
        assert_eq!(net.earlier(&net.program.unwrap()), None);
        assert_eq!(net.earlier(&[9u8; 32]), None);
    }

    /// Vest 0.10.3: the testnet's tokens with their decimals, as Names Wallet 0.22 lists them.
    #[test]
    fn the_built_in_profile_lists_the_testnet_tokens_with_their_decimals() {
        let net = built_in();
        let shown: Vec<(String, u8)> = net
            .tokens
            .iter()
            .map(|t| (t.symbol.clone(), t.decimals))
            .collect();
        assert_eq!(
            shown,
            vec![
                ("TKNA".to_string(), 18),
                ("TKNB".to_string(), 18),
                ("COLLATERAL".to_string(), 18),
                ("VESTTEST".to_string(), 0),
                ("Names".to_string(), 0),
            ]
        );
        assert_eq!(
            Some(net.tokens[0].definition),
            parse_address("HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb")
        );
        assert_eq!(
            Some(net.tokens[3].definition),
            parse_address("A8gixPChaXwPbMSoC1Pt54pP53Kk3KiXcJacfELubVzm")
        );
        // An earlier deployment's view keeps the list (tokens are by definition).
        let old = parse_address("H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN").unwrap();
        assert_eq!(net.earlier(&old).unwrap().tokens, net.tokens);
        // The built-in testnet profile pins the ATA program next to the token program and
        // preserves it across earlier deployments.
        assert_eq!(
            net.ata_program,
            parse_address("CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ")
        );
        assert_eq!(net.earlier(&old).unwrap().ata_program, net.ata_program);
    }

    #[test]
    fn token_entries_and_refusals() {
        let def = "HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb";
        let with = |tokens: serde_json::Value| {
            let file = serde_json::json!({
                "name": "x", "lez_version": "0.4.1", "rpc": "https://x/", "tokens": tokens,
            });
            parse(&file.to_string(), "x.json")
        };
        let net = with(serde_json::json!([
            { "symbol": "TKNA", "name": "Token A", "definitionId": def, "decimals": 18 },
            { "symbol": "AGAIN", "definitionId": def, "decimals": 2 },
        ]))
        .unwrap();
        assert_eq!(net.tokens.len(), 1);
        assert_eq!(net.tokens[0].symbol, "TKNA");
        assert!(with(serde_json::json!({}))
            .unwrap_err()
            .contains("must be a list"));
        assert!(with(serde_json::json!([{ "symbol": "T", "decimals": 1 }]))
            .unwrap_err()
            .contains("needs a definitionId"));
        assert!(with(
            serde_json::json!([{ "symbol": "T", "definitionId": "nope", "decimals": 1 }])
        )
        .unwrap_err()
        .contains("not a 32-byte account"));
        assert!(
            with(serde_json::json!([{ "symbol": "LEZ", "definitionId": def, "decimals": 1 }]))
                .unwrap_err()
                .contains("needs a symbol")
        );
        assert!(
            with(serde_json::json!([{ "symbol": "T", "definitionId": def }]))
                .unwrap_err()
                .contains("0..=38")
        );
        assert!(
            with(serde_json::json!([{ "symbol": "T", "definitionId": def, "decimals": 39 }]))
                .unwrap_err()
                .contains("0..=38")
        );
        // No list: no tokens.
        assert!(with(serde_json::Value::Null).unwrap().tokens.is_empty());
    }

    #[test]
    fn vesting_legacy_entries_and_refusals() {
        let own = "Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE";
        let old = "H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN";
        let file = serde_json::json!({
            "name": "x", "lez_version": "0.4.1", "rpc": "https://x/",
            "programs": {
                "vesting": { "id": own, "floor_block": 5 },
                "vesting_legacy": [
                    { "id": old, "floor_block": 2 },
                    { "id": own },
                    { "id": old, "floor_block": 3 },
                ],
            },
        });
        let net = parse(&file.to_string(), "x.json").unwrap();
        // The network's own program and a repeat are dropped; a missing token is None.
        assert_eq!(net.legacy.len(), 1);
        assert_eq!(net.legacy[0].floor, Some(2));
        assert_eq!(net.legacy[0].token_program, None);
        assert!(
            !net.earlier(&parse_address(old).unwrap())
                .unwrap()
                .token_program_pinned
        );

        let refuse = |legacy: serde_json::Value| {
            let file = serde_json::json!({
                "name": "x", "lez_version": "0.4.1", "rpc": "https://x/",
                "programs": { "vesting_legacy": legacy },
            });
            parse(&file.to_string(), "x.json").unwrap_err()
        };
        assert!(refuse(serde_json::json!({ "id": old })).contains("must be a list"));
        assert!(refuse(serde_json::json!(["x"])).contains("must be an object"));
        assert!(refuse(serde_json::json!([{ "floor_block": 1 }])).contains("needs an id"));
        assert!(refuse(serde_json::json!([{ "id": old, "token": "nope" }]))
            .contains("not a 32-byte account"));
        assert!(refuse(serde_json::json!([{ "id": 7 }])).contains("must be a string"));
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
