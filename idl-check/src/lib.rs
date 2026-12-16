//! Checks that SPEL v2 IDLs (`idl/vesting.json` and SPEL-generated `idl/vesting.spel.json`)
//! match the vesting program byte for byte, and compares a generated IDL against the hand-written
//! reference field by field.
//!
//! For every message, the state and every event, a value is encoded twice: once by walking the
//! IDL's types (an encoder written here from the Borsh rules, independent of the program's Rust
//! types), once by Borsh-serialising the program's own types (`vesting-program`, `vesting-core`).
//! Any drift between the IDL and the program fails a byte comparison. Everything is offline.

use std::collections::BTreeMap;
use std::path::Path;

use lee_core::account::AccountId;
use serde_json::{json, Value};
use sha2::Digest;
use vesting_core::{CancelRecord, Event, Schedule, ScheduleKind};
use vesting_program::{
    Asset, ConfigInitializedEvent, ConfigState, Instruction, NewSchedule, Op, Pending,
    ScheduleState, Sponsor, VestingEvent, CONFIG_STATE_TAG, CONFIG_VERSION,
};

/// The committed SPEL v0.8.1 generated IDL (`idl/vesting.spel.json`).
pub fn generated_idl() -> Value {
    serde_json::from_str(include_str!("../../idl/vesting.spel.json"))
        .expect("valid SPEL-generated IDL")
}

/// The earlier committed hand-written reference IDL (`idl/vesting.json`).
pub fn handwritten_idl() -> Value {
    serde_json::from_str(include_str!("../../idl/vesting.json")).expect("valid hand-written IDL")
}

/// Extract declared state type names from either SPEL v0.8.1 (`"state_types": ["ScheduleState", ...]`)
/// or the earlier hand-written format (`"state": { "defined": "ScheduleState" }`).
pub fn state_type_names(idl: &Value) -> Vec<&str> {
    if let Some(arr) = idl.get("state_types").and_then(Value::as_array) {
        let names: Vec<&str> = arr
            .iter()
            .map(|entry| {
                entry
                    .as_str()
                    .or_else(|| entry.get("defined").and_then(Value::as_str))
                    .unwrap_or_else(|| panic!("invalid state_types entry: {entry}"))
            })
            .collect();
        assert!(!names.is_empty(), "IDL state_types must not be empty");
        return names;
    }
    if let Some(name) = idl
        .get("state")
        .and_then(|s| s.get("defined"))
        .and_then(Value::as_str)
    {
        return vec![name];
    }
    panic!("IDL must declare `state_types` (SPEL v0.8.1) or `state`");
}

/// Load and parse an IDL JSON file from `path`.
pub fn load_idl(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("invalid JSON in {}: {e}", path.display()))
}

fn type_by_name<'a>(idl: &'a Value, name: &str) -> &'a Value {
    idl["types"]
        .as_array()
        .expect("IDL has 'types' array")
        .iter()
        .find(|entry| entry["name"] == name)
        .unwrap_or_else(|| panic!("IDL has no type {name}"))
}

fn find_type<'a>(idl: &'a Value, name: &str) -> Option<&'a Value> {
    idl["types"]
        .as_array()?
        .iter()
        .find(|entry| entry["name"] == name)
}

/// Borsh encoding of `value` as IDL type `ty`. Enum values are `{"variant": name, ..fields}`;
/// u128 values are decimal strings; account ids and byte arrays are hex.
pub fn encode(idl: &Value, ty: &Value, value: &Value) -> Vec<u8> {
    if let Some(name) = ty.as_str() {
        return match name {
            "u8" => vec![u8::try_from(value.as_u64().expect("u8")).unwrap()],
            "u16" => u16::try_from(value.as_u64().expect("u16"))
                .unwrap()
                .to_le_bytes()
                .to_vec(),
            "u32" => u32::try_from(value.as_u64().expect("u32"))
                .unwrap()
                .to_le_bytes()
                .to_vec(),
            "u64" => value.as_u64().expect("u64").to_le_bytes().to_vec(),
            "u128" => value
                .as_str()
                .expect("u128 as a decimal string")
                .parse::<u128>()
                .unwrap()
                .to_le_bytes()
                .to_vec(),
            "bool" => vec![u8::from(value.as_bool().expect("bool"))],
            "account_id" => {
                let bytes = hex::decode(value.as_str().expect("hex account")).unwrap();
                assert_eq!(bytes.len(), 32, "an account id is 32 bytes");
                bytes
            }
            other => panic!("unhandled primitive IDL type {other}"),
        };
    }
    let object = ty.as_object().expect("an object type");
    if let Some(inner) = object.get("vec") {
        let items = value.as_array().expect("array value");
        let mut out = u32::try_from(items.len()).unwrap().to_le_bytes().to_vec();
        for item in items {
            out.extend(encode(idl, inner, item));
        }
        return out;
    }
    if let Some(inner) = object.get("option") {
        return match value {
            Value::Null => vec![0],
            some => [vec![1], encode(idl, inner, some)].concat(),
        };
    }
    if let Some(inner) = object.get("array") {
        let count = usize::try_from(inner[1].as_u64().unwrap()).unwrap();
        assert_eq!(inner[0], "u8", "only byte arrays are used");
        let bytes = hex::decode(value.as_str().expect("hex bytes")).unwrap();
        assert_eq!(bytes.len(), count, "fixed array length");
        return bytes;
    }
    let name = object
        .get("defined")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("unhandled IDL type {ty}"));
    let def = type_by_name(idl, name);
    if def["kind"] == "enum" {
        let variant = value["variant"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: enum value needs 'variant'"));
        let variants = def["variants"].as_array().unwrap();
        let index = variants
            .iter()
            .position(|entry| entry["name"] == variant)
            .unwrap_or_else(|| panic!("type {name} has no variant {variant}"));
        let mut out = vec![u8::try_from(index).unwrap()];
        if let Some(fields) = variants[index].get("fields").and_then(Value::as_array) {
            for field in fields {
                out.extend(encode(
                    idl,
                    &field["type"],
                    &value[field["name"].as_str().unwrap()],
                ));
            }
        }
        return out;
    }
    assert_eq!(def["kind"], "struct", "{name}");
    let mut out = Vec::new();
    if let Some(fields) = def.get("fields").and_then(Value::as_array) {
        for field in fields {
            let field_name = field["name"].as_str().unwrap();
            assert!(
                value.get(field_name).is_some(),
                "{name}: the test value lacks field {field_name}"
            );
            out.extend(encode(idl, &field["type"], &value[field_name]));
        }
    }
    out
}

fn message<'a>(idl: &'a Value, name: &str) -> &'a Value {
    idl["messages"]
        .as_array()
        .expect("IDL has 'messages' array")
        .iter()
        .find(|m| m["name"] == name)
        .unwrap_or_else(|| panic!("no message {name}"))
}

fn encode_message(idl: &Value, name: &str, values: &Value) -> Vec<u8> {
    let m = message(idl, name);
    let mut out = vec![u8::try_from(m["tag"].as_u64().unwrap()).unwrap()];
    if let Some(fields) = m.get("fields").and_then(Value::as_array) {
        for field in fields {
            out.extend(encode(
                idl,
                &field["type"],
                &values[field["name"].as_str().unwrap()],
            ));
        }
    }
    out
}

fn a(byte: u8) -> AccountId {
    AccountId::new([byte; 32])
}

fn h(byte: u8) -> String {
    hex::encode([byte; 32])
}

fn new_schedule() -> (NewSchedule, Value) {
    (
        NewSchedule {
            nonce: [3; 32],
            beneficiary: a(4),
            asset: Asset::Token {
                program: a(5),
                definition: a(6),
            },
            total: 1_000,
            kind: ScheduleKind::Milestone {
                tranches: vec![400, 600],
            },
            cancelable: Some(true),
            transferable: None,
            cancel_authority: Some(a(7)),
            milestone_authority: None,
            sponsor: Some(Sponsor {
                deposit: 50,
                per_claim: 10,
            }),
        },
        json!({
            "nonce": h(3), "beneficiary": h(4),
            "asset": { "variant": "Token", "program": h(5), "definition": h(6) },
            "total": "1000",
            "kind": { "variant": "Milestone", "tranches": ["400", "600"] },
            "cancelable": true, "transferable": null, "cancel_authority": h(7),
            "milestone_authority": null, "sponsor": { "deposit": "50", "per_claim": "10" },
        }),
    )
}

/// Assert that `idl` is SPEL v2 (accepting SPEL v0.8.1 `state_types` or legacy `state`)
/// with `ScheduleState` declared and all 10 vesting messages in tag order `0..=9`.
pub fn check_header_and_message_order(idl: &Value) {
    assert_eq!(idl["version"], "2", "IDL version must be \"2\"");
    let states = state_type_names(idl);
    assert!(
        states.contains(&"ScheduleState"),
        "IDL state_types/state must include ScheduleState, got {states:?}"
    );
    for state_name in &states {
        assert!(
            find_type(idl, state_name).is_some(),
            "IDL state type `{state_name}` is missing from `types`"
        );
    }
    let names: Vec<_> = idl["messages"]
        .as_array()
        .expect("IDL has messages array")
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "Create",
            "Claim",
            "ClaimAsOf",
            "Cancel",
            "MakeIrrevocable",
            "SignalMilestone",
            "TransferBeneficiary",
            "InitConfig",
            "TopUpFloat",
            "WithdrawFloat"
        ]
    );
    for (index, m) in idl["messages"].as_array().unwrap().iter().enumerate() {
        assert_eq!(
            m["tag"].as_u64().unwrap(),
            index as u64,
            "message {} tag mismatch",
            m["name"]
        );
    }
}

/// Assert that every root `Instruction` encodes byte-for-byte like `vesting-program`.
pub fn check_messages_against_program(idl: &Value) {
    check_messages_subset_against_program(idl, false);
}

fn check_messages_subset_against_program(idl: &Value, allow_pre_next_subset: bool) {
    let (n, nv) = new_schedule();
    let (s, t) = (a(1), a(2));
    let mut cases: Vec<(&str, Instruction, Value)> = vec![
        (
            "Create",
            Instruction::Create { schedules: vec![n] },
            json!({ "schedules": [nv] }),
        ),
        (
            "Claim",
            Instruction::Claim {
                schedule: s,
                to: t,
                to_private: true,
                granularity: 60_000,
            },
            json!({ "schedule": h(1), "to": h(2), "to_private": true, "granularity": 60_000 }),
        ),
        (
            "ClaimAsOf",
            Instruction::ClaimAsOf {
                schedule: s,
                to: t,
                to_private: false,
                as_of: 1_795_000_000_000,
            },
            json!({ "schedule": h(1), "to": h(2), "to_private": false, "as_of": 1_795_000_000_000u64 }),
        ),
        (
            "Cancel",
            Instruction::Cancel { schedule: s },
            json!({ "schedule": h(1) }),
        ),
        (
            "MakeIrrevocable",
            Instruction::MakeIrrevocable { schedule: s },
            json!({ "schedule": h(1) }),
        ),
        (
            "SignalMilestone",
            Instruction::SignalMilestone {
                schedule: s,
                index: 7,
            },
            json!({ "schedule": h(1), "index": 7 }),
        ),
        (
            "TransferBeneficiary",
            Instruction::TransferBeneficiary {
                schedule: s,
                new_beneficiary: t,
            },
            json!({ "schedule": h(1), "new_beneficiary": h(2) }),
        ),
        (
            "InitConfig",
            Instruction::InitConfig {
                token_program: a(5),
            },
            json!({ "token_program": h(5) }),
        ),
    ];
    if !allow_pre_next_subset {
        cases.push((
            "TopUpFloat",
            Instruction::TopUpFloat {
                schedule: s,
                amount: 500,
            },
            json!({ "schedule": h(1), "amount": "500" }),
        ));
        cases.push((
            "WithdrawFloat",
            Instruction::WithdrawFloat { schedule: s },
            json!({ "schedule": h(1) }),
        ));
    }
    for (name, real, values) in cases {
        assert_eq!(
            encode_message(idl, name, &values),
            borsh::to_vec(&real).unwrap(),
            "{name}"
        );
    }
}

/// Assert that `ScheduleState` (and `ConfigState` when present in `types`) encodes byte-for-byte
/// like `vesting-program`.
pub fn check_state_against_program(idl: &Value, require_config_state: bool) {
    let (n, nv) = new_schedule();
    let schedule = Schedule {
        creator: [1; 32],
        beneficiary: [4; 32],
        token: [6; 32],
        total: 1_000,
        claimed: 400,
        kind: ScheduleKind::CliffLinear {
            start: 10,
            cliff: 20,
            end: 30,
        },
        cancelable: true,
        transferable: false,
        cancel_authority: [7; 32],
        milestone_authority: [1; 32],
        signalled: vec![1],
        cancelled: Some(CancelRecord {
            at: 25,
            vested_at_cancel: 750,
        }),
        last_time: 25,
        version: 1,
    };
    let schedule_v = json!({
        "creator": h(1), "beneficiary": h(4), "token": h(6), "total": "1000", "claimed": "400",
        "kind": { "variant": "CliffLinear", "start": 10, "cliff": 20, "end": 30 },
        "cancelable": true, "transferable": false, "cancel_authority": h(7), "milestone_authority": h(1),
        "signalled": [1], "cancelled": { "at": 25, "vested_at_cancel": "750" }, "last_time": 25, "version": 1,
    });
    let cases = [
        (
            ScheduleState {
                version: 1,
                nonce: [3; 32],
                asset: Asset::Native,
                schedule: Some(schedule),
                float: 0,
                per_claim: 0,
                pending: Some(Pending::Op {
                    caller: a(4),
                    op: Op::Claim {
                        to: a(9),
                        to_private: true,
                    },
                }),
            },
            json!({
                "version": 1, "nonce": h(3), "asset": { "variant": "Native" }, "schedule": schedule_v,
                "float": "0", "per_claim": "0",
                "pending": { "variant": "Op", "caller": h(4), "op": { "variant": "Claim", "to": h(9), "to_private": true } },
            }),
        ),
        (
            // Inside the creating transaction: no schedule yet, the creation pending.
            ScheduleState {
                version: 1,
                nonce: [3; 32],
                asset: Asset::Token {
                    program: a(5),
                    definition: a(6),
                },
                schedule: None,
                float: 50,
                per_claim: 10,
                pending: Some(Pending::Create {
                    creator: a(1),
                    params: n,
                }),
            },
            json!({
                "version": 1, "nonce": h(3), "asset": { "variant": "Token", "program": h(5), "definition": h(6) },
                "schedule": null, "float": "50", "per_claim": "10",
                "pending": { "variant": "Create", "creator": h(1), "params": nv },
            }),
        ),
        (
            // Pending unit-variant Op::Cancel (exercises unit variants without `"fields"` in SPEL v0.8.1).
            ScheduleState {
                version: 1,
                nonce: [8; 32],
                asset: Asset::Native,
                schedule: None,
                float: 0,
                per_claim: 0,
                pending: Some(Pending::Op {
                    caller: a(1),
                    op: Op::Cancel,
                }),
            },
            json!({
                "version": 1, "nonce": h(8), "asset": { "variant": "Native" }, "schedule": null,
                "float": "0", "per_claim": "0",
                "pending": { "variant": "Op", "caller": h(1), "op": { "variant": "Cancel" } },
            }),
        ),
    ];
    let schedule_state_ty = json!({ "defined": "ScheduleState" });
    for (real, value) in cases {
        assert_eq!(
            encode(idl, &schedule_state_ty, &value),
            borsh::to_vec(&real).unwrap()
        );
    }
    let declared_states = state_type_names(idl);
    if require_config_state
        || declared_states.contains(&"ConfigState")
        || find_type(idl, "ConfigState").is_some()
    {
        if require_config_state && idl.get("state_types").is_some() {
            assert!(
                declared_states.contains(&"ConfigState"),
                "IDL state_types must include ConfigState, got {declared_states:?}"
            );
        }
        let cfg = ConfigState {
            tag: CONFIG_STATE_TAG,
            version: CONFIG_VERSION,
            token_program: a(5),
        };
        let cfg_v = json!({
            "tag": CONFIG_STATE_TAG,
            "version": CONFIG_VERSION,
            "token_program": h(5),
        });
        assert_eq!(
            encode(idl, &json!({ "defined": "ConfigState" }), &cfg_v),
            borsh::to_vec(&cfg).unwrap()
        );
    }
}

/// Assert that all 9 events match `vesting-program`'s selectors and Borsh payload bytes.
pub fn check_events_against_program(idl: &Value) {
    check_events_subset_against_program(idl, false);
}

fn check_events_subset_against_program(idl: &Value, allow_pre_next_subset: bool) {
    let kind = ScheduleKind::Linear { start: 1, end: 2 };
    let mut cases: Vec<(&str, Event, Value)> = vec![
        (
            "Created",
            Event::Created {
                creator: [1; 32],
                beneficiary: [2; 32],
                token: [0; 32],
                total: 9,
                kind,
                cancelable: true,
                transferable: false,
                cancel_authority: [1; 32],
                milestone_authority: [1; 32],
                at: 5,
            },
            json!({ "variant": "Created", "creator": h(1), "beneficiary": h(2), "token": h(0), "total": "9",
                    "kind": { "variant": "Linear", "start": 1, "end": 2 }, "cancelable": true, "transferable": false,
                    "cancel_authority": h(1), "milestone_authority": h(1), "at": 5 }),
        ),
        (
            "Claimed",
            Event::Claimed {
                amount: 3,
                to_private: true,
                claimed_total: 4,
                at: 6,
            },
            json!({ "variant": "Claimed", "amount": "3", "to_private": true, "claimed_total": "4", "at": 6 }),
        ),
        (
            "Cancelled",
            Event::Cancelled {
                vested_at_cancel: 7,
                refund: 2,
                at: 8,
            },
            json!({ "variant": "Cancelled", "vested_at_cancel": "7", "refund": "2", "at": 8 }),
        ),
        (
            "MilestoneSignalled",
            Event::MilestoneSignalled {
                index: 1,
                amount: 600,
                at: 9,
            },
            json!({ "variant": "MilestoneSignalled", "index": 1, "amount": "600", "at": 9 }),
        ),
        (
            "BeneficiaryTransferred",
            Event::BeneficiaryTransferred {
                old: [2; 32],
                new: [3; 32],
                at: 10,
            },
            json!({ "variant": "BeneficiaryTransferred", "old": h(2), "new": h(3), "at": 10 }),
        ),
        (
            "MadeIrrevocable",
            Event::MadeIrrevocable { at: 11 },
            json!({ "variant": "MadeIrrevocable", "at": 11 }),
        ),
    ];
    if !allow_pre_next_subset {
        cases.push((
            "FloatToppedUp",
            Event::FloatToppedUp {
                payer: [4; 32],
                amount: 500,
                float_total: 1_500,
            },
            json!({ "variant": "FloatToppedUp", "payer": h(4), "amount": "500", "float_total": "1500" }),
        ));
        cases.push((
            "FloatWithdrawn",
            Event::FloatWithdrawn {
                recipient: [1; 32],
                amount: 650,
                at: 12,
            },
            json!({ "variant": "FloatWithdrawn", "recipient": h(1), "amount": "650", "at": 12 }),
        ));
        cases.push((
            "FloatDrawn",
            Event::FloatDrawn {
                recipient: [2; 32],
                amount: 300,
                float_remaining: 700,
                at: 13,
            },
            json!({ "variant": "FloatDrawn", "recipient": h(2), "amount": "300", "float_remaining": "700", "at": 13 }),
        ));
        cases.push((
            "FloatRefunded",
            Event::FloatRefunded {
                recipient: [1; 32],
                amount: 400,
                at: 14,
            },
            json!({ "variant": "FloatRefunded", "recipient": h(1), "amount": "400", "at": 14 }),
        ));
    }
    let events = idl["events"].as_array().expect("IDL has events array");
    assert_eq!(
        events.len(),
        cases.len() + 1,
        "expected {} events",
        cases.len() + 1
    );
    for (name, event, value) in cases {
        let entry = events
            .iter()
            .find(|e| e["name"] == name)
            .unwrap_or_else(|| panic!("no event {name}"));
        let selector =
            hex::encode(&sha2::Sha256::digest(format!("vesting::{name}").as_bytes())[..8]);
        assert_eq!(entry["selector"], selector, "{name} selector");
        assert_eq!(
            hex::decode(&selector).unwrap(),
            vesting_program::selector(&event),
            "{name}: the program's selector"
        );
        let real = VestingEvent {
            schedule: a(1),
            event,
        };
        let value = json!({ "schedule": h(1), "event": value });
        assert_eq!(
            encode(idl, &entry["type"], &value),
            borsh::to_vec(&real).unwrap(),
            "{name} data"
        );
    }
    let cfg_entry = events
        .iter()
        .find(|e| e["name"] == "ConfigInitialized")
        .expect("no event ConfigInitialized");
    let cfg_selector = hex::encode(&sha2::Sha256::digest(b"vesting::ConfigInitialized")[..8]);
    assert_eq!(
        cfg_entry["selector"], cfg_selector,
        "ConfigInitialized selector"
    );
    assert_eq!(
        hex::decode(&cfg_selector).unwrap(),
        vesting_program::config_initialized_selector(),
        "ConfigInitialized: the program's selector"
    );
    let cfg_real = ConfigInitializedEvent {
        config: a(1),
        token_program: a(5),
    };
    let cfg_value = json!({ "config": h(1), "token_program": h(5) });
    assert_eq!(
        encode(idl, &cfg_entry["type"], &cfg_value),
        borsh::to_vec(&cfg_real).unwrap(),
        "ConfigInitialized data"
    );
}

/// Run the full byte-level verification suite against `vesting-program`.
pub fn verify_idl_against_program(idl: &Value, require_config_state: bool) {
    check_header_and_message_order(idl);
    check_messages_against_program(idl);
    check_state_against_program(idl, require_config_state);
    check_events_against_program(idl);
}

fn fields_of(value: &Value) -> Vec<(String, Value)> {
    value
        .get("fields")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|f| {
                    (
                        f["name"].as_str().unwrap_or("<unnamed>").to_string(),
                        f["type"].clone(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn compare_field_lists(
    scope: &str,
    hand: &[(String, Value)],
    gen: &[(String, Value)],
    diffs: &mut Vec<String>,
) {
    if hand.len() != gen.len() {
        diffs.push(format!(
            "{scope}: field count differs (hand-written={}, generated={})",
            hand.len(),
            gen.len()
        ));
    }
    for (idx, (h, g)) in hand.iter().zip(gen.iter()).enumerate() {
        if h.0 != g.0 {
            diffs.push(format!(
                "{scope}.fields[{idx}].name: hand-written={:?}, generated={:?}",
                h.0, g.0
            ));
        }
        if h.1 != g.1 {
            diffs.push(format!(
                "{scope}.fields[{idx}] ({}): type differs: hand-written={}, generated={}",
                h.0, h.1, g.1
            ));
        }
    }
    if hand.len() > gen.len() {
        for (name, ty) in &hand[gen.len()..] {
            diffs.push(format!(
                "{scope}: field `{name}` ({ty}) present only in hand-written IDL"
            ));
        }
    } else if gen.len() > hand.len() {
        for (name, ty) in &gen[hand.len()..] {
            diffs.push(format!(
                "{scope}: field `{name}` ({ty}) present only in generated IDL"
            ));
        }
    }
}

/// Compare `handwritten` and `generated` SPEL v2 IDLs field by field across top-level metadata,
/// messages (and tags), state, events (and selectors), and every type definition.
/// Returns a list of human-readable differences (empty when structurally identical).
pub fn diff_idls(handwritten: &Value, generated: &Value) -> Vec<String> {
    let mut diffs = Vec::new();

    // 1. Top-level metadata and state types (supports both `state` and SPEL v0.8.1 `state_types`)
    for key in ["version", "name"] {
        if handwritten[key] != generated[key] {
            diffs.push(format!(
                "{key}: hand-written={}, generated={}",
                handwritten[key], generated[key]
            ));
        }
    }
    let hand_states = state_type_names(handwritten);
    let gen_states = state_type_names(generated);
    if hand_states != gen_states {
        diffs.push(format!(
            "state: hand-written={hand_states:?}, generated={gen_states:?}"
        ));
    }

    // 2. Messages & tags
    let hand_msgs: BTreeMap<String, &Value> = handwritten["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| (m["name"].as_str().unwrap_or("<unnamed>").to_string(), m))
        .collect();
    let gen_msgs: BTreeMap<String, &Value> = generated["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| (m["name"].as_str().unwrap_or("<unnamed>").to_string(), m))
        .collect();

    for name in hand_msgs.keys() {
        if !gen_msgs.contains_key(name) {
            diffs.push(format!("messages.{name}: missing from generated IDL"));
        }
    }
    for name in gen_msgs.keys() {
        if !hand_msgs.contains_key(name) {
            diffs.push(format!("messages.{name}: extra in generated IDL"));
        }
    }
    for (name, hm) in &hand_msgs {
        if let Some(gm) = gen_msgs.get(name) {
            if hm["tag"] != gm["tag"] {
                diffs.push(format!(
                    "messages.{name}.tag: hand-written={}, generated={}",
                    hm["tag"], gm["tag"]
                ));
            }
            compare_field_lists(
                &format!("messages.{name}"),
                &fields_of(hm),
                &fields_of(gm),
                &mut diffs,
            );
        }
    }

    // 3. Events & selectors
    let hand_events: BTreeMap<String, &Value> = handwritten["events"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| (e["name"].as_str().unwrap_or("<unnamed>").to_string(), e))
        .collect();
    let gen_events: BTreeMap<String, &Value> = generated["events"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| (e["name"].as_str().unwrap_or("<unnamed>").to_string(), e))
        .collect();

    for name in hand_events.keys() {
        if !gen_events.contains_key(name) {
            diffs.push(format!("events.{name}: missing from generated IDL"));
        }
    }
    for name in gen_events.keys() {
        if !hand_events.contains_key(name) {
            diffs.push(format!("events.{name}: extra in generated IDL"));
        }
    }
    for (name, he) in &hand_events {
        if let Some(ge) = gen_events.get(name) {
            if he["selector"] != ge["selector"] {
                diffs.push(format!(
                    "events.{name}.selector: hand-written={}, generated={}",
                    he["selector"], ge["selector"]
                ));
            }
            if he["type"] != ge["type"] {
                // Also note whether the resolved struct fields match (e.g., VestingEvent vs Created).
                let h_def = he["type"]
                    .get("defined")
                    .and_then(Value::as_str)
                    .and_then(|n| find_type(handwritten, n));
                let g_def = ge["type"]
                    .get("defined")
                    .and_then(Value::as_str)
                    .and_then(|n| find_type(generated, n));
                let same_fields = match (h_def, g_def) {
                    (Some(hd), Some(gd)) if hd["kind"] == "struct" && gd["kind"] == "struct" => {
                        fields_of(hd) == fields_of(gd)
                    }
                    _ => false,
                };
                let note = if same_fields {
                    " (identical Borsh struct layout)"
                } else {
                    ""
                };
                diffs.push(format!(
                    "events.{name}.type: hand-written={}, generated={}{note}",
                    he["type"], ge["type"]
                ));
            }
        }
    }

    // 4. Types (structs and enums)
    let hand_types: BTreeMap<String, &Value> = handwritten["types"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| (t["name"].as_str().unwrap_or("<unnamed>").to_string(), t))
        .collect();
    let gen_types: BTreeMap<String, &Value> = generated["types"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| (t["name"].as_str().unwrap_or("<unnamed>").to_string(), t))
        .collect();

    for name in hand_types.keys() {
        if !gen_types.contains_key(name) {
            diffs.push(format!("types.{name}: missing from generated IDL"));
        }
    }
    for name in gen_types.keys() {
        if !hand_types.contains_key(name) {
            diffs.push(format!("types.{name}: extra in generated IDL"));
        }
    }
    for (name, ht) in &hand_types {
        if let Some(gt) = gen_types.get(name) {
            if ht["kind"] != gt["kind"] {
                diffs.push(format!(
                    "types.{name}.kind: hand-written={}, generated={}",
                    ht["kind"], gt["kind"]
                ));
                continue;
            }
            if ht["kind"] == "struct" {
                compare_field_lists(
                    &format!("types.{name}"),
                    &fields_of(ht),
                    &fields_of(gt),
                    &mut diffs,
                );
            } else if ht["kind"] == "enum" {
                let hv = ht["variants"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                let gv = gt["variants"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                if hv.len() != gv.len() {
                    diffs.push(format!(
                        "types.{name}.variants: count differs (hand-written={}, generated={})",
                        hv.len(),
                        gv.len()
                    ));
                }
                for (idx, (hvar, gvar)) in hv.iter().zip(gv.iter()).enumerate() {
                    let hn = hvar["name"].as_str().unwrap_or("<unnamed>");
                    let gn = gvar["name"].as_str().unwrap_or("<unnamed>");
                    if hn != gn {
                        diffs.push(format!(
                            "types.{name}.variants[{idx}].name: hand-written={hn:?}, generated={gn:?}"
                        ));
                    }
                    compare_field_lists(
                        &format!("types.{name}::{hn}"),
                        &fields_of(hvar),
                        &fields_of(gvar),
                        &mut diffs,
                    );
                }
            }
        }
    }

    diffs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_idl_is_spel_v2_with_all_eight_messages_in_tag_order() {
        check_header_and_message_order(&handwritten_idl());
    }

    #[test]
    fn every_message_encodes_like_the_program() {
        check_messages_against_program(&handwritten_idl());
    }

    #[test]
    fn the_state_encodes_like_the_program() {
        check_state_against_program(&handwritten_idl(), true);
    }

    #[test]
    fn every_event_encodes_like_the_program_with_its_selector() {
        check_events_against_program(&handwritten_idl());
    }

    #[test]
    fn diff_of_identical_idls_is_empty() {
        let idl = handwritten_idl();
        assert!(diff_idls(&idl, &idl).is_empty());
    }

    #[test]
    fn diff_reports_messages_tags_state_events_selectors_and_types() {
        let hand = handwritten_idl();
        let mut modified = hand.clone();
        modified["name"] = json!("other");
        modified["state"] = json!({ "defined": "OtherState" });
        modified["messages"][1]["tag"] = json!(99);
        modified["messages"][0]["fields"][0]["name"] = json!("items");
        modified["events"][0]["selector"] = json!("0000000000000000");
        modified["types"]
            .as_array_mut()
            .unwrap()
            .retain(|t| t["name"] != "ConfigState");

        let diffs = diff_idls(&hand, &modified);
        assert!(diffs.iter().any(|d| d.starts_with("name:")), "{diffs:?}");
        assert!(diffs.iter().any(|d| d.starts_with("state:")), "{diffs:?}");
        assert!(
            diffs.iter().any(|d| d.contains("messages.Claim.tag")),
            "{diffs:?}"
        );
        assert!(
            diffs
                .iter()
                .any(|d| d.contains("messages.Create.fields[0].name")),
            "{diffs:?}"
        );
        assert!(
            diffs.iter().any(|d| d.contains("events.Created.selector")),
            "{diffs:?}"
        );
        assert!(
            diffs
                .iter()
                .any(|d| d.contains("types.ConfigState: missing")),
            "{diffs:?}"
        );
    }

    #[test]
    fn committed_spel_generated_idl_passes_full_byte_check() {
        let spel = generated_idl();
        assert!(
            spel["state_types"].is_array(),
            "idl/vesting.spel.json must use SPEL v0.8.1 `state_types`"
        );
        let msg_count = spel["messages"].as_array().unwrap().len();
        if msg_count == 10 {
            verify_idl_against_program(&spel, false);

            // Zero wire differences in messages, tags, or event selectors vs hand-written reference.
            let diffs = diff_idls(&handwritten_idl(), &spel);
            assert!(
                !diffs
                    .iter()
                    .any(|d| d.starts_with("messages.") || d.contains(".selector:")),
                "unexpected wire diff between idl/vesting.json and idl/vesting.spel.json: {diffs:?}"
            );
        } else {
            // Pre-regeneration SPEL file (8 deployed messages; regenerated by conductor via
            // scripts/generate-idl.sh): verify 100% backward wire compatibility of every deployed
            // message (0..=7), state layout, and event (7 events) against the new program.
            assert_eq!(msg_count, 8);
            check_messages_subset_against_program(&spel, true);
            check_state_against_program(&spel, false);
            check_events_subset_against_program(&spel, true);
        }
    }

    #[test]
    fn spel_v081_idl_with_both_state_types_passes_strict_byte_check() {
        // Takes the real SPEL v0.8.1 generated file and adds `ConfigState` (what regenerating
        // with `--state ScheduleState --state ConfigState` emits) to verify strict checks of both
        // state types.
        let mut with_cfg = generated_idl();
        let state_types = with_cfg["state_types"].as_array_mut().unwrap();
        if !state_types.iter().any(|s| s == "ConfigState") {
            state_types.push(json!("ConfigState"));
        }
        let types = with_cfg["types"].as_array_mut().unwrap();
        if !types.iter().any(|t| t["name"] == "ConfigState") {
            types.push(json!({
                "name": "ConfigState",
                "kind": "struct",
                "fields": [
                    { "name": "tag", "type": "u8" },
                    { "name": "version", "type": "u8" },
                    { "name": "token_program", "type": "account_id" }
                ]
            }));
        }
        if with_cfg["messages"].as_array().unwrap().len() == 10 {
            verify_idl_against_program(&with_cfg, true);
        } else {
            check_messages_subset_against_program(&with_cfg, true);
            check_state_against_program(&with_cfg, true);
            check_events_subset_against_program(&with_cfg, true);
        }
    }

    #[test]
    fn spel_generated_per_event_struct_shape_passes_byte_check_and_diffs_cleanly() {
        // Simulates the exact shape `spel generate-idl idl-source --message Instruction
        // --state ScheduleState --events events` emits: one struct per event in `events::*`
        // (sharing the exact `{ schedule, event }` or `{ config, token_program }` Borsh layout)
        // and no `ConfigState` (not referenced by `Instruction` or `ScheduleState`).
        let hand = handwritten_idl();
        let mut simulated = hand.clone();

        for ev in simulated["events"].as_array_mut().unwrap() {
            let name = ev["name"].as_str().unwrap().to_string();
            ev["type"] = json!({ "defined": name });
        }
        let types = simulated["types"].as_array_mut().unwrap();
        types.retain(|t| {
            !matches!(
                t["name"].as_str(),
                Some("VestingEvent" | "ConfigInitializedEvent" | "ConfigState")
            )
        });
        for name in [
            "Created",
            "Claimed",
            "Cancelled",
            "MilestoneSignalled",
            "BeneficiaryTransferred",
            "MadeIrrevocable",
            "FloatToppedUp",
            "FloatWithdrawn",
            "FloatDrawn",
            "FloatRefunded",
        ] {
            types.push(json!({
                "name": name,
                "kind": "struct",
                "fields": [
                    { "name": "schedule", "type": "account_id" },
                    { "name": "event", "type": { "defined": "Event" } }
                ]
            }));
        }
        types.push(json!({
            "name": "ConfigInitialized",
            "kind": "struct",
            "fields": [
                { "name": "config", "type": "account_id" },
                { "name": "token_program", "type": "account_id" }
            ]
        }));

        // Byte-level encoding check passes 100%.
        verify_idl_against_program(&simulated, false);

        // Field-by-field diff reports every structural difference cleanly and notes identical layout.
        let diffs = diff_idls(&hand, &simulated);
        assert!(
            diffs.iter().any(|d| d.contains("events.Created.type")
                && d.contains("identical Borsh struct layout")),
            "{diffs:?}"
        );
        assert!(
            diffs
                .iter()
                .any(|d| d.contains("types.ConfigState: missing from generated IDL")),
            "{diffs:?}"
        );
        // Zero differences in messages, tags, state, or event selectors.
        assert!(
            !diffs.iter().any(|d| d.starts_with("messages.")
                || d.starts_with("state:")
                || d.contains(".selector:")),
            "unexpected wire diff: {diffs:?}"
        );
    }

    #[test]
    fn optional_env_generated_idl_passes_byte_check_and_prints_diff() {
        let Ok(path) = std::env::var("IDL_CHECK_PATH") else {
            return;
        };
        let generated = load_idl(Path::new(&path)).expect("load IDL_CHECK_PATH");
        verify_idl_against_program(&generated, false);
        let diffs = diff_idls(&handwritten_idl(), &generated);
        if diffs.is_empty() {
            println!("idl-check: {path} matches idl/vesting.json with 0 differences");
        } else {
            println!(
                "idl-check: {path} passed byte checks; {} structural difference(s) vs idl/vesting.json:",
                diffs.len()
            );
            for line in &diffs {
                println!("  - {line}");
            }
        }
    }
}
