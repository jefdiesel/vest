//! The module's calls with the JSON backend: JSON in, JSON out, as Basecamp calls them.

use super::*;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use vesting_sdk::names::MockRpc;

// The display decimals are module-wide: tests that set them run one at a time.
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn hex_id(byte: u8) -> String {
    hex::encode([byte; 32])
}

fn parse(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

/// A module in a fresh folder, with creator 1, beneficiary 2 and a private account 5 in the
/// "wallet", the clock at `now`, and `decimals`. Its temp folder is removed automatically on drop.
fn fresh(now: u64, decimals: u8) -> Module {
    let (dir, guard) = make_temp_dir("vesting-module");
    let mut module = Module::new(&dir);
    module.temp_dir_guard = Some(Arc::new(guard));
    let configured = parse(
        module.configure(
            &json!({
                "now": now, "decimals": decimals,
                "accounts": [
                    { "id": hex_id(1) }, { "id": hex_id(2) },
                    { "id": hex_id(5), "private": true },
                ]
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    module
}

fn linear(start: u64, end: u64) -> Value {
    json!({ "type": "linear", "start": start, "end": end })
}

fn create_row(total: &str, kind: Value) -> String {
    json!({
        "creator": hex_id(1), "beneficiary": hex_id(2), "token": "LEZ",
        "total": total, "kind": kind, "cancelable": true, "transferable": true
    })
    .to_string()
}

#[test]
fn settings_persist_and_name_the_built_in_network() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    let settings = parse(module.settings());
    assert_eq!(settings["ok"], true);
    assert_eq!(settings["connected"], true);
    assert_eq!(settings["network"]["source"], "built-in");
    assert_eq!(settings["network"]["name"], "lez-testnet");
    assert_eq!(settings["network"]["lez_version"], "0.4.1");
    assert_eq!(settings["network"]["native_decimals"], 0);
    assert_eq!(settings["network"]["rpc"], "https://testnet.lez.logos.co");
    assert_eq!(
        settings["network"]["chain_id"],
        "0404040404040404040404040404040404040404040404040404040404040404"
    );
    assert_eq!(
        settings["network"]["zone_id"],
        "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb"
    );
    assert_eq!(
        settings["network"]["lns_registry"],
        "7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U"
    );
    assert_eq!(
        settings["network"]["program"],
        "Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE"
    );
    assert_eq!(
        settings["network"]["token_program"],
        "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y"
    );
    // The password is held in memory, never written.
    parse(module.configure(r#"{"password":"secret","clock_elf":"/x/clock.bin"}"#));
    let saved = std::fs::read_to_string(module.dir.join("settings.json")).unwrap();
    assert!(saved.contains("/x/clock.bin"));
    assert!(!saved.contains("secret"));
    // A second module on the same folder reads the saved settings.
    let mut again = Module::new(&module.dir);
    assert_eq!(
        parse(again.settings())["settings"]["clock_elf"],
        "/x/clock.bin"
    );
}

#[test]
fn a_network_file_and_overrides() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    let file = module.dir.join("net.json");
    std::fs::write(
        &file,
        json!({
            "format": "names-network/1", "version": 2, "lez": "0.4", "name": "Test chain",
            "chain_id": "AB".repeat(32), "zone_id": "CD".repeat(32), "rpc": "https://rpc.example/",
            "programs": { "vesting": { "id": hex_id(7) }, "token": null }
        })
        .to_string(),
    )
    .unwrap();
    let settings = parse(
        module.configure(
            &json!({ "network_file": file.display().to_string(), "token_program": hex_id(8) })
                .to_string(),
        ),
    );
    assert_eq!(settings["network"]["name"], "Test chain");
    assert_eq!(settings["network"]["chain_id"], "ab".repeat(32));
    assert_eq!(settings["network"]["zone_id"], "cd".repeat(32));
    assert_eq!(settings["network"]["program"], names::base58(&[7u8; 32]));
    assert_eq!(
        settings["network"]["token_program"],
        names::base58(&[8u8; 32])
    );
    // Another RPC is another chain: the file's chain id and zone id no longer apply to it.
    let settings = parse(module.configure(r#"{"rpc":"http://127.0.0.1:3071"}"#));
    assert_eq!(settings["network"]["chain_id"], "");
    assert_eq!(settings["network"]["zone_id"], "");
    // A file for another LEZ line is refused.
    std::fs::write(&file, r#"{"format":"names-network/2","lez":"0.5"}"#).unwrap();
    let refused = parse(module.configure(r#"{"rpc":""}"#));
    assert_eq!(refused["ok"], false);
    assert!(refused["error"].as_str().unwrap().contains("0.4"));
}

#[test]
fn create_list_and_roles_from_the_wallet() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    let made = parse(module.create(&create_row("1000", linear(0, 1000))));
    assert_eq!(made["ok"], true, "{made}");
    assert_eq!(made["id"], 0);
    // "LEZ" is native LEZ: the zero token.
    assert_eq!(made["schedule"]["token"], hex_id(0));
    let listed = parse(module.list());
    let row = &listed["schedules"][0];
    assert_eq!(listed["time"], 500);
    assert_eq!(row["total"], "1000");
    assert_eq!(row["claimable"], "500");
    assert_eq!(row["mine"]["beneficiary"], true);
    assert_eq!(row["mine"]["creator"], true);
    let accounts = parse(module.accounts());
    assert_eq!(accounts["accounts"].as_array().unwrap().len(), 3);
    assert_eq!(accounts["accounts"][2]["private"], true);
}

#[test]
fn accounts_may_be_base58() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    let row = json!({
        "creator": format!("Public/{}", names::base58(&[1u8; 32])),
        "beneficiary": names::base58(&[2u8; 32]),
        "token": "LEZ", "total": "10", "kind": linear(0, 10)
    });
    let made = parse(module.create(&row.to_string()));
    assert_eq!(made["ok"], true, "{made}");
    assert_eq!(made["schedule"]["beneficiary"], hex_id(2));
}

#[test]
fn names_resolve_through_the_lns_registry() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    let lns = module.effective_network().unwrap().lns_registry.unwrap();
    let rpc = Arc::new(MockRpc::new());
    rpc.push_ok(
        "getAccountView",
        names::mock_record_answer(&lns, "alice", &[2u8; 32], u64::MAX),
    );
    module.set_lns_client(RpcClient::new(rpc.clone()));
    let row = json!({
        "creator": hex_id(1), "beneficiary": "alice", "token": "LEZ",
        "total": "10", "kind": linear(0, 10)
    });
    let made = parse(module.create(&row.to_string()));
    assert_eq!(made["ok"], true, "{made}");
    assert_eq!(made["schedule"]["beneficiary"], hex_id(2));
    assert_eq!(made["resolved"][0]["name"], "alice");
    assert_eq!(rpc.call_count("getAccountView"), 1);
    // The name book shows the name beside the address afterwards.
    assert_eq!(parse(module.list())["names"][hex_id(2)], "alice");
    // An unknown name is a plain error and nothing is created.
    rpc.push_ok(
        "getAccountView",
        json!({ "data": { "actor_states": { names::base58(&lns): Vec::<u8>::new() } } }),
    );
    let unknown = parse(module.resolve_name("nobody"));
    assert_eq!(unknown["ok"], false);
    assert!(unknown["error"]
        .as_str()
        .unwrap()
        .contains("unknown LNS name"));
    assert_eq!(
        parse(module.list())["schedules"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn summary_and_public_claim_by_the_beneficiary() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    module.create(&create_row("1000", linear(0, 1000)));
    let summary = parse(module.pre_claim_summary(0, ""));
    assert_eq!(summary["ok"], true, "{summary}");
    assert_eq!(summary["summary"]["claimable"], "500");
    // The JSON ledger charges no fee: nothing simulated, nothing to check.
    assert_eq!(summary["summary"]["estimated_fee"], "0");
    assert_eq!(summary["summary"]["fee_simulated"], false);
    assert_eq!(summary["summary"]["fee_covered"], Value::Null);
    let claim = parse(module.claim_public(0));
    assert_eq!(claim["ok"], true);
    assert_eq!(claim["amount"], "500");
    let again = parse(module.claim_public(0));
    assert_eq!(again["ok"], false);
    assert!(again["error"]
        .as_str()
        .unwrap()
        .to_lowercase()
        .contains("claimable"));
    assert!(again["code"].is_number());
}

#[test]
fn a_private_claim_needs_a_private_account_of_the_wallet() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    module.create(&create_row("1000", linear(0, 1000)));
    // Account 4 is not a private account the wallet holds: refused (RFP Privacy 3, code 1001).
    let wrong = parse(module.claim_private(0, &hex_id(4)));
    assert_eq!(wrong["ok"], false);
    assert_eq!(wrong["code"], 1001);
    // Nor is the wallet's public account 2.
    assert_eq!(parse(module.claim_private(0, &hex_id(2)))["code"], 1001);
    let right = parse(module.claim_private(0, &hex_id(5)));
    assert_eq!(right["ok"], true, "{right}");
    assert_eq!(right["amount"], "500");
    let summary = parse(module.pre_claim_summary(0, &hex_id(5)));
    assert_eq!(summary["summary"]["destination_kind"], "private");
}

#[test]
fn batch_signal_cancel_irrevocable_transfer() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    let rows = json!([
        { "creator": hex_id(1), "beneficiary": hex_id(2), "token": "LEZ", "total": "100", "kind": linear(0, 100) },
        { "creator": hex_id(1), "beneficiary": hex_id(3), "token": "LEZ", "total": "200", "kind": linear(0, 200) }
    ]);
    let made = parse(module.create_batch(&rows.to_string()));
    assert_eq!(made["ids"], json!([0, 1]));
    let milestone = json!({ "type": "milestone", "tranches": ["40", "60"] });
    module.create(&create_row("100", milestone));
    let signalled = parse(module.signal_milestone(2, 0));
    assert_eq!(signalled["amount"], "40");
    let again = parse(module.signal_milestone(2, 0));
    assert_eq!(again["code"], 18);
    let cancel = parse(module.cancel(2));
    assert_eq!(cancel["refund"], "60");
    // The list says when it was cancelled, what went back and what had vested (still claimable).
    let cancelled = &parse(module.list())["schedules"][2];
    assert_eq!(cancelled["cancelled"], true);
    assert_eq!(cancelled["cancelled_at"], 500);
    assert_eq!(cancelled["vested_at_cancel"], "40");
    assert_eq!(cancelled["refund"], "60");
    assert_eq!(cancelled["claimable"], "40");
    let live = &parse(module.list())["schedules"][0];
    assert_eq!(live["cancelled_at"], Value::Null);
    assert_eq!(live["refund"], Value::Null);
    assert_eq!(parse(module.make_irrevocable(2))["ok"], false);
    let transfer = parse(module.transfer_beneficiary(2, &hex_id(4)));
    assert_eq!(transfer["ok"], true);
    assert_eq!(transfer["beneficiary"], hex_id(4));
    assert_eq!(parse(module.make_irrevocable(0))["ok"], true);
}

#[test]
fn bad_input_is_a_plain_error() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    let bad = parse(module.create(&create_row("not-a-number", linear(0, 1000))));
    assert_eq!(bad["ok"], false);
    assert!(bad["error"].as_str().unwrap().contains("total"));
    let missing = parse(module.pre_claim_summary(9, ""));
    assert_eq!(missing["ok"], false);
    assert!(missing["error"].as_str().unwrap().contains("9"));
    assert_eq!(parse(module.import_schedule(&hex_id(9)))["ok"], false);
    assert_eq!(parse(module.configure("{nope"))["ok"], false);
}

#[test]
fn amounts_arrive_ready_formatted() {
    let _serial = lock();
    // Built-in network defaults to 0 decimals (whole LEZ).
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("vesting-whole-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut whole = Module::new(&dir);
    let cfg = parse(
        whole.configure(
            &json!({
                "now": 500,
                "accounts": [{ "id": hex_id(1) }, { "id": hex_id(2) }]
            })
            .to_string(),
        ),
    );
    assert_eq!(cfg["ok"], true, "{cfg}");
    assert_eq!(display::decimals(), 0);
    whole.create(&create_row("1000", linear(0, 1000)));
    let row = &parse(whole.list())["schedules"][0];
    assert_eq!(row["total_display"], "1,000 LEZ");
    assert_eq!(row["claimable_display"], "500 LEZ");

    // Explicit `decimals` setting overrides the network's default.
    let mut module = fresh(500, 2); // 2 decimals: 1000 -> 10 LEZ
    module.create(&create_row("1000", linear(0, 1000)));
    let row = &parse(module.list())["schedules"][0];
    assert_eq!(row["total_display"], "10 LEZ");
    assert_eq!(row["claimable_display"], "5 LEZ");
    let summary = parse(module.pre_claim_summary(0, ""));
    assert_eq!(summary["summary"]["estimated_fee_display"], "0 LEZ");
    let claim = parse(module.claim_public(0));
    assert_eq!(claim["claimed_total_display"], "5 LEZ");
    display::set_decimals(0);
}

#[test]
fn ids_arrive_as_text() {
    assert_eq!(parse_index("id", "0"), Ok(0));
    assert_eq!(parse_index("id", " 42 "), Ok(42));
    assert!(parse_index("id", "")
        .unwrap_err()
        .contains("id must be a whole number"));
    assert!(parse_index("index", "-1").is_err());
    assert!(parse_index("id", "1.5").is_err());
    let answer = parse(bad_input("id must be a whole number, got 'x'"));
    assert_eq!(answer["ok"], false);
}

/// A fake public RPC that always answers like the edge's rate limit: HTTP 429 and an HTML page.
fn rate_limited_rpc() -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            loop {
                let mut length = 0usize;
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let page = "<!DOCTYPE html><html><body><h1>Error 1015</h1><p>You are being rate limited</p></body></html>";
                let head = format!("HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Length: {}\r\n\r\n", page.len());
                if out
                    .write_all(head.as_bytes())
                    .and_then(|_| out.write_all(page.as_bytes()))
                    .is_err()
                {
                    break;
                }
            }
        }
    });
    url
}

#[test]
fn a_rate_limited_network_is_plain_words_never_html() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    module.guard_local_rpc(vesting_sdk::rpc_guard::Policy {
        per_second: 50,
        tries: 3,
        first_wait: std::time::Duration::from_millis(10),
        max_wait: std::time::Duration::from_millis(20),
        ..Default::default()
    });
    let rpc = rate_limited_rpc();
    parse(
        module.configure(
            &json!({ "rpc": rpc, "chain_id": "", "lns_registry": hex_id(7) }).to_string(),
        ),
    );
    let answer = parse(module.resolve_name("alice"));
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["error"], vesting_sdk::rpc_guard::STILL_BUSY);
    let text = answer.to_string();
    assert!(!text.contains("<html") && !text.contains("<h1>"), "{text}");
    assert!(
        answer["detail"].as_str().unwrap_or("").contains("HTTP 429"),
        "{text}"
    );
    // The relay counted every try, and the settings say so.
    let settings = parse(module.settings());
    assert_eq!(settings["network_requests"]["refused"], 3);
}

#[test]
fn an_error_with_html_in_it_never_reaches_the_app() {
    let answer = parse(fail(
        "RPC failed: <!DOCTYPE html><html><body>blocked</body></html>",
    ));
    assert_eq!(answer["ok"], false);
    assert!(!answer.to_string().contains("<html"));
    assert!(answer["error"].as_str().unwrap().contains("can't read"));
}

// ── Names Wallet as the signer ──────────────────────────────────────────────────────

/// A schedule account's state as the Vest program keeps it, in the RPC's answer.
fn schedule_answer(
    program: &[u8; 32],
    schedule: &vesting_core::Schedule,
    asset: vesting_program::Asset,
) -> Value {
    let state = vesting_program::ScheduleState {
        version: 1,
        nonce: [9; 32],
        asset,
        schedule: Some(schedule.clone()),
        float: 0,
        per_claim: 0,
        pending: None,
    };
    let bytes = borsh::to_vec(&state).unwrap();
    json!({ "data": { "actor_states": { names::base58(program): bytes } } })
}

fn clock_answer(timestamp: u64) -> Value {
    let program = vesting_program::clock::clock_account_id().into_value();
    json!({ "data": { "actor_states": { names::base58(&program): borsh::to_vec(&(7u64, timestamp)).unwrap() } } })
}

fn config_answer(program: &[u8; 32], token_program: &[u8; 32]) -> Value {
    let cfg = vesting_program::ConfigState {
        tag: vesting_program::CONFIG_STATE_TAG,
        version: vesting_program::CONFIG_VERSION,
        token_program: lee_core::account::AccountId::new(*token_program),
    };
    let bytes = borsh::to_vec(&cfg).unwrap();
    json!({ "data": { "actor_states": { names::base58(program): bytes } } })
}

/// A module that signs with Names Wallet, reading a scripted chain; schedule account S pays B.
fn names_module(rpc: Arc<MockRpc>) -> Module {
    let mut module = fresh(0, 0);
    module.set_chain_client(RpcClient::new(rpc));
    let answer = parse(
        module.configure(
            &json!({
                "signer": "names",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "program": hex_id(0x99),
            })
            .to_string(),
        ),
    );
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["signer"], "names");
    module
}

fn linear_schedule() -> vesting_core::Schedule {
    let params = vesting_core::CreateParams::linear([1; 32], [2; 32], [0; 32], 1_000, 0, 1_000);
    vesting_core::create(params, 0).unwrap().0
}

#[test]
fn names_wallet_claims_with_a_program_call_it_can_carry() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    let schedule = linear_schedule();
    let s = [0x44u8; 32];
    // Import (one read), a refused claim (one), then the claim: the schedule, the state again
    // and the clock.
    for _ in 0..4 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &schedule, vesting_program::Asset::Native),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    let imported = parse(module.import_schedule(&hex::encode(s)));
    assert_eq!(imported["ok"], true, "{imported}");
    // Not yet connected in Names: the beneficiary's account isn't one Vest was given.
    let refused = parse(module.claim_call(0));
    assert!(
        refused["error"].as_str().unwrap().contains("hasn't shared"),
        "{refused}"
    );
    parse(module.set_accounts(&json!([{ "account": format!("Public/{}", names::base58(&[2; 32])), "account_kind": "public", "balance": "5" }]).to_string()));
    let call = parse(module.claim_call(0));
    assert_eq!(call["ok"], true, "{call}");
    assert_eq!(call["program"], names::base58(&program));
    assert_eq!(call["amount"], "400");
    assert_eq!(
        call["caller"],
        format!("Public/{}", names::base58(&[2; 32]))
    );
    assert_eq!(call["caller_hex"], hex_id(2));
    // The message is the program's ClaimAsOf at the network's time, to the beneficiary itself.
    let expected = vesting_program::Instruction::ClaimAsOf {
        schedule: lee_core::account::AccountId::new(s),
        to: lee_core::account::AccountId::new([2; 32]),
        to_private: false,
        as_of: 400,
    };
    assert_eq!(
        call["instruction_hex"],
        hex::encode(borsh::to_vec(&expected).unwrap())
    );
    // The accounts Names Wallet's propose_call takes: the schedule's data, its LEZ, the signer's LEZ.
    let accounts: Value = serde_json::from_str(call["accounts_json"].as_str().unwrap()).unwrap();
    let sb = names::base58(&s);
    assert_eq!(
        accounts,
        json!([sb, { "account": sb, "balance": true }, { "account": "signer", "balance": true }])
    );
    // The list says the schedule is the wallet's to claim.
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let listed = parse(module.list());
    assert_eq!(
        listed["schedules"][0]["mine"]["beneficiary"], true,
        "{listed}"
    );
    assert_eq!(
        listed["schedules"][0]["address_base58"],
        names::base58(&s),
        "{listed}"
    );
}

#[test]
fn names_wallet_refuses_what_it_cant_sign_in_plain_words() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    for write in [
        module.create(&create_row("10", linear(0, 10))),
        module.cancel(0),
        module.make_irrevocable(0),
        module.signal_milestone(0, 0),
        module.transfer_beneficiary(0, &hex_id(4)),
    ] {
        let answer = parse(write);
        assert_eq!(answer["ok"], false);
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .contains("approve it in the Names app"),
            "{answer}"
        );
    }
    // 0.9.1: a canonical token schedule is claimed publicly through Names Wallet 0.21, but not
    // to an account that holds another token (an account holds one at a time): refused in plain
    // words before Names is asked.
    let net = module.effective_network().unwrap();
    let program = net.program.unwrap();
    let tok_prog = net.token_program.unwrap();
    let token = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(tok_prog),
        definition: lee_core::account::AccountId::new([6; 32]),
    };
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &linear_schedule(), token),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &linear_schedule(), token),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    // Beneficiary holds another token ([7; 32]), not [5; 32]: with programs.ata configured,
    // claim_call resolves to the fixed ATA for (beneficiary, [5; 32]) instead of stranding the user.
    rpc.push_ok(
        "getAccountView",
        token_state_answer(
            &tok_prog,
            &names_backend::TokenState::Holding(names_backend::TokenHolding {
                definition_id: lee_core::account::AccountId::new([7; 32]),
                balance: 5,
            }),
        ),
    );
    // Fixed ATA does not exist yet -> offers one-approval ATA Create.
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );
    assert_eq!(parse(module.import_schedule(&hex_id(0x45)))["ok"], true);
    parse(module.set_accounts(
        &json!([{ "account": format!("Public/{}", names::base58(&[2; 32])) }]).to_string(),
    ));
    let answer = parse(module.claim_call(0));
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["needs_holding"], true, "{answer}");
    assert_eq!(answer["needs_ata"], true, "{answer}");
    let ata_prog = module.effective_network().unwrap().ata_program.unwrap();
    let (expected_ata, _) =
        vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, [2; 32], [6; 32]);
    assert_eq!(answer["ata_account"], names::base58(&expected_ata));
    assert_eq!(answer["setup"]["program"], names::base58(&ata_prog));
}

/// The clock entry Names Wallet 0.18 takes, with the LEZ v0.4.1 clock's ids (read on the official
/// testnet 2026-12-02: account 4Bdcj… holds the clock under program 7timEoFD…, the system program
/// name "clock"; rc3's built-in id was 2hwaRW8s…).
#[test]
fn the_clock_entry_names_the_v041_clock() {
    assert_eq!(
        names_backend::clock_entry(),
        json!({
            "account": "4BdcjoXkq786TMWcBGGHqcxeLYMZmn17rL4eM9ZyRWNT",
            "program": "7timEoFDdtDAjQdKWNB5GFAHBAtZy6j1hfu6UKvjoki2",
        })
    );
}

#[test]
fn names_wallet_creates_a_schedule_with_a_call_that_reads_the_clock() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    // Not yet connected in Names: the creator's account isn't one Vest was given.
    let row = create_row("1000", linear(500, 1_500));
    let refused = parse(module.create_call(&row));
    assert!(
        refused["error"].as_str().unwrap().contains("hasn't shared"),
        "{refused}"
    );
    parse(module.set_accounts(&json!([{ "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public", "balance": "5000" }]).to_string()));
    // A bad schedule is refused at the network's time, before anything is asked.
    rpc.push_ok("getAccountView", clock_answer(400));
    let bad = parse(module.create_call(&create_row("1000", linear(1_500, 500))));
    assert_eq!(bad["ok"], false, "{bad}");
    // The clock, then the schedule's address (nothing there yet).
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    let call = parse(module.create_call(&row));
    assert_eq!(call["ok"], true, "{call}");
    assert_eq!(call["program"], names::base58(&program));
    assert_eq!(call["amount"], "1000");
    assert_eq!(
        call["caller"],
        format!("Public/{}", names::base58(&[1; 32]))
    );
    assert_eq!(call["caller_hex"], hex_id(1));
    assert_eq!(call["beneficiary_base58"], names::base58(&[2; 32]));
    assert!(
        call["summary"]
            .as_str()
            .unwrap()
            .starts_with("Create a Vest schedule"),
        "{call}"
    );
    // The message is the program's Create of exactly this schedule, native LEZ, at its address.
    let bytes = hex::decode(call["instruction_hex"].as_str().unwrap()).unwrap();
    let vesting_program::Instruction::Create { schedules } = borsh::from_slice(&bytes).unwrap()
    else {
        panic!("not a create");
    };
    assert_eq!(schedules.len(), 1);
    let n = &schedules[0];
    assert_eq!(
        (n.asset, n.total, n.beneficiary),
        (
            vesting_program::Asset::Native,
            1000,
            lee_core::account::AccountId::new([2; 32])
        )
    );
    assert_eq!(
        n.kind,
        vesting_core::ScheduleKind::Linear {
            start: 500,
            end: 1_500
        }
    );
    let program_id = lee_core::account::AccountId::new(program);
    let creator = lee_core::account::AccountId::new([1; 32]);
    let address = vesting_program::schedule_address(&program_id, &creator, &n.nonce);
    let s = names::base58(address.value());
    assert_eq!(call["schedule_address"], s);
    assert_eq!(call["schedule_address_hex"], hex::encode(address.value()));
    // The accounts: the creator's LEZ, the schedule's account (made from its seed) and its LEZ,
    // and the network clock.
    let seed = hex::encode(vesting_program::schedule_seed(&creator, &n.nonce).as_ref());
    let accounts: Value = serde_json::from_str(call["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([
            { "account": "signer", "balance": true },
            { "account": s, "seed": seed },
            { "account": s, "seed": seed, "balance": true },
            names_backend::clock_entry(),
        ])
    );
    // Each call picks a new address.
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    let again = parse(module.create_call(&row));
    assert_ne!(again["schedule_address"], call["schedule_address"]);
    // Sponsoring a native LEZ schedule is refused.
    let bad_sponsor = json!({
        "creator": hex_id(1), "beneficiary": hex_id(2), "token": "LEZ",
        "total": "10", "kind": linear(500, 1_500),
        "sponsor_deposit": "100", "sponsor_per_claim": "50"
    })
    .to_string();
    let refused_sponsor = parse(module.create_call(&bad_sponsor));
    assert_eq!(refused_sponsor["ok"], false, "{refused_sponsor}");
    assert!(
        refused_sponsor["error"]
            .as_str()
            .unwrap()
            .contains("token schedules"),
        "{refused_sponsor}"
    );
}

#[test]
fn names_wallet_cancels_and_manages_a_schedule_with_calls_that_read_the_clock() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    let schedule = linear_schedule();
    let s = [0x46u8; 32];
    let sb = names::base58(&s);
    let state = || schedule_answer(&program, &schedule, vesting_program::Asset::Native);
    rpc.push_ok("getAccountView", state());
    parse(module.import_schedule(&hex::encode(s)));
    // The cancel authority (the creator, account 1) signs: the refund goes to its own LEZ.
    parse(module.set_accounts(&json!([{ "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public" }]).to_string()));
    for _ in 0..2 {
        rpc.push_ok("getAccountView", state());
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    let cancel = parse(module.cancel_call(0));
    assert_eq!(cancel["ok"], true, "{cancel}");
    assert_eq!(cancel["amount"], "600", "what hasn't vested at 400 of 1000");
    let expected = vesting_program::Instruction::Cancel {
        schedule: lee_core::account::AccountId::new(s),
    };
    assert_eq!(
        cancel["instruction_hex"],
        hex::encode(borsh::to_vec(&expected).unwrap())
    );
    let accounts: Value = serde_json::from_str(cancel["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([sb, { "account": sb, "balance": true }, { "account": "signer", "balance": true }, names_backend::clock_entry()])
    );
    // Irrevocable: the schedule's data and LEZ, and the clock; nothing of the signer's LEZ.
    for _ in 0..2 {
        rpc.push_ok("getAccountView", state());
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    let irrevocable = parse(module.irrevocable_call(0));
    assert_eq!(irrevocable["ok"], true, "{irrevocable}");
    let accounts: Value =
        serde_json::from_str(irrevocable["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([sb, { "account": sb, "balance": true }, names_backend::clock_entry()])
    );
    // Not the milestone kind: refused in the program's words before anything is asked.
    for _ in 0..2 {
        rpc.push_ok("getAccountView", state());
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    assert_eq!(parse(module.signal_call(0, 0))["ok"], false);
    // A transfer needs the beneficiary, which Vest wasn't given.
    rpc.push_ok("getAccountView", state());
    let refused = parse(module.transfer_call(0, &hex_id(4)));
    assert!(
        refused["error"].as_str().unwrap().contains("beneficiary"),
        "{refused}"
    );
}

#[test]
fn set_accounts_keeps_unknown_balance_distinct_from_zero() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc);
    let input = json!([
        { "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public", "balance": Value::Null },
        { "account": format!("Public/{}", names::base58(&[2; 32])), "account_kind": "public" },
        { "account": format!("Public/{}", names::base58(&[3; 32])), "account_kind": "public", "balance": "0" },
        { "account": format!("Public/{}", names::base58(&[4; 32])), "account_kind": "public", "balance": "1500000000" },
    ]);
    assert_eq!(parse(module.set_accounts(&input.to_string()))["ok"], true);
    let got = parse(module.accounts());
    assert_eq!(got["ok"], true, "{got}");
    let rows = got["accounts"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["balance"], Value::Null);
    assert_eq!(rows[0]["balance_display"], "Reading…");
    assert_eq!(rows[1]["balance"], Value::Null);
    assert_eq!(rows[1]["balance_display"], "Reading…");
    assert_eq!(rows[2]["balance"], "0");
    assert_eq!(rows[2]["balance_display"], "0 LEZ");
    assert_eq!(rows[3]["balance"], "1500000000");
    assert_eq!(rows[3]["balance_display"], "1,500,000,000 LEZ");
}

#[test]
fn signal_call_summary_uses_one_based_milestone_number() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    let params = vesting_core::CreateParams {
        creator: [1; 32],
        beneficiary: [2; 32],
        token: [0; 32],
        total: 100,
        kind: vesting_core::ScheduleKind::Milestone {
            tranches: vec![40, 60],
        },
        cancelable: None,
        transferable: None,
        cancel_authority: None,
        milestone_authority: None,
    };
    let schedule = vesting_core::create(params, 0).unwrap().0;
    let s = [0x4du8; 32];
    let state = || schedule_answer(&program, &schedule, vesting_program::Asset::Native);
    rpc.push_ok("getAccountView", state());
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);
    parse(
        module.set_accounts(
            &json!([{ "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public" }])
                .to_string(),
        ),
    );
    for _ in 0..2 {
        rpc.push_ok("getAccountView", state());
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    let code = short_code(&names::base58(&s));
    let first = parse(module.signal_call(0, 0));
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(
        first["summary"],
        format!(
            "Unlock milestone 1 of Vest schedule {code}: 40 LEZ becomes claimable by its beneficiary"
        )
    );
    for _ in 0..2 {
        rpc.push_ok("getAccountView", state());
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    let second = parse(module.signal_call(0, 1));
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(
        second["summary"],
        format!(
            "Unlock milestone 2 of Vest schedule {code}: 60 LEZ becomes claimable by its beneficiary"
        )
    );
}

// ── Deep-review fixes (module 0.5.3; see .ref/VERIFIED.md) ───────────────────────────

#[test]
fn a_private_account_never_holds_a_schedule_role() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    let private = format!("Private/{}", names::base58(&[2; 32]));
    for field in ["beneficiary", "cancel_authority", "milestone_authority"] {
        let mut row: Value = serde_json::from_str(&create_row("1000", linear(0, 1000))).unwrap();
        row[field] = json!(private);
        let refused = parse(module.create(&row.to_string()));
        assert_eq!(refused["ok"], false, "{field}: {refused}");
        assert!(
            refused["error"]
                .as_str()
                .unwrap()
                .contains("private account"),
            "{refused}"
        );
    }
    // A Public/ address of the same account is fine.
    let mut row: Value = serde_json::from_str(&create_row("1000", linear(0, 1000))).unwrap();
    row["beneficiary"] = json!(format!("Public/{}", names::base58(&[2; 32])));
    assert_eq!(parse(module.create(&row.to_string()))["ok"], true);
    // Through Names Wallet: an account it gave Vest as private is refused even without the prefix.
    let rpc = Arc::new(MockRpc::new());
    let mut wallet = names_module(rpc);
    parse(wallet.set_accounts(&json!([
        { "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public" },
        { "account": format!("Private/{}", names::base58(&[6; 32])), "account_kind": "private" },
    ]).to_string()));
    let mut row: Value = serde_json::from_str(&create_row("1000", linear(0, 1000))).unwrap();
    row["beneficiary"] = json!(names::base58(&[6; 32]));
    let refused = parse(wallet.create_call(&row.to_string()));
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("private account"),
        "{refused}"
    );
    let refused = parse(wallet.transfer_call(0, &format!("Private/{}", names::base58(&[6; 32]))));
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("private account"),
        "{refused}"
    );
}

#[test]
fn a_failed_clock_read_is_an_error_not_1970() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    // Nothing queued: the clock read fails, which the backend reads as time 0.
    let listed = parse(module.list());
    assert_eq!(listed["ok"], false, "{listed}");
    assert!(
        listed["error"].as_str().unwrap().contains("clock"),
        "{listed}"
    );
    rpc.push_ok("getAccountView", clock_answer(400));
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["time"], 400);
}

#[test]
fn the_creator_makes_a_schedule_permanent_when_the_cancel_authority_is_someone_else() {
    let _serial = lock();
    let mut module = fresh(500, 9);
    let mut row: Value = serde_json::from_str(&create_row("1000", linear(0, 1000))).unwrap();
    row["cancel_authority"] = json!(hex_id(9)); // not an account of this wallet
    assert_eq!(parse(module.create(&row.to_string()))["ok"], true);
    let done = parse(module.make_irrevocable(0));
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(parse(module.list())["schedules"][0]["cancelable"], false);
}

#[test]
fn a_token_schedule_is_not_shown_as_lez() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    let mut row: Value = serde_json::from_str(&create_row("1000000", linear(0, 1000))).unwrap();
    row["token"] = json!(hex_id(7));
    assert_eq!(parse(module.create(&row.to_string()))["ok"], true);
    module.create(&create_row("1000000", linear(0, 1000)));
    let listed = parse(module.list());
    let token = &listed["schedules"][0];
    assert_eq!(token["total_display"], "1,000,000 base units");
    assert_eq!(token["claimable_display"], "500,000 base units");
    assert_eq!(listed["schedules"][1]["total_display"], "1,000,000 LEZ");
}

#[test]
fn names_wallet_claim_call_uses_raw_clock_when_clock_steps_backwards() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    // Schedule cancelled at t = 600: last_time = 600, vested_at_cancel = 600, claimed = 0.
    let base = linear_schedule();
    let (cancelled, _, _) = vesting_core::cancel(&base, [1; 32], 600).unwrap();
    assert_eq!(cancelled.last_time, 600);
    let s = [0x47u8; 32];
    for _ in 0..3 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &cancelled, vesting_program::Asset::Native),
        );
    }
    // Canonical chain clock stepped backwards to 550 (< last_time 600).
    rpc.push_ok("getAccountView", clock_answer(550));
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);
    parse(module.set_accounts(
        &json!([{ "account": format!("Public/{}", names::base58(&[2; 32])), "account_kind": "public" }]).to_string(),
    ));
    let call = parse(module.claim_call(0));
    assert_eq!(call["ok"], true, "{call}");
    assert_eq!(call["amount"], "600");
    assert_eq!(call["as_of"], 550);
    let bytes = hex::decode(call["instruction_hex"].as_str().unwrap()).unwrap();
    let expected = vesting_program::Instruction::ClaimAsOf {
        schedule: lee_core::account::AccountId::new(s),
        to: lee_core::account::AccountId::new([2; 32]),
        to_private: false,
        as_of: 550,
    };
    assert_eq!(bytes, borsh::to_vec(&expected).unwrap());
}

// ── Private claims through Names Wallet (RFP-017 M4) ────────────────────────────────

fn schedule_answer_sponsored(
    program: &[u8; 32],
    schedule: &vesting_core::Schedule,
    asset: vesting_program::Asset,
    float: u128,
    per_claim: u128,
) -> Value {
    let state = vesting_program::ScheduleState {
        version: 1,
        nonce: [9; 32],
        asset,
        schedule: Some(schedule.clone()),
        float,
        per_claim,
        pending: None,
    };
    let bytes = borsh::to_vec(&state).unwrap();
    json!({ "data": { "actor_states": { names::base58(program): bytes } } })
}

#[test]
fn names_wallet_builds_a_private_claim_call() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    let schedule = linear_schedule();
    let s = [0x48u8; 32];
    let priv_id = [0x55u8; 32];
    let priv_text = format!("Private/{}", names::base58(&priv_id));
    let pub_text = format!("Public/{}", names::base58(&[2; 32]));
    // Import (1), private_claim_call -> schedule(id) (1) + backend state_of (1) + clock (1).
    for _ in 0..3 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &schedule, vesting_program::Asset::Native),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);
    parse(
        module.set_accounts(
            &json!([
                { "account": pub_text, "account_kind": "public", "balance": "10000000" },
                { "account": priv_text, "account_kind": "private", "balance": Value::Null },
            ])
            .to_string(),
        ),
    );
    let built = parse(module.private_claim_call(0, &priv_text));
    assert_eq!(built["ok"], true, "{built}");
    assert_eq!(built["account"], priv_text);
    assert_eq!(built["amount"], "400");
    assert_eq!(built["caller"], pub_text);
    assert_eq!(built["caller_hex"], hex_id(2));
    assert_eq!(built["schedule_address"], hex::encode(s));
    assert_eq!(built["as_of"], 400);
    assert_eq!(built["is_token"], false);
    assert!(built["disclosure"]
        .as_str()
        .unwrap()
        .contains("The fee is paid in public from"));
    assert!(built["disclosure"]
        .as_str()
        .unwrap()
        .contains("A one-time address receives it"));

    let call = &built["call"];
    assert_eq!(call["signer"], pub_text);
    assert_eq!(call["programs"], json!([names::base58(&program)]));
    assert_eq!(call["fee_payer"], "signer");
    assert_eq!(call["reveal_account"], false);
    let openings = call["openings"].as_array().unwrap();
    assert_eq!(openings.len(), 1);
    let opening: [u8; 32] = hex::decode(openings[0].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let expected_alias = lee_core::account::AccountId::new(priv_id).blinded(&opening);
    let msg_bytes = hex::decode(call["message"].as_str().unwrap()).unwrap();
    let decoded: vesting_program::Instruction = borsh::from_slice(&msg_bytes).unwrap();
    assert_eq!(
        decoded,
        vesting_program::Instruction::ClaimAsOf {
            schedule: lee_core::account::AccountId::new(s),
            to: expected_alias,
            to_private: true,
            as_of: 400,
        }
    );
    // Exact actor order matching sdk/src/lez.rs:881-945 (root is signer on programs[0]).
    let sb = names::base58(&s);
    let pb = names::base58(&program);
    assert_eq!(
        call["accounts"],
        json!([
            { "account": sb, "program": pb },
            { "account": sb, "program": "native" },
            { "actor": "account", "program": "native", "openings": true, "authorizes": false },
            { "actor": "signer", "program": "native" },
        ])
    );
    assert_eq!(
        call["declared"],
        json!({
            "credits": [{ "asset": "LEZ", "amount": "400" }],
            "signer_debits": [],
            "max_fee": names_backend::PRIVATE_CLAIM_MAX_FEE.to_string(),
        })
    );
}

#[test]
fn names_wallet_builds_a_token_private_claim_call() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let tok_prog = [0x61u8; 32];
    let tok_def = [0x62u8; 32];
    let mut module = names_token_module(rpc.clone(), tok_prog);
    let program = module.effective_network().unwrap().program.unwrap();
    let asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(tok_prog),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    let params = vesting_core::CreateParams::linear([1; 32], [2; 32], tok_def, 1_000, 0, 1_000);
    let schedule = vesting_core::create(params, 0).unwrap().0;
    let s = [0x49u8; 32];
    let priv_id = [0x56u8; 32];
    let priv_text = format!("Private/{}", names::base58(&priv_id));
    let pub_text = format!("Public/{}", names::base58(&[2; 32]));
    parse(
        module.set_accounts(
            &json!([
                { "account": pub_text, "account_kind": "public", "balance": "10000000" },
                { "account": priv_text, "account_kind": "private" },
            ])
            .to_string(),
        ),
    );
    // Unsponsored token schedule (float = 0), with no token definition state -> falls back to "base units".
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &schedule, asset),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);
    let built = parse(module.private_claim_call(0, &priv_text));
    assert_eq!(built["ok"], true, "{built}");
    assert_eq!(built["is_token"], true);
    assert_eq!(built["amount_display"], "400 base units");
    let call = &built["call"];
    let sb = names::base58(&s);
    let pb = names::base58(&program);
    let cfg_b58 = names::base58(
        &vesting_program::config_address(&lee_core::account::AccountId::new(program)).into_value(),
    );
    let tpb = names::base58(&tok_prog);
    let tdb = names::base58(&tok_def);
    assert_eq!(call["programs"], json!([pb, tpb]));
    assert_eq!(call["fee_payer"], "signer");
    assert_eq!(
        call["accounts"],
        json!([
            { "account": sb, "program": pb },
            { "account": cfg_b58, "program": pb },
            { "account": sb, "program": tpb },
            { "actor": "account", "program": tpb, "openings": true },
            { "account": tdb, "program": tpb },
            { "actor": "account", "program": "native", "openings": true },
            { "account": sb, "program": "native" },
            { "actor": "signer", "program": "native" },
        ])
    );
    assert_eq!(
        call["declared"]["credits"],
        json!([{ "asset": format!("token:{}", hex::encode(tok_def)), "amount": "400" }])
    );

    // Sponsored token schedule (float > 0, per_claim > 0) with a named token definition:
    // adds creator native refund actor, LEZ draw credit, and names the token in amount_display/summary.
    let mut def_bytes = vec![0u8];
    def_bytes.extend_from_slice(&borsh::to_vec(&"VESTTEST".to_string()).unwrap());
    def_bytes.extend_from_slice(&borsh::to_vec(&50_000_000u128).unwrap());
    def_bytes.extend_from_slice(&borsh::to_vec(&Option::<[u8; 32]>::None).unwrap());
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer_sponsored(&program, &schedule, asset, 10_000_000, 3_000_000),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok(
        "getAccountView",
        json!({ "data": { "actor_states": { tpb: def_bytes } } }),
    );
    let sponsored = parse(module.private_claim_call(0, &priv_text));
    assert_eq!(sponsored["ok"], true, "{sponsored}");
    assert_eq!(sponsored["token_name"], "VESTTEST");
    assert_eq!(sponsored["amount_display"], "400 base units of VESTTEST");
    assert!(sponsored["summary"]
        .as_str()
        .unwrap()
        .contains("400 base units of VESTTEST"));
    assert_eq!(
        sponsored["call"]["accounts"]
            .as_array()
            .unwrap()
            .last()
            .unwrap(),
        &json!({ "account": names::base58(&[1; 32]), "program": "native" })
    );
    assert_eq!(
        sponsored["call"]["declared"]["credits"],
        json!([
            { "asset": format!("token:{}", hex::encode(tok_def)), "amount": "400" },
            { "asset": "LEZ", "amount": "3000000" },
        ])
    );
}

#[test]
fn names_wallet_private_claim_call_refusals() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    let schedule = linear_schedule();
    let s = [0x4au8; 32];
    let priv_id = [0x57u8; 32];
    let priv_text = format!("Private/{}", names::base58(&priv_id));
    let pub_text = format!("Public/{}", names::base58(&[2; 32]));
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);

    // 1. Beneficiary not shared.
    parse(
        module.set_accounts(
            &json!([{ "account": priv_text, "account_kind": "private" }]).to_string(),
        ),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let r = parse(module.private_claim_call(0, &priv_text));
    assert_eq!(r["ok"], false, "{r}");
    assert!(
        r["error"].as_str().unwrap().contains("hasn't shared"),
        "{r}"
    );

    // 2. Private account not shared.
    parse(
        module
            .set_accounts(&json!([{ "account": pub_text, "account_kind": "public" }]).to_string()),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let r = parse(module.private_claim_call(0, &priv_text));
    assert_eq!(r["ok"], false, "{r}");
    assert!(
        r["error"].as_str().unwrap().contains("hasn't been shared"),
        "{r}"
    );

    // 3. A public account given as the private one (prefixed and bare).
    let r = parse(module.private_claim_call(0, &pub_text));
    assert_eq!(r["ok"], false, "{r}");
    assert!(
        r["error"].as_str().unwrap().contains("not a public one"),
        "{r}"
    );

    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let r = parse(module.private_claim_call(0, &names::base58(&[2; 32])));
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("public"), "{r}");

    // 4. Nothing claimable (clock at 0, linear start = 0).
    parse(
        module.set_accounts(
            &json!([
                { "account": pub_text, "account_kind": "public" },
                { "account": priv_text, "account_kind": "private" },
            ])
            .to_string(),
        ),
    );
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &schedule, vesting_program::Asset::Native),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(1));
    // Wait: at clock 1 of [0..1000], 1 unit is claimable; use a schedule starting at 500 instead.
    let future_params =
        vesting_core::CreateParams::linear([1; 32], [2; 32], [0; 32], 1_000, 500, 1_500);
    let future = vesting_core::create(future_params, 0).unwrap().0;
    let s2 = [0x4bu8; 32];
    for _ in 0..3 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &future, vesting_program::Asset::Native),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(100));
    // Drain the earlier 3 queued replies by using schedule 0 once first.
    assert_eq!(parse(module.private_claim_call(0, &priv_text))["ok"], true);
    assert_eq!(parse(module.import_schedule(&hex::encode(s2)))["ok"], true);
    let r = parse(module.private_claim_call(1, &priv_text));
    assert_eq!(r["ok"], false, "{r}");
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("claimable"),
        "{r}"
    );
}

#[test]
fn private_claim_check_reports_covered_short_reserve_and_reverts() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    let schedule = linear_schedule();
    let s = [0x4cu8; 32];
    let pub_text = format!("Public/{}", names::base58(&[2; 32]));
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);
    parse(
        module.set_accounts(
            &json!([{ "account": pub_text, "account_kind": "public", "balance": "350000" }])
                .to_string(),
        ),
    );

    // 1. Short between fee and reserve (mirrors words::tests / render.rs:202-214).
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let short_quote = json!({
        "fee_about": "341088",
        "fee_at_most": "425032",
        "reserve": "425032",
        "payer": pub_text,
        "payer_balance": "350000",
        "covered": false,
        "short_by": "75032",
        "reverts": false,
        "refused": true,
        "refusal": "fee_short",
    });
    let chk = parse(module.private_claim_check(0, &short_quote.to_string()));
    assert_eq!(chk["ok"], true, "{chk}");
    assert_eq!(chk["covered"], false);
    assert_eq!(chk["short_by"], "75032");
    assert_eq!(
        chk["lines"][1],
        "fee check: NOT ENOUGH: the payer will have 350000, 75032 short"
    );
    let action = chk["action"].as_str().unwrap();
    assert!(action.starts_with("Add at least "), "{action}");
    assert!(action.contains("then Check claim again."), "{action}");
    assert!(chk["disclosure"]
        .as_str()
        .unwrap()
        .contains("The fee is paid in public from"));

    // 2. Covered at exact reserve.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let ok_quote = json!({
        "fee_about": "341088",
        "fee_at_most": "425032",
        "reserve": "425032",
        "payer": pub_text,
        "payer_balance": "425032",
        "covered": true,
        "short_by": "0",
        "reverts": false,
        "refused": false,
        "refusal": Value::Null,
    });
    let chk = parse(module.private_claim_check(0, &ok_quote.to_string()));
    assert_eq!(chk["ok"], true, "{chk}");
    assert_eq!(chk["covered"], true);
    assert_eq!(chk["short_by"], "0");
    assert_eq!(chk["action"], "");
    assert!(chk["lines"][1]
        .as_str()
        .unwrap()
        .starts_with("fee check: ok"));

    // 3. Reverts.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let revert_quote = json!({
        "fee_about": "341088",
        "fee_at_most": "425032",
        "reserve": "425032",
        "payer": pub_text,
        "payer_balance": "10000000",
        "covered": true,
        "short_by": "0",
        "reverts": true,
        "revert_reason": "nothing claimable yet",
        "refused": true,
        "refusal": "reverts",
    });
    let chk = parse(module.private_claim_check(0, &revert_quote.to_string()));
    assert_eq!(chk["ok"], true, "{chk}");
    assert_eq!(chk["covered"], false);
    assert_eq!(
        chk["action"],
        "The network would refuse this claim: nothing claimable yet. Nothing was sent."
    );
    assert!(chk["lines"].as_array().unwrap().iter().any(|l| l
        .as_str()
        .unwrap_or("")
        .contains("REVERTS: nothing claimable yet")));

    // 4. Fallback to shared account balance when quote omits payer_balance.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let no_bal_quote = json!({
        "fee_about": "341088",
        "reserve": "425032",
        "reverts": false,
        "refused": false,
    });
    let chk = parse(module.private_claim_check(0, &no_bal_quote.to_string()));
    assert_eq!(chk["ok"], true, "{chk}");
    assert_eq!(chk["covered"], false);
    assert_eq!(chk["available"], "350000");
    assert_eq!(chk["short_by"], "75032");
}

#[test]
fn token_schedules_in_list_show_the_definition_name_and_cache_it() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let net = module.effective_network().unwrap();
    let program = net.program.unwrap();
    let tok_prog = net.token_program.unwrap();
    let tok_def = [0x63u8; 32];
    let asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(tok_prog),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    let params =
        vesting_core::CreateParams::linear([1; 32], [2; 32], tok_def, 50_000_000, 0, 1_000);
    let schedule = vesting_core::create(params, 0).unwrap().0;
    let s = [0x4eu8; 32];
    let pub_text = format!("Public/{}", names::base58(&[2; 32]));
    parse(
        module
            .set_accounts(&json!([{ "account": pub_text, "account_kind": "public" }]).to_string()),
    );
    // Import schedule (reads schedule + on-chain config once, then caches config).
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);

    // First list(): clock, schedule, then token definition read (VESTTEST).
    let mut def_bytes = vec![0u8];
    def_bytes.extend_from_slice(&borsh::to_vec(&"VESTTEST".to_string()).unwrap());
    def_bytes.extend_from_slice(&borsh::to_vec(&50_000_000u128).unwrap());
    def_bytes.extend_from_slice(&borsh::to_vec(&Option::<[u8; 32]>::None).unwrap());
    rpc.push_ok("getAccountView", clock_answer(500));
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    rpc.push_ok(
        "getAccountView",
        json!({ "data": { "actor_states": { names::base58(&tok_prog): def_bytes } } }),
    );
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    let row = &listed["schedules"][0];
    assert_eq!(row["token_name"], "VESTTEST");
    assert_eq!(row["total_display"], "50,000,000 base units of VESTTEST");
    assert_eq!(
        row["claimable_display"],
        "25,000,000 base units of VESTTEST"
    );
    assert_eq!(row["locked_display"], "25,000,000 base units of VESTTEST");
    assert_eq!(row["claimed_display"], "0 base units of VESTTEST");

    // Second list(): token name is cached, so only clock + schedule are read (no 3rd RPC call).
    let views_before = rpc.call_count("getAccountView");
    rpc.push_ok("getAccountView", clock_answer(500));
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    let again = parse(module.list());
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!(
        again["schedules"][0]["total_display"],
        "50,000,000 base units of VESTTEST"
    );
    assert_eq!(rpc.call_count("getAccountView"), views_before + 2);
}

// ── Token selection and token schedule creation (RFP-017 M4) ────────────────────────

fn token_state_answer(token_program: &[u8; 32], state: &names_backend::TokenState) -> Value {
    let bytes = borsh::to_vec(state).unwrap();
    json!({ "data": { "actor_states": { names::base58(token_program): bytes } } })
}

fn names_token_module(rpc: Arc<MockRpc>, token_program: [u8; 32]) -> Module {
    let mut module = fresh(0, 0);
    module.set_chain_client(RpcClient::new(rpc));
    let answer = parse(
        module.configure(
            &json!({
                "signer": "names",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "program": hex_id(0x99),
                "token_program": hex::encode(token_program),
            })
            .to_string(),
        ),
    );
    assert_eq!(answer["ok"], true, "{answer}");
    module
}

#[test]
fn token_holdings_reads_public_holdings_and_definitions() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let tok_prog = [0x88u8; 32];
    let tok_def = [0x62u8; 32];
    let mut module = names_token_module(rpc.clone(), tok_prog);
    let program = module.effective_network().unwrap().program.unwrap();
    parse(
        module.set_accounts(
            &json!([
                { "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public", "balance": "5000" },
                { "account": format!("Public/{}", names::base58(&[2; 32])), "account_kind": "public", "balance": "0" },
                { "account": format!("Private/{}", names::base58(&[5; 32])), "account_kind": "private" },
            ])
            .to_string(),
        ),
    );
    // On-chain config (cached), then account 1 holds 1,000,000 of tok_def ("Acme"), account 2 holds none; private 5 is skipped.
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_state_answer(
            &tok_prog,
            &names_backend::TokenState::Holding(names_backend::TokenHolding {
                definition_id: lee_core::account::AccountId::new(tok_def),
                balance: 1_000_000,
            }),
        ),
    );
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    rpc.push_ok(
        "getAccountView",
        token_state_answer(
            &tok_prog,
            &names_backend::TokenState::Definition(names_backend::TokenDefinition {
                name: "Acme".into(),
                total_supply: 5_000_000,
                authority: None,
            }),
        ),
    );

    let got = parse(module.token_holdings());
    assert_eq!(got["ok"], true, "{got}");
    assert_eq!(got["token_program"], names::base58(&tok_prog));
    let rows = got["holdings"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["account"], hex_id(1));
    assert_eq!(rows[0]["account_base58"], names::base58(&[1; 32]));
    assert_eq!(rows[0]["definition"], names::base58(&tok_def));
    assert_eq!(rows[0]["definition_hex"], hex_id(0x62));
    assert_eq!(rows[0]["name"], "Acme");
    assert_eq!(rows[0]["balance"], "1000000");
    assert_eq!(rows[0]["balance_display"], "1,000,000 base units of Acme");
    assert_eq!(rows[0]["total_supply"], "5000000");

    // Schedules of that token in list() now show the learned token name, never "LEZ".
    let asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(tok_prog),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    let params = vesting_core::CreateParams::linear([1; 32], [2; 32], tok_def, 1_000, 0, 1_000);
    let schedule = vesting_core::create(params, 0).unwrap().0;
    let s = [0x4eu8; 32];
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    let row = &listed["schedules"][0];
    assert_eq!(row["is_token"], true);
    assert_eq!(row["token_name"], "Acme");
    assert_eq!(row["token_base58"], names::base58(&tok_def));
    assert_eq!(row["total_display"], "1,000 base units of Acme");
    assert_eq!(row["claimable_display"], "400 base units of Acme");
}

#[test]
fn names_wallet_builds_a_token_create_call_matching_the_cli() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let tok_prog = [0x88u8; 32];
    let tok_def = [0x62u8; 32];
    let mut module = names_token_module(rpc.clone(), tok_prog);
    let program = module.effective_network().unwrap().program.unwrap();
    parse(
        module.set_accounts(
            &json!([{
                "account": format!("Public/{}", names::base58(&[1; 32])),
                "account_kind": "public",
                "balance": "5000000",
            }])
            .to_string(),
        ),
    );
    // 1. on-chain config, 2. token definition, 3. creator token holding, 4. clock, 5. empty schedule address.
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_state_answer(
            &tok_prog,
            &names_backend::TokenState::Definition(names_backend::TokenDefinition {
                name: "Acme".into(),
                total_supply: 10_000_000,
                authority: None,
            }),
        ),
    );
    rpc.push_ok(
        "getAccountView",
        token_state_answer(
            &tok_prog,
            &names_backend::TokenState::Holding(names_backend::TokenHolding {
                definition_id: lee_core::account::AccountId::new(tok_def),
                balance: 5_000_000,
            }),
        ),
    );
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));

    let row = json!({
        "creator": hex_id(1),
        "beneficiary": hex_id(2),
        "token": names::base58(&tok_def),
        "total": "1000000",
        "kind": linear(500, 1_500),
        "cancelable": true,
        "transferable": false,
    })
    .to_string();
    let call = parse(module.create_call(&row));
    assert_eq!(call["ok"], true, "{call}");
    let pb = names::base58(&program);
    let tpb = names::base58(&tok_prog);
    let db = names::base58(&tok_def);
    assert_eq!(call["program"], pb);
    assert_eq!(call["programs"], json!([pb, tpb]));
    assert_eq!(call["is_token"], true);
    assert_eq!(call["token"], hex_id(0x62));
    assert_eq!(call["token_base58"], db);
    assert_eq!(call["token_name"], "Acme");
    assert_eq!(call["token_program"], tpb);
    assert_eq!(call["amount"], "1000000");
    assert_eq!(call["amount_display"], "1,000,000 base units of Acme");
    assert_eq!(call["sponsor_deposit"], Value::Null);
    assert_eq!(call["sponsor_per_claim"], Value::Null);

    let bytes = hex::decode(call["instruction_hex"].as_str().unwrap()).unwrap();
    let vesting_program::Instruction::Create { schedules } = borsh::from_slice(&bytes).unwrap()
    else {
        panic!("not a create");
    };
    assert_eq!(schedules.len(), 1);
    let n = &schedules[0];
    assert_eq!(
        n.asset,
        vesting_program::Asset::Token {
            program: lee_core::account::AccountId::new(tok_prog),
            definition: lee_core::account::AccountId::new(tok_def),
        }
    );
    assert_eq!(n.total, 1_000_000);
    assert_eq!(n.sponsor, None);

    let program_id = lee_core::account::AccountId::new(program);
    let creator = lee_core::account::AccountId::new([1; 32]);
    let address = vesting_program::schedule_address(&program_id, &creator, &n.nonce);
    let s = names::base58(address.value());
    let seed = hex::encode(vesting_program::schedule_seed(&creator, &n.nonce).as_ref());
    assert_eq!(call["schedule_address"], s);
    assert_eq!(call["schedule_address_hex"], hex::encode(address.value()));

    // Exact CLI actor order (sdk/src/lez.rs::send_create): creator holding, definition, schedule
    // state, schedule holding, config PDA, clock (root actor (creator, vesting) is prepended by Names Wallet).
    let cfg_b58 = names::base58(&vesting_program::config_address(&program_id).into_value());
    let accounts: Value = serde_json::from_str(call["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([
            { "account": "signer", "program": tpb },
            { "account": db, "program": tpb },
            { "account": s, "seed": seed },
            { "account": s, "seed": seed, "program": tpb },
            cfg_b58,
            names_backend::clock_entry(),
        ])
    );
}

#[test]
fn names_wallet_builds_a_sponsored_token_create_call_matching_the_cli() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let tok_prog = [0x88u8; 32];
    let tok_def = [0x62u8; 32];
    let mut module = names_token_module(rpc.clone(), tok_prog);
    let program = module.effective_network().unwrap().program.unwrap();
    parse(
        module.set_accounts(
            &json!([{
                "account": format!("Public/{}", names::base58(&[1; 32])),
                "account_kind": "public",
                "balance": "20000000",
            }])
            .to_string(),
        ),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_state_answer(
            &tok_prog,
            &names_backend::TokenState::Definition(names_backend::TokenDefinition {
                name: "Acme".into(),
                total_supply: 10_000_000,
                authority: None,
            }),
        ),
    );
    rpc.push_ok(
        "getAccountView",
        token_state_answer(
            &tok_prog,
            &names_backend::TokenState::Holding(names_backend::TokenHolding {
                definition_id: lee_core::account::AccountId::new(tok_def),
                balance: 5_000_000,
            }),
        ),
    );
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));

    let row = json!({
        "creator": hex_id(1),
        "beneficiary": hex_id(2),
        "token": names::base58(&tok_def),
        "total": "1000000",
        "kind": linear(500, 1_500),
        "sponsor_deposit": "12000000",
        "sponsor_per_claim": "6000000",
    })
    .to_string();
    let call = parse(module.create_call(&row));
    assert_eq!(call["ok"], true, "{call}");
    let pb = names::base58(&program);
    let tpb = names::base58(&tok_prog);
    let db = names::base58(&tok_def);
    assert_eq!(call["programs"], json!([pb, tpb]));
    assert_eq!(call["sponsor_deposit"], "12000000");
    assert_eq!(call["sponsor_per_claim"], "6000000");
    assert_eq!(call["sponsor_deposit_display"], "12,000,000 LEZ");
    assert_eq!(call["sponsor_per_claim_display"], "6,000,000 LEZ");
    let summary = call["summary"].as_str().unwrap();
    assert!(
        summary.contains("1,000,000 base units of Acme"),
        "{summary}"
    );
    assert!(summary.contains("12,000,000 LEZ fee float"), "{summary}");

    let bytes = hex::decode(call["instruction_hex"].as_str().unwrap()).unwrap();
    let vesting_program::Instruction::Create { schedules } = borsh::from_slice(&bytes).unwrap()
    else {
        panic!("not a create");
    };
    let n = &schedules[0];
    assert_eq!(
        n.sponsor,
        Some(vesting_program::Sponsor {
            deposit: 12_000_000,
            per_claim: 6_000_000,
        })
    );

    let program_id = lee_core::account::AccountId::new(program);
    let creator = lee_core::account::AccountId::new([1; 32]);
    let address = vesting_program::schedule_address(&program_id, &creator, &n.nonce);
    let s = names::base58(address.value());
    let seed = hex::encode(vesting_program::schedule_seed(&creator, &n.nonce).as_ref());

    // Exact CLI actor order (sdk/src/lez.rs::send_create) with sponsor: creator holding,
    // definition, creator LEZ, schedule state, schedule holding, schedule LEZ float, config PDA, clock.
    let cfg_b58 = names::base58(&vesting_program::config_address(&program_id).into_value());
    let accounts: Value = serde_json::from_str(call["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([
            { "account": "signer", "program": tpb },
            { "account": db, "program": tpb },
            { "account": "signer", "balance": true },
            { "account": s, "seed": seed },
            { "account": s, "seed": seed, "program": tpb },
            { "account": s, "seed": seed, "balance": true },
            cfg_b58,
            names_backend::clock_entry(),
        ])
    );
}

#[test]
fn names_wallet_token_create_call_refusals() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let tok_prog = [0x88u8; 32];
    let tok_def = [0x62u8; 32];
    let other_def = [0x63u8; 32];
    let mut module = names_token_module(rpc.clone(), tok_prog);
    let pub1 = format!("Public/{}", names::base58(&[1; 32]));
    parse(module.set_accounts(
        &json!([{ "account": pub1, "account_kind": "public", "balance": "20000000" }]).to_string(),
    ));
    let base_row = |total: &str, deposit: Option<&str>, per_claim: Option<&str>| {
        let mut row = json!({
            "creator": hex_id(1),
            "beneficiary": hex_id(2),
            "token": names::base58(&tok_def),
            "total": total,
            "kind": linear(500, 1_500),
        });
        if let Some(d) = deposit {
            row["sponsor_deposit"] = json!(d);
        }
        if let Some(p) = per_claim {
            row["sponsor_per_claim"] = json!(p);
        }
        row.to_string()
    };

    let program = module.effective_network().unwrap().program.unwrap();
    let unnamed_def = || {
        token_state_answer(
            &tok_prog,
            &names_backend::TokenState::Definition(names_backend::TokenDefinition {
                name: String::new(),
                total_supply: 10_000,
                authority: None,
            }),
        )
    };

    // 1. No holding at all on the paying account (config read once and cached, then def, then empty holding).
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    rpc.push_ok("getAccountView", unnamed_def());
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    let r = parse(module.create_call(&base_row("1000", None, None)));
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("no holding"), "{r}");

    // 2. Paying account holds a different token definition.
    rpc.push_ok("getAccountView", unnamed_def());
    rpc.push_ok(
        "getAccountView",
        token_state_answer(
            &tok_prog,
            &names_backend::TokenState::Holding(names_backend::TokenHolding {
                definition_id: lee_core::account::AccountId::new(other_def),
                balance: 5_000,
            }),
        ),
    );
    let r = parse(module.create_call(&base_row("1000", None, None)));
    assert_eq!(r["ok"], false, "{r}");
    assert!(
        r["error"].as_str().unwrap().contains("different token"),
        "{r}"
    );

    // 3. Not enough tokens in the paying account's holding (never labelled "LEZ").
    rpc.push_ok("getAccountView", unnamed_def());
    rpc.push_ok(
        "getAccountView",
        token_state_answer(
            &tok_prog,
            &names_backend::TokenState::Holding(names_backend::TokenHolding {
                definition_id: lee_core::account::AccountId::new(tok_def),
                balance: 500,
            }),
        ),
    );
    let r = parse(module.create_call(&base_row("1000", None, None)));
    assert_eq!(r["ok"], false, "{r}");
    let err = r["error"].as_str().unwrap();
    assert!(
        err.contains("1,000 base units") && err.contains("500 base units"),
        "{r}"
    );
    assert!(!err.contains("LEZ"), "{r}");

    // 4. Sponsor without LEZ (shared balance is 0).
    parse(module.set_accounts(
        &json!([{ "account": pub1, "account_kind": "public", "balance": "0" }]).to_string(),
    ));
    let r = parse(module.create_call(&base_row("1000", Some("12000000"), Some("6000000"))));
    assert_eq!(r["ok"], false, "{r}");
    let err = r["error"].as_str().unwrap();
    assert!(
        err.contains("12,000,000 LEZ") && err.contains("0 LEZ"),
        "{r}"
    );

    // 5. Sponsor with too little LEZ (shared balance is 5,000,000 < 12,000,000).
    parse(module.set_accounts(
        &json!([{ "account": pub1, "account_kind": "public", "balance": "5000000" }]).to_string(),
    ));
    let r = parse(module.create_call(&base_row("1000", Some("12000000"), Some("6000000"))));
    assert_eq!(r["ok"], false, "{r}");
    assert!(
        r["error"].as_str().unwrap().contains("5,000,000 LEZ"),
        "{r}"
    );

    // 6. Sponsor without LEZ when shared balance is unknown: falls back to chain native balance.
    parse(module.set_accounts(
        &json!([{ "account": pub1, "account_kind": "public", "balance": Value::Null }]).to_string(),
    ));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    let r = parse(module.create_call(&base_row("1000", Some("12000000"), Some("6000000"))));
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("0 LEZ"), "{r}");

    // 7. Invalid sponsor combinations (zero per_claim, zero deposit, per_claim > deposit).
    for (dep, per) in [
        (Some("12000000"), Some("0")),
        (Some("0"), Some("6000000")),
        (Some("5000000"), Some("6000000")),
    ] {
        let r = parse(module.create_call(&base_row("1000", dep, per)));
        assert_eq!(r["ok"], false, "({dep:?}, {per:?}) -> {r}");
    }

    // 8. No token program configured on the network.
    let net_file = module.dir.join("no-token-net.json");
    std::fs::write(
        &net_file,
        json!({
            "format": "names-network/2",
            "lez": "0.4",
            "name": "NoToken",
            "rpc": "http://127.0.0.1:9",
            "chain_id": "",
            "programs": { "vesting": hex_id(0x99), "token": Value::Null }
        })
        .to_string(),
    )
    .unwrap();
    module.set_chain_client(RpcClient::new(rpc));
    let cfg = parse(
        module.configure(
            &json!({
                "signer": "names",
                "network_file": net_file.display().to_string(),
                "token_program": "",
            })
            .to_string(),
        ),
    );
    assert_eq!(cfg["ok"], true, "{cfg}");
    let r = parse(module.create_call(&base_row("1000", None, None)));
    assert_eq!(r["ok"], false, "{r}");
    assert!(
        r["error"].as_str().unwrap().contains("no token program"),
        "{r}"
    );
}

#[test]
fn names_call_summaries_use_short_schedule_code_not_local_id() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    let mut params = vesting_core::CreateParams::linear([1; 32], [2; 32], [0; 32], 1_000, 0, 1_000);
    params.cancelable = Some(true);
    params.transferable = Some(true);
    let schedule = vesting_core::create(params, 0).unwrap().0;
    let s = [0x4fu8; 32];
    let sb = names::base58(&s);
    let code = short_code(&sb);
    let priv_id = [0x58u8; 32];
    let priv_text = format!("Private/{}", names::base58(&priv_id));
    let state = || schedule_answer(&program, &schedule, vesting_program::Asset::Native);

    rpc.push_ok("getAccountView", state());
    let imported = parse(module.import_schedule(&hex::encode(s)));
    assert_eq!(imported["ok"], true, "{imported}");
    assert_eq!(imported["address_base58"], sb);

    parse(
        module.set_accounts(
            &json!([
                { "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public", "balance": "5000" },
                { "account": format!("Public/{}", names::base58(&[2; 32])), "account_kind": "public", "balance": "5000" },
                { "account": priv_text, "account_kind": "private" },
            ])
            .to_string(),
        ),
    );

    let queue_op = || {
        rpc.push_ok("getAccountView", state());
        rpc.push_ok("getAccountView", state());
        rpc.push_ok("getAccountView", clock_answer(400));
    };

    queue_op();
    let claim = parse(module.claim_call(0));
    assert_eq!(claim["ok"], true, "{claim}");
    assert_eq!(claim["schedule_address_base58"], sb);
    assert_eq!(
        claim["summary"],
        format!("Claim 400 LEZ from Vest schedule {code} to this account")
    );

    queue_op();
    let priv_claim = parse(module.private_claim_call(0, &priv_text));
    assert_eq!(priv_claim["ok"], true, "{priv_claim}");
    assert_eq!(priv_claim["schedule_address_base58"], sb);
    assert_eq!(
        priv_claim["summary"],
        format!("Claim 400 LEZ from Vest schedule {code} to a private account")
    );

    queue_op();
    let cancel = parse(module.cancel_call(0));
    assert_eq!(cancel["ok"], true, "{cancel}");
    assert_eq!(
        cancel["summary"],
        format!("Cancel Vest schedule {code}: 600 LEZ not yet vested goes back to its creator")
    );

    queue_op();
    let irrev = parse(module.irrevocable_call(0));
    assert_eq!(irrev["ok"], true, "{irrev}");
    assert_eq!(
        irrev["summary"],
        format!("Make Vest schedule {code} irrevocable: it can never be cancelled after this")
    );

    queue_op();
    let xfer = parse(module.transfer_call(0, &hex_id(4)));
    assert_eq!(xfer["ok"], true, "{xfer}");
    let to_b58 = names::base58(&[4; 32]);
    assert_eq!(
        xfer["summary"],
        format!("Move Vest schedule {code} to a new beneficiary, {to_b58}")
    );

    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    let created = parse(module.create_call(&create_row("1000", linear(500, 1_500))));
    assert_eq!(created["ok"], true, "{created}");
    let created_code = short_code(created["schedule_address"].as_str().unwrap());
    assert!(
        created["summary"]
            .as_str()
            .unwrap()
            .starts_with(&format!("Create a Vest schedule ({created_code}):")),
        "{created}"
    );
}

#[test]
fn settings_token_program_override_is_refused_on_pinned_profile_and_official_testnet() {
    let _serial = lock();
    let mut module = fresh(0, 0);

    // Built-in profile pins token_program.
    let s = parse(module.settings());
    assert_eq!(s["network"]["token_program_pinned"], true, "{s}");

    // Trying to override token_program on the built-in profile fails closed.
    let rogue = names::base58(&[0x77u8; 32]);
    let bad = parse(module.configure(&json!({ "token_program": rogue }).to_string()));
    assert_eq!(bad["ok"], false, "{bad}");
    assert!(
        bad["error"]
            .as_str()
            .unwrap()
            .contains("cannot override token_program"),
        "{bad}"
    );

    // Targeting the official testnet RPC explicitly still pins token_program.
    let bad_rpc = parse(
        module.configure(
            &json!({
                "rpc": "https://testnet.lez.logos.co",
                "token_program": rogue,
            })
            .to_string(),
        ),
    );
    assert_eq!(bad_rpc["ok"], false, "{bad_rpc}");
    assert!(
        bad_rpc["error"]
            .as_str()
            .unwrap()
            .contains("cannot override token_program"),
        "{bad_rpc}"
    );

    // Overriding RPC to loopback unpins token_program so local devnets can set one.
    let ok_local = parse(
        module.configure(
            &json!({
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "token_program": rogue,
            })
            .to_string(),
        ),
    );
    assert_eq!(ok_local["ok"], true, "{ok_local}");
    assert_eq!(ok_local["network"]["token_program_pinned"], false);
    assert_eq!(ok_local["network"]["token_program"], rogue);
}

#[test]
fn non_canonical_token_and_uninitialized_config_fail_closed_everywhere() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let canonical_tp = [0x88u8; 32];
    let rogue_tp = [0x91u8; 32];
    let def_id = [0x62u8; 32];
    let mut module = names_token_module(rpc.clone(), canonical_tp);
    let program = module.effective_network().unwrap().program.unwrap();
    let pub1 = format!("Public/{}", names::base58(&[1; 32]));
    parse(module.set_accounts(
        &json!([{ "account": pub1, "account_kind": "public", "balance": "20000000" }]).to_string(),
    ));

    let canonical_asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(canonical_tp),
        definition: lee_core::account::AccountId::new(def_id),
    };
    let rogue_asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(rogue_tp),
        definition: lee_core::account::AccountId::new(def_id),
    };
    let tok_sched = vesting_core::create(
        vesting_core::CreateParams::linear([1; 32], [2; 32], def_id, 1_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;

    // 1. Uninitialized config PDA (C, V): import_schedule, token_holdings, and create_call fail closed.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &tok_sched, canonical_asset),
    );
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } })); // empty (C, V)
    let imp_uninit = parse(module.import_schedule(&hex_id(0x51)));
    assert_eq!(imp_uninit["ok"], false, "{imp_uninit}");
    assert!(
        imp_uninit["error"]
            .as_str()
            .unwrap()
            .contains("network's token program"),
        "{imp_uninit}"
    );

    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } })); // empty (C, V)
    let hold_uninit = parse(module.token_holdings());
    assert_eq!(hold_uninit["ok"], false, "{hold_uninit}");
    assert!(
        hold_uninit["error"]
            .as_str()
            .unwrap()
            .contains("network's token program"),
        "{hold_uninit}"
    );

    // Native schedule still imports and lists cleanly while config is uninitialized.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &linear_schedule(), vesting_program::Asset::Native),
    );
    assert_eq!(parse(module.import_schedule(&hex_id(0x52)))["ok"], true);

    // 2. Initialized config PDA (C, V) with canonical_tp:
    // Importing a schedule with rogue_tp fails with the exact plain message.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &tok_sched, rogue_asset),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &canonical_tp));
    let imp_rogue = parse(module.import_schedule(&hex_id(0x53)));
    assert_eq!(imp_rogue["ok"], false, "{imp_rogue}");
    assert_eq!(
        imp_rogue["error"],
        "Vest only accepts tokens made with the network's token program."
    );

    // 3. Custom token from another program in create_call returns the exact refusal text.
    // (Config is now cached; token_definition_of under canonical_tp returns empty.)
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    let bad_custom = parse(
        module.create_call(
            &json!({
                "creator": hex_id(1),
                "beneficiary": hex_id(2),
                "token": names::base58(&[0x77u8; 32]),
                "total": "1000",
                "kind": linear(500, 1_500),
            })
            .to_string(),
        ),
    );
    assert_eq!(bad_custom["ok"], false, "{bad_custom}");
    assert_eq!(
        bad_custom["error"],
        "Vest only accepts tokens made with the network's token program."
    );

    // 4. list() hides any already-mapped rogue token schedule and explains why (never a silent drop).
    // Seed a rogue schedule directly into the local id map, as could exist before upgrade.
    let net = module.effective_network().unwrap();
    let map_path = module.id_map_path("names", &net, &program);
    let mut map: Value = serde_json::from_slice(&std::fs::read(&map_path).unwrap()).unwrap();
    map["ids"]["9"] = json!(hex_id(0x54));
    std::fs::write(&map_path, serde_json::to_vec(&map).unwrap()).unwrap();
    // Reopen backend so it loads the updated id map.
    let mut reopened = Module::new(&module.dir);
    reopened.set_chain_client(RpcClient::new(rpc.clone()));
    parse(reopened.set_accounts(
        &json!([{ "account": pub1, "account_kind": "public", "balance": "20000000" }]).to_string(),
    ));
    rpc.push_ok("getAccountView", clock_answer(500));
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &linear_schedule(), vesting_program::Asset::Native),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &tok_sched, rogue_asset),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &canonical_tp));
    let listed = parse(reopened.list());
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["schedules"].as_array().unwrap().len(), 1);
    let hidden = listed["hidden"].as_array().unwrap();
    assert_eq!(hidden.len(), 1, "{listed}");
    assert_eq!(hidden[0]["id"], 9);
    assert_eq!(hidden[0]["address_base58"], names::base58(&[0x54u8; 32]));
    assert_eq!(
        hidden[0]["reason"],
        "Vest only accepts tokens made with the network's token program."
    );
}

// ── Public token claims and token schedule management through Names Wallet 0.21 ──────────

/// A token definition's state, as the canonical token program keeps it.
fn token_definition_answer(token_program: &[u8; 32], name: &str) -> Value {
    token_state_answer(
        token_program,
        &names_backend::TokenState::Definition(names_backend::TokenDefinition {
            name: name.to_string(),
            total_supply: 50_000_000,
            authority: None,
        }),
    )
}

/// A holding of `definition`, as the canonical token program keeps it.
fn token_holding_answer(token_program: &[u8; 32], definition: [u8; 32], balance: u128) -> Value {
    token_state_answer(
        token_program,
        &names_backend::TokenState::Holding(names_backend::TokenHolding {
            definition_id: lee_core::account::AccountId::new(definition),
            balance,
        }),
    )
}

/// 0.9.1 (Names Wallet 0.21, `call_reaches_tokens`): the public token claim reaches the accounts
/// the CLI's claim does (`sdk/src/lez.rs` `send_op`), in its order: the schedule's data, its
/// token holding, the vesting config, the claimer's own token holding; with a claim fee float,
/// the schedule's LEZ and the creator's.
#[test]
fn names_wallet_builds_a_public_token_claim_call_matching_the_cli() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let tok_prog = [0x61u8; 32];
    let tok_def = [0x62u8; 32];
    let mut module = names_token_module(rpc.clone(), tok_prog);
    let program = module.effective_network().unwrap().program.unwrap();
    let asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(tok_prog),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    let params = vesting_core::CreateParams::linear([1; 32], [2; 32], tok_def, 1_000, 0, 1_000);
    let schedule = vesting_core::create(params, 0).unwrap().0;
    let s = [0x4au8; 32];
    parse(module.set_accounts(
        &json!([{ "account": format!("Public/{}", names::base58(&[2; 32])), "account_kind": "public", "balance": "10000000" }]).to_string(),
    ));
    // Import (the schedule, the config), the claim (the schedule twice, the clock, the
    // claimer's holding), then the token's name.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &schedule, asset),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 5),
    );
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "VESTTEST"),
    );
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);
    let call = parse(module.claim_call(0));
    assert_eq!(call["ok"], true, "{call}");
    assert_eq!(
        (call["is_token"].as_bool(), call["needs_holding"].as_bool()),
        (Some(true), None)
    );
    assert_eq!(call["program"], names::base58(&program));
    assert_eq!(call["amount"], "400");
    assert_eq!(call["amount_display"], "400 base units of VESTTEST");
    assert!(
        call["summary"]
            .as_str()
            .unwrap()
            .contains("Claim 400 base units of VESTTEST from Vest schedule"),
        "{call}"
    );
    let expected = vesting_program::Instruction::ClaimAsOf {
        schedule: lee_core::account::AccountId::new(s),
        to: lee_core::account::AccountId::new([2; 32]),
        to_private: false,
        as_of: 400,
    };
    assert_eq!(
        call["instruction_hex"],
        hex::encode(borsh::to_vec(&expected).unwrap())
    );
    let sb = names::base58(&s);
    let tpb = names::base58(&tok_prog);
    let cfg_b58 = names::base58(
        &vesting_program::config_address(&lee_core::account::AccountId::new(program)).into_value(),
    );
    let accounts: Value = serde_json::from_str(call["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([sb, { "account": sb, "program": tpb }, cfg_b58, { "account": "signer", "program": tpb }])
    );

    // A sponsored schedule: the float's LEZ, and the creator's LEZ, which takes back what is left.
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer_sponsored(&program, &schedule, asset, 10_000_000, 3_000_000),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 5),
    );
    let sponsored = parse(module.claim_call(0));
    assert_eq!(sponsored["ok"], true, "{sponsored}");
    let accounts: Value =
        serde_json::from_str(sponsored["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([
            sb,
            { "account": sb, "program": tpb },
            cfg_b58,
            { "account": "signer", "program": tpb },
            { "account": sb, "balance": true },
            { "account": names::base58(&[1; 32]), "balance": true },
        ])
    );

    // No holding of the token yet: offers one-approval ATA Create for the fixed receive address.
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &schedule, asset),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } })); // beneficiary empty
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } })); // fixed ATA empty
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );
    let first = parse(module.claim_call(0));
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["needs_holding"], true);
    assert_eq!(first["needs_ata"], true);
    assert!(
        first.get("instruction_hex").is_none(),
        "no claim is offered before the fixed account exists: {first}"
    );
    let ata_prog = module.effective_network().unwrap().ata_program.unwrap();
    let (expected_ata, expected_seed) =
        vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, [2; 32], tok_def);
    assert_eq!(first["ata_account"], names::base58(&expected_ata));
    assert_eq!(first["setup"]["program"], names::base58(&ata_prog));
    assert_eq!(
        first["setup"]["accounts_json"],
        json!([
            {
                "account": names::base58(&expected_ata),
                "seed": hex::encode(expected_seed),
                "program": tpb,
            },
            {
                "account": names::base58(&tok_def),
                "program": tpb,
            },
        ])
        .to_string()
    );
    assert_eq!(
        first["setup"]["instruction_hex"],
        hex::encode(vesting_sdk::lez::encode_ata_create(
            tok_prog, [2; 32], tok_def
        ))
    );
    assert!(
        first["setup"]["summary"]
            .as_str()
            .unwrap()
            .starts_with("Set up your VESTTEST account"),
        "{first}"
    );

    // Once the fixed ATA exists on chain (safe resume), claim_call goes straight to ClaimAsOf paying the ATA.
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &schedule, asset),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } })); // beneficiary empty
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 0),
    ); // fixed ATA exists!
    let resumed = parse(module.claim_call(0));
    assert_eq!(resumed["ok"], true, "{resumed}");
    assert!(resumed.get("needs_holding").is_none(), "{resumed}");
    assert_eq!(
        resumed["to"],
        format!("Public/{}", names::base58(&expected_ata))
    );
    let resumed_accts: Value =
        serde_json::from_str(resumed["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        resumed_accts,
        json!([
            sb,
            { "account": sb, "program": tpb },
            cfg_b58,
            { "account": names::base58(&expected_ata), "program": tpb },
        ])
    );
}

/// 0.9.3: a public claim paid to another shared public account (`claim_call_to`). The beneficiary
/// still signs; the program's `to` and the destination's entry are the other account's. A native
/// schedule reaches that account's LEZ; an account Vest wasn't given is refused before any read.
#[test]
fn names_wallet_claims_to_another_shared_account() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    let schedule = linear_schedule();
    let s = [0x48u8; 32];
    for _ in 0..3 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &schedule, vesting_program::Asset::Native),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(500));
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);
    parse(module.set_accounts(
        &json!([
            { "account": format!("Public/{}", names::base58(&[2; 32])), "account_kind": "public" },
            { "account": format!("Public/{}", names::base58(&[3; 32])), "account_kind": "public" },
        ])
        .to_string(),
    ));
    let other = names::base58(&[3; 32]);
    let call = parse(module.claim_call_to(0, &format!("Public/{other}")));
    assert_eq!(call["ok"], true, "{call}");
    assert_eq!(call["caller_hex"], hex::encode([2u8; 32]));
    assert_eq!(call["to"], format!("Public/{other}"));
    let expected = vesting_program::Instruction::ClaimAsOf {
        schedule: lee_core::account::AccountId::new(s),
        to: lee_core::account::AccountId::new([3; 32]),
        to_private: false,
        as_of: 500,
    };
    assert_eq!(
        call["instruction_hex"],
        hex::encode(borsh::to_vec(&expected).unwrap())
    );
    let sb = names::base58(&s);
    let accounts: Value = serde_json::from_str(call["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([sb, { "account": sb, "balance": true }, { "account": other, "balance": true }])
    );
    assert!(
        call["summary"]
            .as_str()
            .unwrap()
            .contains("to your account"),
        "{call}"
    );

    // Schedule read needed when ATA is configured so the module can confirm the address is neither
    // a shared public account nor the beneficiary's own fixed token account.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let unshared = parse(module.claim_call_to(0, &names::base58(&[4; 32])));
    assert_eq!(unshared["ok"], false, "{unshared}");
    assert!(
        unshared["error"]
            .as_str()
            .unwrap()
            .contains("hasn't been shared with Vest"),
        "{unshared}"
    );
}

/// The holding set-up is `token_core::Message::InitializeHolding { definition }` (the vendored
/// canonical token program's variant 1), as the CLI's `token-init` sends it.
#[test]
fn the_holding_set_up_is_the_token_program_s_initialize_holding() {
    let definition = [0x62u8; 32];
    let message = names_backend::initialize_holding_message(&definition);
    assert_eq!(message.len(), 33);
    assert_eq!(message[0], names_backend::INITIALIZE_HOLDING_TAG);
    assert_eq!(&message[1..], &definition[..]);
    let call = names_backend::holding_setup_call(&[0x61; 32], &definition);
    assert_eq!(call["program"], names::base58(&[0x61; 32]));
    assert_eq!(
        call["accounts_json"],
        json!([names::base58(&definition)]).to_string()
    );
    assert_eq!(call["instruction_hex"], hex::encode(&message));
}

/// 0.9.1: a token schedule is cancelled and managed through Names Wallet 0.21 with the CLI's
/// accounts (`send_op`): the schedule's token holding in place of its LEZ, and for a cancel the
/// vesting config and the creator's holding (the refund), then the clock.
#[test]
fn names_wallet_cancels_and_manages_a_token_schedule_like_the_cli() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let tok_prog = [0x61u8; 32];
    let tok_def = [0x62u8; 32];
    let mut module = names_token_module(rpc.clone(), tok_prog);
    let program = module.effective_network().unwrap().program.unwrap();
    let asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(tok_prog),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    let params = vesting_core::CreateParams::linear([1; 32], [2; 32], tok_def, 1_000, 0, 1_000);
    let schedule = vesting_core::create(params, 0).unwrap().0;
    let s = [0x4bu8; 32];
    let sb = names::base58(&s);
    let tpb = names::base58(&tok_prog);
    let cfg_b58 = names::base58(
        &vesting_program::config_address(&lee_core::account::AccountId::new(program)).into_value(),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    assert_eq!(parse(module.import_schedule(&hex::encode(s)))["ok"], true);
    // The cancel authority (the creator, account 1) signs: the refund goes to its own holding.
    parse(module.set_accounts(&json!([{ "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public" }]).to_string()));
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &schedule, asset),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    let cancel = parse(module.cancel_call(0));
    assert_eq!(cancel["ok"], true, "{cancel}");
    assert_eq!(cancel["amount"], "600");
    let accounts: Value = serde_json::from_str(cancel["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([sb, { "account": sb, "program": tpb }, cfg_b58, { "account": "signer", "program": tpb }, names_backend::clock_entry()])
    );
    // Sponsored: the float's LEZ goes back to the creator too.
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer_sponsored(&program, &schedule, asset, 10_000_000, 3_000_000),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    let cancel = parse(module.cancel_call(0));
    assert_eq!(cancel["ok"], true, "{cancel}");
    let accounts: Value = serde_json::from_str(cancel["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([
            sb,
            { "account": sb, "program": tpb },
            cfg_b58,
            { "account": "signer", "program": tpb },
            { "account": sb, "balance": true },
            { "account": "signer", "balance": true },
            names_backend::clock_entry(),
        ])
    );
    // Irrevocable: the schedule's data and holding, and the clock.
    for _ in 0..2 {
        rpc.push_ok(
            "getAccountView",
            schedule_answer(&program, &schedule, asset),
        );
    }
    rpc.push_ok("getAccountView", clock_answer(400));
    let irrevocable = parse(module.irrevocable_call(0));
    assert_eq!(irrevocable["ok"], true, "{irrevocable}");
    let accounts: Value =
        serde_json::from_str(irrevocable["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([sb, { "account": sb, "program": tpb }, names_backend::clock_entry()])
    );
}

/// Round 5 (R5-5): a typed token address is checked with one light read under the network's
/// canonical token program; anything else gets the plain canonical-token refusal.
#[test]
fn check_token_accepts_only_the_canonical_program_s_definitions() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let tok_prog = [0x61u8; 32];
    let tok_def = [0x62u8; 32];
    let mut module = names_token_module(rpc.clone(), tok_prog);
    let program = module.effective_network().unwrap().program.unwrap();
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "VESTTEST"),
    );
    let good = parse(module.check_token(&names::base58(&tok_def)));
    assert_eq!(good["ok"], true, "{good}");
    assert_eq!(
        (good["definition"].as_str(), good["name"].as_str()),
        (Some(names::base58(&tok_def).as_str()), Some("VESTTEST"))
    );
    // A holding (or nothing) at that address is not a token of the canonical program.
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 5),
    );
    let refused = parse(module.check_token(&hex::encode([0x63u8; 32])));
    assert_eq!(refused["ok"], false);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("Vest only accepts tokens made with the network's token program"),
        "{refused}"
    );
    let typo = parse(module.check_token("not an address"));
    assert!(
        typo["error"]
            .as_str()
            .unwrap()
            .contains("definition address"),
        "{typo}"
    );
}

// ── Two deployments: the network's own Vest program and an earlier one ───────────────

/// A module signing with Names Wallet on a scripted chain whose network file names Vest
/// `0x99…` (token program `0x55…`) and an earlier deployment `0x66…` on its own token program
/// `0x61…` (`programs.vesting_legacy`), as the testnet profile names Ag79c/FWX7CE and
/// H4BEP7/DtFUN7.
fn two_deployments_module(rpc: Arc<MockRpc>) -> Module {
    let mut module = fresh(0, 0);
    module.set_chain_client(RpcClient::new(rpc.clone()));
    module.set_earlier_chain_client(RpcClient::new(rpc));
    let file = module.dir.join("two.json");
    std::fs::write(
        &file,
        json!({
            "format": "names-network/2", "lez": "0.4", "name": "Two deployments",
            "rpc": "http://127.0.0.1:9", "chain_id": "",
            "programs": {
                "vesting": { "id": hex_id(0x99) },
                "token": hex_id(0x55),
                "vesting_legacy": [{ "id": hex_id(0x66), "token": hex_id(0x61) }],
            }
        })
        .to_string(),
    )
    .unwrap();
    let answer = parse(module.configure(
        &json!({ "signer": "names", "network_file": file.display().to_string() }).to_string(),
    ));
    assert_eq!(answer["ok"], true, "{answer}");
    module
}

#[test]
fn an_earlier_deployment_is_listed_claimed_and_cancelled_with_its_own_program_and_token() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = two_deployments_module(rpc.clone());
    let (own, old) = ([0x99u8; 32], [0x66u8; 32]);
    let (own_token, old_token) = ([0x55u8; 32], [0x61u8; 32]);
    let tok_def = [0x62u8; 32];
    let settings = parse(module.settings());
    assert_eq!(settings["network"]["program"], names::base58(&own));
    assert_eq!(
        settings["network"]["token_program"],
        names::base58(&own_token)
    );
    assert_eq!(
        settings["network"]["earlier"],
        json!([{ "program": names::base58(&old), "token_program": names::base58(&old_token), "floor_block": Value::Null }])
    );

    // A token schedule of the earlier deployment, on its own token program.
    let asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(old_token),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    let params = vesting_core::CreateParams::linear([1; 32], [2; 32], tok_def, 1_000, 0, 1_000);
    let schedule = vesting_core::create(params, 0).unwrap().0;
    let s = [0x4cu8; 32];
    let sb = names::base58(&s);
    let earlier_answer = || schedule_answer(&old, &schedule, asset);
    parse(module.set_accounts(&json!([
        { "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public" },
        { "account": format!("Public/{}", names::base58(&[2; 32])), "account_kind": "public", "balance": "10000000" },
    ]).to_string()));

    // "Add a schedule by code": the network's own program has nothing there, the earlier one
    // has it (its config pins its own token program, 0x61…, which is the one it checks).
    rpc.push_ok("getAccountView", earlier_answer());
    rpc.push_ok("getAccountView", earlier_answer());
    rpc.push_ok("getAccountView", config_answer(&old, &old_token));
    let imported = parse(module.import_schedule(&sb));
    assert_eq!(imported["ok"], true, "{imported}");
    let id = imported["id"].as_u64().unwrap();
    assert_eq!(id, EARLIER_ID_BASE);
    assert_eq!(imported["number"], 0);
    assert_eq!(imported["earlier"], true);
    assert_eq!(imported["program"], names::base58(&old));
    let viewed: Vec<String> = rpc
        .calls()
        .iter()
        .filter(|c| c.method == "getAccountView")
        .map(|c| {
            c.params[0]["program_account_id"]
                .as_str()
                .unwrap_or("")
                .to_string()
        })
        .collect();
    assert_eq!(
        viewed,
        vec![
            names::base58(&own),
            names::base58(&old),
            names::base58(&old)
        ]
    );

    // list(): the clock, then the earlier deployment's schedule and its token's name, read
    // under its own token program. The row says where it lives.
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok("getAccountView", earlier_answer());
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&old_token, "VESTTEST"),
    );
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    let row = &listed["schedules"][0];
    assert_eq!(row["id"], EARLIER_ID_BASE, "{listed}");
    assert_eq!(row["number"], 0);
    assert_eq!(row["earlier"], true);
    assert_eq!(row["program"], names::base58(&old));
    assert_eq!(row["token_program"], names::base58(&old_token));
    assert_eq!(row["token_name"], "VESTTEST");
    assert_eq!(row["address_base58"], sb);
    assert_eq!(row["mine"]["beneficiary"], true);
    assert_eq!(listed["schedules"].as_array().unwrap().len(), 1);

    // Claim: built for the earlier program, reaching its own token program's holdings.
    rpc.push_ok("getAccountView", earlier_answer());
    rpc.push_ok("getAccountView", earlier_answer());
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&old_token, tok_def, 5),
    );
    let claim = parse(module.claim_call(id));
    assert_eq!(claim["ok"], true, "{claim}");
    assert_eq!(claim["program"], names::base58(&old));
    assert_eq!(claim["token_program"], names::base58(&old_token));
    assert_eq!(claim["amount"], "400");
    assert_eq!(claim["amount_display"], "400 base units of VESTTEST");
    let tpb = names::base58(&old_token);
    let cfg_b58 = names::base58(
        &vesting_program::config_address(&lee_core::account::AccountId::new(old)).into_value(),
    );
    let accounts: Value = serde_json::from_str(claim["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(
        accounts,
        json!([sb, { "account": sb, "program": tpb }, cfg_b58, { "account": "signer", "program": tpb }])
    );

    // Cancel: the earlier program too; the unvested 600 goes back to the creator's holding.
    rpc.push_ok("getAccountView", earlier_answer());
    rpc.push_ok("getAccountView", earlier_answer());
    rpc.push_ok("getAccountView", clock_answer(400));
    let cancel = parse(module.cancel_call(id));
    assert_eq!(cancel["ok"], true, "{cancel}");
    assert_eq!(cancel["program"], names::base58(&old));
    assert_eq!(cancel["amount"], "600");
    let accounts: Value = serde_json::from_str(cancel["accounts_json"].as_str().unwrap()).unwrap();
    assert_eq!(accounts[1], json!({ "account": sb, "program": tpb }));

    // The same local number in the network's own program is another schedule (none here).
    let own_zero = parse(module.claim_call(0));
    assert_eq!(own_zero["ok"], false, "{own_zero}");
    // An id for an earlier deployment the network doesn't list is refused in words.
    let unknown = parse(module.cancel_call(2 * EARLIER_ID_BASE));
    assert_eq!(unknown["ok"], false);
    assert!(
        unknown["error"]
            .as_str()
            .unwrap()
            .contains("earlier Vest deployment"),
        "{unknown}"
    );

    // A new schedule goes to the network's own program, never the earlier one.
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    let created = parse(module.create_call(&create_row("1000", linear(500, 1_500))));
    assert_eq!(created["ok"], true, "{created}");
    assert_eq!(created["program"], names::base58(&own));
    assert_eq!(created["programs"], json!([names::base58(&own)]));
}

#[test]
fn settings_pointing_at_an_earlier_deployment_refuse_new_schedules() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = two_deployments_module(rpc.clone());
    let answer = parse(module.configure(&json!({ "program": hex_id(0x66) }).to_string()));
    assert_eq!(answer["ok"], true, "{answer}");
    // Its own token program, pinned, and the program new schedules go to.
    assert_eq!(answer["network"]["program"], names::base58(&[0x66; 32]));
    assert_eq!(
        answer["network"]["token_program"],
        names::base58(&[0x61; 32])
    );
    assert_eq!(answer["network"]["token_program_pinned"], true);
    assert_eq!(
        answer["network"]["earlier_than"],
        names::base58(&[0x99; 32])
    );
    parse(module.set_accounts(&json!([{ "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public" }]).to_string()));
    let refused = parse(module.create_call(&create_row("1000", linear(500, 1_500))));
    assert_eq!(refused["ok"], false);
    let error = refused["error"].as_str().unwrap();
    assert!(error.contains("earlier Vest deployment"), "{error}");
    assert!(error.contains(&names::base58(&[0x99; 32])), "{error}");
    // Nothing was read for it.
    assert_eq!(rpc.calls().len(), 0);
}

#[test]
fn the_json_ledger_has_one_deployment_even_with_the_built_in_earlier_one() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    // The built-in profile lists the first testnet deployment as an earlier one...
    let settings = parse(module.settings());
    assert_eq!(
        settings["network"]["earlier"][0]["program"],
        "H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN"
    );
    assert_eq!(
        settings["network"]["earlier"][0]["token_program"],
        "DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD"
    );
    // ... but the JSON test ledger has one deployment: its list is its own schedules only.
    let created = parse(module.create(&create_row("1000", linear(0, 1_000))));
    assert_eq!(created["ok"], true, "{created}");
    let listed = parse(module.list());
    assert_eq!(listed["schedules"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["schedules"][0]["id"], 0);
    assert_eq!(listed["schedules"][0]["earlier"], false);
    // An earlier deployment's id is refused there.
    let refused = parse(module.cancel(EARLIER_ID_BASE));
    assert_eq!(refused["ok"], false, "{refused}");
}

/// Journey round vt1, item 1: an earlier schedule's claim lands in a holding of that
/// deployment's own token program, so `token_holdings` also reads each earlier deployment's
/// holdings under its own token program. The network's own `holdings` stay its program's only.
#[test]
fn token_holdings_also_reads_each_earlier_deployment_s_own_token_program() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = two_deployments_module(rpc.clone());
    let (own, old) = ([0x99u8; 32], [0x66u8; 32]);
    let (own_token, old_token) = ([0x55u8; 32], [0x61u8; 32]);
    let tok_def = [0x62u8; 32];
    parse(module.set_accounts(&json!([
        { "account": format!("Public/{}", names::base58(&[1; 32])), "account_kind": "public" },
        { "account": format!("Public/{}", names::base58(&[2; 32])), "account_kind": "public" },
    ]).to_string()));
    let empty = || json!({ "data": { "actor_states": {} } });
    // The network's own token program: its config, then neither account holds anything there.
    rpc.push_ok("getAccountView", config_answer(&own, &own_token));
    rpc.push_ok("getAccountView", empty());
    rpc.push_ok("getAccountView", empty());
    // The earlier deployment: its config pins its own token program; account 1 holds VESTTEST
    // there, account 2 nothing, then VESTTEST's definition is read.
    rpc.push_ok("getAccountView", config_answer(&old, &old_token));
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&old_token, tok_def, 1_000),
    );
    rpc.push_ok("getAccountView", empty());
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&old_token, "VESTTEST"),
    );

    let got = parse(module.token_holdings());
    assert_eq!(got["ok"], true, "{got}");
    assert_eq!(got["token_program"], names::base58(&own_token));
    assert_eq!(got["holdings"], json!([]), "{got}");
    let earlier = got["earlier"].as_array().expect("an earlier entry");
    assert_eq!(earlier.len(), 1, "{got}");
    assert_eq!(earlier[0]["program"], names::base58(&old));
    assert_eq!(earlier[0]["token_program"], names::base58(&old_token));
    let rows = earlier[0]["holdings"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{got}");
    assert_eq!(rows[0]["account"], hex_id(1));
    assert_eq!(rows[0]["definition"], names::base58(&tok_def));
    assert_eq!(rows[0]["name"], "VESTTEST");
    assert_eq!(rows[0]["balance"], "1000");
    // Each read went to the right program: the configs to the Vest programs, the holdings
    // and the definition to their own token programs.
    let viewed: Vec<String> = rpc
        .calls()
        .iter()
        .filter(|c| c.method == "getAccountView")
        .map(|c| {
            c.params[0]["program_account_id"]
                .as_str()
                .unwrap_or("")
                .to_string()
        })
        .collect();
    let b = |p: &[u8; 32]| names::base58(p);
    assert_eq!(
        viewed,
        vec![
            b(&own),
            b(&own_token),
            b(&own_token),
            b(&old),
            b(&old_token),
            b(&old_token),
            b(&old_token),
        ]
    );

    // An earlier read that fails is that entry's error; the network's own holdings still come.
    rpc.push_ok("getAccountView", empty());
    rpc.push_ok("getAccountView", empty());
    rpc.push(
        "getAccountView",
        Err(vesting_sdk::names::RpcError::Transport(
            "connection refused".into(),
        )),
    );
    let partly = parse(module.token_holdings());
    assert_eq!(partly["ok"], true, "{partly}");
    assert_eq!(partly["holdings"], json!([]));
    assert_eq!(partly["earlier"][0]["holdings"], Value::Null, "{partly}");
    assert!(partly["earlier"][0]["error"].is_string(), "{partly}");
}

/// Journey round vt1, item 5: a typed token of the earlier token program is refused in words
/// that name both token programs, with the fields the app shows.
#[test]
fn check_token_names_the_earlier_token_program_for_an_earlier_token() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = two_deployments_module(rpc.clone());
    let (own, own_token, old_token) = ([0x99u8; 32], [0x55u8; 32], [0x61u8; 32]);
    let tok_def = [0x62u8; 32];
    rpc.push_ok("getAccountView", config_answer(&own, &own_token));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&old_token, "VESTTEST"),
    );
    let refused = parse(module.check_token(&names::base58(&tok_def)));
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["definition"], names::base58(&tok_def));
    assert_eq!(refused["name"], "VESTTEST");
    assert_eq!(refused["earlier_token_program"], names::base58(&old_token));
    assert_eq!(refused["token_program"], names::base58(&own_token));
    let error = refused["error"].as_str().unwrap();
    assert!(
        error.starts_with("VESTTEST is a token of the earlier token program ("),
        "{error}"
    );
    assert!(
        error.ends_with("choose a token made there, or pay in LEZ."),
        "{error}"
    );

    // Neither program's token: the plain refusal (the config is cached by now).
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    let plain = parse(module.check_token(&hex::encode([0x63u8; 32])));
    assert_eq!(plain["ok"], false);
    assert!(
        plain["error"]
            .as_str()
            .unwrap()
            .contains("Vest only accepts tokens made with the network's token program"),
        "{plain}"
    );
    assert!(plain.get("earlier_token_program").is_none(), "{plain}");
}

#[test]
fn wallet_mode_check_token_and_token_holdings_read_via_rpc() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = fresh(500, 0);
    let own = [0x99u8; 32];
    let tok_prog = [0x55u8; 32];
    let tok_def = [0x62u8; 32];
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "program": hex::encode(own),
                "token_program": hex::encode(tok_prog),
                "accounts": [
                    { "id": hex_id(1), "private": false, "balance": "5000000" },
                    { "id": hex_id(2), "private": false, "balance": "10000" },
                ],
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    assert_eq!(configured["signer"], "wallet");

    // check_token succeeds for a canonical token in wallet-folder mode.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok("getAccountView", token_definition_answer(&tok_prog, "GOLD"));
    let good = parse(module.check_token(&names::base58(&tok_def)));
    assert_eq!(good["ok"], true, "{good}");
    assert_eq!(good["name"], "GOLD");
    assert_eq!(good["definition"], names::base58(&tok_def));

    // token_holdings reads both public accounts (1 and 2) in wallet-folder mode (batched first,
    // then token definition lookup).
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 750),
    );
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } }));
    rpc.push_ok("getAccountView", token_definition_answer(&tok_prog, "GOLD"));
    let holdings = parse(module.token_holdings());
    assert_eq!(holdings["ok"], true, "{holdings}");
    assert_eq!(holdings["token_program"], names::base58(&tok_prog));
    assert_eq!(holdings["holdings"].as_array().unwrap().len(), 1);
    assert_eq!(holdings["holdings"][0]["name"], "GOLD");
    assert_eq!(holdings["holdings"][0]["balance"], "750");
}

#[test]
fn close_wallet_and_switch_to_names_drop_password_and_wallet() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    let opened = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "wallet_dir": "/tmp/vest-test-wallet",
                "password": "pw",
            })
            .to_string(),
        ),
    );
    assert_eq!(opened["ok"], true, "{opened}");
    assert_eq!(opened["has_password"], true);
    assert_eq!(opened["wallet_open"], true);
    let saved = std::fs::read_to_string(module.dir.join("settings.json")).unwrap();
    assert!(!saved.contains("\"pw\""));

    // close_wallet drops the password, wallet_dir, and opened wallet.
    let closed = parse(module.close_wallet());
    assert_eq!(closed["ok"], true, "{closed}");
    assert_eq!(closed["has_password"], false);
    assert_eq!(closed["wallet_open"], false);
    assert_eq!(closed["wallet_locked"], false);
    assert_eq!(closed["signer"], "names");
    assert_eq!(closed["settings"]["wallet_dir"], "");

    // Switching back to Names via configure also drops the password.
    let again = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "wallet_dir": "/tmp/vest-test-wallet",
                "password": "pw",
            })
            .to_string(),
        ),
    );
    assert_eq!(again["has_password"], true);
    let switched = parse(
        module.configure(
            &json!({
                "signer": "names",
            })
            .to_string(),
        ),
    );
    assert_eq!(switched["has_password"], false, "{switched}");
    assert_eq!(switched["wallet_open"], false);
    assert_eq!(switched["signer"], "names");
}

#[test]
fn wallet_error_classification_and_home_expansion() {
    let _serial = lock();
    assert_eq!(expand_home("/abs/path"), PathBuf::from("/abs/path"));
    if let Ok(home) = std::env::var("HOME") {
        assert_eq!(
            expand_home("~/.lee/wallet"),
            PathBuf::from(&home).join(".lee/wallet")
        );
        assert_eq!(expand_home("~"), PathBuf::from(&home));
    }

    let locked = classify_wallet_error("the wallet is encrypted: give its password", None);
    assert_eq!(
        locked,
        "This wallet folder is locked. Enter its password to open it."
    );

    let wrong = classify_wallet_error("AEAD decrypt failed for pw", Some("pw"));
    assert_eq!(wrong, "Wrong password for this wallet folder.");
    assert!(!wrong.contains("pw"));

    // Loose substrings like "mac" (macbook.local), "authentication", or "no such file"
    // must never be rewritten into password or missing-folder errors.
    let mac_rpc = "could not reach http://macbook.local:8080: connection refused";
    assert_eq!(classify_wallet_error(mac_rpc, None), mac_rpc);
    let auth_rpc = "authentication required on http://macbook.local:8080: no such file";
    assert_eq!(classify_wallet_error(auth_rpc, None), auth_rpc);

    // The decrypt step itself decides "wrong password" for an encrypted wallet.
    assert_eq!(
        classify_wallet_decrypt_error("unexpected storage error", Some("pw"), true),
        "Wrong password for this wallet folder."
    );
    assert_eq!(
        classify_wallet_decrypt_error(mac_rpc, Some("pw"), true),
        mac_rpc
    );
}

#[test]
fn names_mode_configure_error_is_unchanged() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    let mac_err = parse(
        module.configure(
            &json!({
                "signer": "names",
                "rpc": "http://macbook.local:8080",
                "chain_id": "",
                "zone_id": "",
            })
            .to_string(),
        ),
    );
    let expected =
        "http://macbook.local:8080 is not a local RPC: give its chain id or zone id (or a network file)";
    assert_eq!(mac_err["ok"], false, "{mac_err}");
    assert_eq!(mac_err["status"], expected, "{mac_err}");
    assert_eq!(
        mac_err["error"],
        format!("Saved, but not connected: {expected}"),
        "{mac_err}"
    );

    let missing_net = parse(
        module.configure(
            &json!({
                "signer": "names",
                "network_file": "/nonexistent/macbook-net.json",
            })
            .to_string(),
        ),
    );
    assert_eq!(missing_net["ok"], false, "{missing_net}");
    let err_text = missing_net["error"].as_str().unwrap_or("");
    assert!(
        err_text.starts_with("Saved, but not connected: "),
        "{missing_net}"
    );
    assert!(
        !err_text.contains("No LEZ wallet folder") && !err_text.contains("Wrong password"),
        "{missing_net}"
    );
}

#[test]
fn wrong_wallet_password_keeps_readonly_view_and_locked_state() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = fresh(500, 0);
    module.set_expected_wallet_password(Some("secret"));
    module.set_chain_client(RpcClient::new(rpc.clone()));

    let bad = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "program": hex_id(0x99),
                "wallet_dir": "/tmp/vest-test-wallet",
                "password": "wrong",
            })
            .to_string(),
        ),
    );
    assert_eq!(bad["ok"], false, "{bad}");
    assert_eq!(bad["connected"], true, "{bad}");
    assert_eq!(bad["wallet_open"], false, "{bad}");
    assert_eq!(bad["wallet_locked"], true, "{bad}");
    assert_eq!(bad["has_password"], false, "{bad}");
    assert_eq!(bad["settings"]["wallet_dir"], "/tmp/vest-test-wallet");
    assert_eq!(bad["error"], "Wrong password for this wallet folder.");

    // The read-only client stays connected so schedules remain readable.
    rpc.push_ok("getAccountView", clock_answer(500));
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");

    // Entering the right password unlocks the wallet folder cleanly.
    let good = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "wallet_dir": "/tmp/vest-test-wallet",
                "password": "secret",
            })
            .to_string(),
        ),
    );
    assert_eq!(good["ok"], true, "{good}");
    assert_eq!(good["wallet_open"], true, "{good}");
    assert_eq!(good["wallet_locked"], false, "{good}");
}

#[test]
fn close_wallet_and_configure_refuse_while_private_claim_proving() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    let opened = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "wallet_dir": "/tmp/vest-test-wallet",
                "password": "pw",
            })
            .to_string(),
        ),
    );
    assert_eq!(opened["ok"], true, "{opened}");

    let state = Arc::new(std::sync::Mutex::new(PrivateClaimState::Running {
        tx_hash: None,
        signer: None,
        nonce: None,
        submitted_at: None,
        included_block: None,
        confirmations: None,
        reorged_from: None,
        needs_chain_refresh: false,
    }));
    module.private_claim_jobs.insert(
        "pc-live".to_string(),
        PrivateClaimJob {
            schedule_id: 7,
            started_ms: now_epoch_ms(),
            state: Arc::clone(&state),
            refreshed_parent: false,
            detached: false,
            detached_delivered: false,
        },
    );

    // Empty-id status returns the running job so a reloaded view can resume progress.
    let resumed = parse(module.claim_private_status(""));
    assert_eq!(resumed["ok"], true, "{resumed}");
    assert_eq!(resumed["status"], "running", "{resumed}");
    assert_eq!(resumed["job"], "pc-live", "{resumed}");
    assert_eq!(resumed["schedule_id"], 7, "{resumed}");

    // close_wallet and signer/folder/network configure changes are refused while proving.
    let closed = parse(module.close_wallet());
    assert_eq!(closed["ok"], false, "{closed}");
    assert_eq!(closed["proving"], true, "{closed}");
    assert_eq!(closed["error"], PROVING_IN_PROGRESS, "{closed}");
    assert!(module.private_claim_jobs.contains_key("pc-live"));
    assert_eq!(module.wallet_open, true);
    assert!(module.password.is_some());

    for patch in [
        json!({ "signer": "names" }),
        json!({ "wallet_dir": "/tmp/other-wallet" }),
        json!({ "rpc": "http://127.0.0.1:99" }),
    ] {
        let refused = parse(module.configure(&patch.to_string()));
        assert_eq!(refused["ok"], false, "{refused}");
        assert_eq!(refused["proving"], true, "{refused}");
        assert_eq!(refused["error"], PROVING_IN_PROGRESS, "{refused}");
    }

    // Once the job finishes, the first empty-id status delivers "done" (and syncs), the second is "idle", and close_wallet succeeds.
    *state.lock().unwrap() = PrivateClaimState::Done(json!({ "ok": true, "amount": "500" }));
    let delivered = parse(module.claim_private_status(""));
    assert_eq!(delivered["ok"], true, "{delivered}");
    assert_eq!(delivered["status"], "done", "{delivered}");
    assert_eq!(delivered["amount"], "500", "{delivered}");
    let idle = parse(module.claim_private_status(""));
    assert_eq!(idle["ok"], true, "{idle}");
    assert_eq!(idle["status"], "idle", "{idle}");

    let closed_after = parse(module.close_wallet());
    assert_eq!(closed_after["ok"], true, "{closed_after}");
    assert_eq!(closed_after["signer"], "names");
    assert_eq!(closed_after["has_password"], false);
}

#[test]
fn sponsor_is_cleared_after_create_and_create_batch() {
    let _serial = lock();
    let mut module = fresh(500, 0);

    // 1. Sponsored create sets sponsor for that call and clears it immediately after.
    let sponsored_row = json!({
        "creator": hex_id(1), "beneficiary": hex_id(2), "token": hex_id(0x62),
        "total": "1000", "kind": linear(0, 1000),
        "cancelable": true, "transferable": true,
        "sponsor_deposit": "500", "sponsor_per_claim": "100"
    })
    .to_string();
    let r1 = parse(module.create(&sponsored_row));
    assert_eq!(r1["ok"], true, "{r1}");

    // 2. Unsponsored create right after must NOT inherit the earlier sponsor.
    let unsponsored_row = json!({
        "creator": hex_id(1), "beneficiary": hex_id(2), "token": hex_id(0x62),
        "total": "1000", "kind": linear(0, 1000),
        "cancelable": true, "transferable": true
    })
    .to_string();
    let r2 = parse(module.create(&unsponsored_row));
    assert_eq!(r2["ok"], true, "{r2}");

    // 3. A sponsored create that fails in the SDK must still clear sponsor afterwards.
    let failing_sponsored = json!({
        "creator": hex_id(1), "beneficiary": hex_id(2), "token": hex_id(0x62),
        "total": "1000", "kind": linear(1000, 500),
        "cancelable": true, "transferable": true,
        "sponsor_deposit": "800", "sponsor_per_claim": "200"
    })
    .to_string();
    let r3 = parse(module.create(&failing_sponsored));
    assert_eq!(r3["ok"], false, "{r3}");

    // 4. create_batch sets sponsor for one batch and clears it before the next batch.
    let sponsored_batch = json!([
        {
            "creator": hex_id(1), "beneficiary": hex_id(2), "token": hex_id(0x62),
            "total": "1000", "kind": linear(0, 1000),
            "sponsor_deposit": "600", "sponsor_per_claim": "150"
        }
    ])
    .to_string();
    let b1 = parse(module.create_batch(&sponsored_batch));
    assert_eq!(b1["ok"], true, "{b1}");

    let unsponsored_batch = json!([
        {
            "creator": hex_id(1), "beneficiary": hex_id(2), "token": hex_id(0x62),
            "total": "1000", "kind": linear(0, 1000)
        }
    ])
    .to_string();
    let b2 = parse(module.create_batch(&unsponsored_batch));
    assert_eq!(b2["ok"], true, "{b2}");

    match module.client.as_ref().unwrap().backend() {
        AppBackend::Wallet(b) => {
            assert_eq!(b.sponsor(), None);
            assert_eq!(
                b.submitted_sponsors(),
                &[Some((500, 100)), None, Some((600, 150)), None,]
            );
        }
        AppBackend::Names(_) => panic!("expected wallet backend"),
    }
}

#[test]
fn pre_claim_summary_includes_privacy_disclosure_for_private_target() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    module.create(&create_row("1000", linear(0, 1000)));

    let pub_sum = parse(module.pre_claim_summary(0, ""));
    assert_eq!(pub_sum["ok"], true, "{pub_sum}");
    assert_eq!(pub_sum["summary"]["destination_kind"], "public");
    assert_eq!(pub_sum["summary"]["claimable"], "500");
    assert_eq!(pub_sum["summary"]["disclosure"], Value::Null);

    let priv_sum = parse(module.pre_claim_summary(0, &hex_id(5)));
    assert_eq!(priv_sum["ok"], true, "{priv_sum}");
    assert_eq!(priv_sum["summary"]["destination_kind"], "private");
    let disclosure = priv_sum["summary"]["disclosure"].as_str().unwrap();
    assert!(disclosure.contains("Privacy disclosure"), "{disclosure}");
    assert!(disclosure.contains("Not traceable:"), "{disclosure}");
}

#[test]
fn claim_private_start_and_status_run_to_done_and_failed() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    module.create(&create_row("1000", linear(0, 1000)));

    let unknown = parse(module.claim_private_status("pc-999"));
    assert_eq!(unknown["ok"], false, "{unknown}");
    assert_eq!(unknown["unknown"], true, "{unknown}");

    let idle = parse(module.claim_private_status(""));
    assert_eq!(idle["ok"], true, "{idle}");
    assert_eq!(idle["status"], "idle", "{idle}");

    // Valid private account of the wallet -> starts immediately, then completes.
    let started = parse(module.claim_private_start(0, &hex_id(5)));
    assert_eq!(started["ok"], true, "{started}");
    assert_eq!(started["status"], "running");
    let job = started["job"].as_str().unwrap().to_string();
    let mut final_reply = Value::Null;
    for _ in 0..100 {
        let st = parse(module.claim_private_status(&job));
        assert_eq!(st["ok"], true, "{st}");
        if st["status"] != "running" {
            final_reply = st;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(final_reply["status"], "done", "{final_reply}");
    assert_eq!(final_reply["amount"], "500");

    // Parent module sees the updated ledger after the background claim completes.
    let listed = parse(module.list());
    assert_eq!(listed["schedules"][0]["claimed"], "500");

    // Non-private target -> starts and finishes with status "failed" and code 1001.
    let bad_start = parse(module.claim_private_start(0, &hex_id(4)));
    assert_eq!(bad_start["ok"], true, "{bad_start}");
    let bad_job = bad_start["job"].as_str().unwrap().to_string();
    let mut bad_reply = Value::Null;
    for _ in 0..100 {
        let st = parse(module.claim_private_status(&bad_job));
        assert_eq!(st["ok"], true, "{st}");
        if st["status"] != "running" {
            bad_reply = st;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(bad_reply["status"], "failed", "{bad_reply}");
    assert_eq!(bad_reply["code"], 1001);
}

fn wait_wallet_send(module: &mut Module, job: &str) -> Value {
    for _ in 0..200 {
        let st = parse(module.wallet_send_status(job));
        assert_eq!(st["ok"], true, "{st}");
        if st["state"] != "running" {
            return st;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("wallet_send job {job} did not finish in time");
}

#[test]
fn wallet_send_start_and_status_match_direct_calls_for_all_kinds() {
    let _serial = lock();
    let mut bg = fresh(500, 0);
    let mut direct = fresh(500, 0);

    // Unknown job & idle checks.
    let unknown = parse(bg.wallet_send_status("ws-999"));
    assert_eq!(unknown["ok"], false, "{unknown}");
    assert_eq!(unknown["unknown"], true, "{unknown}");
    let idle = parse(bg.wallet_send_status(""));
    assert_eq!(idle["ok"], true, "{idle}");
    assert_eq!(idle["state"], "idle", "{idle}");

    // Pre-flight validation refuses immediately before starting a worker.
    let bad_kind = parse(bg.wallet_send_start("bogus", "{}"));
    assert_eq!(bad_kind["ok"], false, "{bad_kind}");
    let bad_json = parse(bg.wallet_send_start("create", "{not-json"));
    assert_eq!(bad_json["ok"], false, "{bad_json}");
    let missing_sched = parse(bg.wallet_send_start("claim", r#"{"id":"99"}"#));
    assert_eq!(missing_sched["ok"], false, "{missing_sched}");

    // 1. create: exact same result as direct create, and parent list() sees it right away.
    let row = create_row("1000", linear(0, 1000));
    let expected_create = parse(direct.create(&row));
    let started = parse(bg.wallet_send_start("create", &row));
    assert_eq!(started["ok"], true, "{started}");
    assert_eq!(started["state"], "running", "{started}");
    assert_eq!(started["kind"], "create", "{started}");
    let done_create = wait_wallet_send(&mut bg, started["job"].as_str().unwrap());
    assert_eq!(done_create["state"], "done", "{done_create}");
    assert_eq!(done_create["result"], expected_create, "{done_create}");
    let listed = parse(bg.list());
    assert_eq!(listed["schedules"].as_array().unwrap().len(), 1, "{listed}");

    // 2. claim (public)
    let expected_claim = parse(direct.claim_public(0));
    let started_claim = parse(bg.wallet_send_start("claim", r#"{"id":"0"}"#));
    assert_eq!(started_claim["ok"], true, "{started_claim}");
    let done_claim = wait_wallet_send(&mut bg, started_claim["job"].as_str().unwrap());
    assert_eq!(done_claim["state"], "done", "{done_claim}");
    assert_eq!(done_claim["result"], expected_claim, "{done_claim}");
    let after_claim = parse(bg.list());
    assert_eq!(
        after_claim["schedules"][0]["claimed"], "500",
        "{after_claim}"
    );

    // 3. transfer
    let transfer_args = json!({ "id": "0", "new_beneficiary": hex_id(3) }).to_string();
    let expected_transfer = parse(direct.transfer_beneficiary(0, &hex_id(3)));
    let started_transfer = parse(bg.wallet_send_start("transfer", &transfer_args));
    assert_eq!(started_transfer["ok"], true, "{started_transfer}");
    let done_transfer = wait_wallet_send(&mut bg, started_transfer["job"].as_str().unwrap());
    assert_eq!(done_transfer["state"], "done", "{done_transfer}");
    assert_eq!(
        done_transfer["result"], expected_transfer,
        "{done_transfer}"
    );

    // 4. make_irrevocable
    let expected_irrev = parse(direct.make_irrevocable(0));
    let started_irrev = parse(bg.wallet_send_start("make_irrevocable", r#"{"id":"0"}"#));
    assert_eq!(started_irrev["ok"], true, "{started_irrev}");
    let done_irrev = wait_wallet_send(&mut bg, started_irrev["job"].as_str().unwrap());
    assert_eq!(done_irrev["state"], "done", "{done_irrev}");
    assert_eq!(done_irrev["result"], expected_irrev, "{done_irrev}");

    // 5. milestone + signal_milestone + cancel
    let ms_row = json!({
        "creator": hex_id(1), "beneficiary": hex_id(2), "token": "LEZ",
        "total": "1000", "kind": { "type": "milestone", "tranches": ["400", "600"] },
        "cancelable": true, "transferable": true
    })
    .to_string();
    assert_eq!(parse(direct.create(&ms_row))["ok"], true);
    let ms_start = parse(bg.wallet_send_start("create", &ms_row));
    assert_eq!(
        wait_wallet_send(&mut bg, ms_start["job"].as_str().unwrap())["state"],
        "done"
    );

    let expected_sig = parse(direct.signal_milestone(1, 0));
    let sig_start = parse(bg.wallet_send_start("signal_milestone", r#"{"id":"1","index":"0"}"#));
    assert_eq!(sig_start["ok"], true, "{sig_start}");
    let done_sig = wait_wallet_send(&mut bg, sig_start["job"].as_str().unwrap());
    assert_eq!(done_sig["state"], "done", "{done_sig}");
    assert_eq!(done_sig["result"], expected_sig, "{done_sig}");

    let expected_cancel = parse(direct.cancel(1));
    let cancel_start = parse(bg.wallet_send_start("cancel", r#"{"id":"1"}"#));
    assert_eq!(cancel_start["ok"], true, "{cancel_start}");
    let done_cancel = wait_wallet_send(&mut bg, cancel_start["job"].as_str().unwrap());
    assert_eq!(done_cancel["state"], "done", "{done_cancel}");
    assert_eq!(done_cancel["result"], expected_cancel, "{done_cancel}");
}

#[test]
fn wallet_send_failed_returns_same_error_as_direct_call() {
    let _serial = lock();
    let mut bg = fresh(500, 0);
    let mut direct = fresh(500, 0);

    let non_transferable = json!({
        "creator": hex_id(1), "beneficiary": hex_id(2), "token": "LEZ",
        "total": "1000", "kind": linear(0, 1000),
        "cancelable": false, "transferable": false
    })
    .to_string();
    assert_eq!(parse(direct.create(&non_transferable))["ok"], true);
    assert_eq!(parse(bg.create(&non_transferable))["ok"], true);

    let expected_err = parse(direct.transfer_beneficiary(0, &hex_id(3)));
    assert_eq!(expected_err["ok"], false, "{expected_err}");

    let args = json!({ "id": "0", "new_beneficiary": hex_id(3) }).to_string();
    let started = parse(bg.wallet_send_start("transfer", &args));
    assert_eq!(started["ok"], true, "{started}");
    let failed = wait_wallet_send(&mut bg, started["job"].as_str().unwrap());
    assert_eq!(failed["state"], "failed", "{failed}");
    assert_eq!(failed["result"], expected_err, "{failed}");
}

#[test]
fn wallet_send_running_refuses_second_start_and_signer_changes_and_serves_cached_accounts() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    let opened = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "wallet_dir": "/tmp/vest-test-wallet",
                "password": "pw",
            })
            .to_string(),
        ),
    );
    assert_eq!(opened["ok"], true, "{opened}");
    assert_eq!(
        parse(module.create(&create_row("1000", linear(0, 1000))))["ok"],
        true
    );
    // Warm cached accounts before the running job begins.
    assert_eq!(parse(module.accounts())["ok"], true);

    let state = Arc::new(std::sync::Mutex::new(WalletSendState::Running {
        step: None,
        steps: None,
        step_label: None,
        tx_hash: None,
        signer: None,
        nonce: None,
        submitted_at: None,
        included_block: None,
        confirmations: None,
        reorged_from: None,
        needs_chain_refresh: false,
    }));
    module.wallet_send_jobs.insert(
        "ws-live".to_string(),
        WalletSendJob {
            kind: "create".to_string(),
            schedule_id: None,
            action_key: String::new(),
            signer: None,
            definition: None,
            owner: None,
            account: None,
            token_label: None,
            started_ms: now_epoch_ms(),
            state: Arc::clone(&state),
            refreshed_parent: false,
            detached: false,
            detached_delivered: false,
        },
    );

    // status("") returns the running job so a reopened app can resume it.
    let resumed = parse(module.wallet_send_status(""));
    assert_eq!(resumed["ok"], true, "{resumed}");
    assert_eq!(resumed["state"], "running", "{resumed}");
    assert_eq!(resumed["job"], "ws-live", "{resumed}");
    assert_eq!(resumed["kind"], "create", "{resumed}");

    // A second send start AND a private claim start are both refused while a send runs.
    let second_send = parse(module.wallet_send_start("claim", r#"{"id":"0"}"#));
    assert_eq!(second_send["ok"], false, "{second_send}");
    assert_eq!(second_send["busy"], true, "{second_send}");
    assert_eq!(second_send["sending"], true, "{second_send}");
    assert_eq!(second_send["error"], SEND_ALREADY_RUNNING, "{second_send}");

    let second_priv = parse(module.claim_private_start(0, &hex_id(5)));
    assert_eq!(second_priv["ok"], false, "{second_priv}");
    assert_eq!(second_priv["busy"], true, "{second_priv}");
    assert_eq!(second_priv["sending"], true, "{second_priv}");
    assert_eq!(second_priv["error"], SEND_ALREADY_RUNNING, "{second_priv}");

    // Signer, folder, and network changes are refused while a send runs.
    let closed = parse(module.close_wallet());
    assert_eq!(closed["ok"], false, "{closed}");
    assert_eq!(closed["sending"], true, "{closed}");
    assert_eq!(closed["error"], SEND_IN_PROGRESS, "{closed}");
    assert!(module.wallet_send_jobs.contains_key("ws-live"));

    for patch in [
        json!({ "signer": "names" }),
        json!({ "wallet_dir": "/tmp/other-wallet" }),
        json!({ "rpc": "http://127.0.0.1:99" }),
    ] {
        let refused = parse(module.configure(&patch.to_string()));
        assert_eq!(refused["ok"], false, "{refused}");
        assert_eq!(refused["sending"], true, "{refused}");
        assert_eq!(refused["error"], SEND_IN_PROGRESS, "{refused}");
    }

    // Cached accounts and test-backend reads still answer while a send runs.
    assert_eq!(parse(module.accounts())["ok"], true);
    assert_eq!(parse(module.list())["ok"], true);
    assert_eq!(parse(module.now())["ok"], true);
    assert_eq!(parse(module.settings())["ok"], true);

    // Once the send finishes without being polled by id, status("") delivers its final result once,
    // then answers idle.
    *state.lock().unwrap() = WalletSendState::Done(json!({ "ok": true, "id": 1 }));
    let delivered = parse(module.wallet_send_status(""));
    assert_eq!(delivered["ok"], true, "{delivered}");
    assert_eq!(delivered["state"], "done", "{delivered}");
    assert_eq!(delivered["job"], "ws-live", "{delivered}");
    assert_eq!(
        delivered["result"],
        json!({ "ok": true, "id": 1 }),
        "{delivered}"
    );

    let idle = parse(module.wallet_send_status(""));
    assert_eq!(idle["ok"], true, "{idle}");
    assert_eq!(idle["state"], "idle", "{idle}");

    // While a private-claim proof runs, both wallet_send_start and claim_private_start refuse with
    // PROVING_IN_PROGRESS (not SEND_ALREADY_RUNNING).
    let priv_state = Arc::new(std::sync::Mutex::new(PrivateClaimState::Running {
        tx_hash: None,
        signer: None,
        nonce: None,
        submitted_at: None,
        included_block: None,
        confirmations: None,
        reorged_from: None,
        needs_chain_refresh: false,
    }));
    module.private_claim_jobs.insert(
        "pc-live".to_string(),
        PrivateClaimJob {
            schedule_id: 0,
            started_ms: now_epoch_ms(),
            state: Arc::clone(&priv_state),
            refreshed_parent: false,
            detached: false,
            detached_delivered: false,
        },
    );
    let blocked_by_priv = parse(module.wallet_send_start("claim", r#"{"id":"0"}"#));
    assert_eq!(blocked_by_priv["ok"], false, "{blocked_by_priv}");
    assert_eq!(blocked_by_priv["busy"], true, "{blocked_by_priv}");
    assert_eq!(blocked_by_priv["proving"], true, "{blocked_by_priv}");
    assert_eq!(
        blocked_by_priv["error"], PROVING_IN_PROGRESS,
        "{blocked_by_priv}"
    );

    let second_priv_while_proving = parse(module.claim_private_start(0, &hex_id(5)));
    assert_eq!(
        second_priv_while_proving["ok"], false,
        "{second_priv_while_proving}"
    );
    assert_eq!(
        second_priv_while_proving["busy"], true,
        "{second_priv_while_proving}"
    );
    assert_eq!(
        second_priv_while_proving["proving"], true,
        "{second_priv_while_proving}"
    );
    assert_eq!(
        second_priv_while_proving["error"], PROVING_IN_PROGRESS,
        "{second_priv_while_proving}"
    );

    *priv_state.lock().unwrap() = PrivateClaimState::Done(json!({ "ok": true, "amount": "500" }));
    let closed_after = parse(module.close_wallet());
    assert_eq!(closed_after["ok"], true, "{closed_after}");
}

#[test]
fn wallet_send_status_empty_delivers_finished_job_once_and_syncs_parent() {
    let _serial = lock();
    let mut module = fresh(500, 0);

    // Start a real create and let the worker finish without polling by job id.
    let row = create_row("1000", linear(0, 1000));
    let started = parse(module.wallet_send_start("create", &row));
    assert_eq!(started["ok"], true, "{started}");
    let job_id = started["job"].as_str().unwrap().to_string();

    for _ in 0..200 {
        let done = module
            .wallet_send_jobs
            .get(&job_id)
            .and_then(|j| j.state.lock().ok())
            .map(|s| !matches!(*s, WalletSendState::Running { .. }))
            .unwrap_or(false);
        if done {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    // First status("") delivers the finished job and runs sync_after_worker so list() sees it.
    let delivered = parse(module.wallet_send_status(""));
    assert_eq!(delivered["ok"], true, "{delivered}");
    assert_eq!(delivered["state"], "done", "{delivered}");
    assert_eq!(delivered["job"], job_id, "{delivered}");
    assert_eq!(delivered["kind"], "create", "{delivered}");
    assert_eq!(delivered["result"]["ok"], true, "{delivered}");
    assert_eq!(delivered["result"]["id"], 0, "{delivered}");

    let listed = parse(module.list());
    assert_eq!(listed["schedules"].as_array().unwrap().len(), 1, "{listed}");

    // Second status("") sees nothing left to deliver and returns idle.
    let idle = parse(module.wallet_send_status(""));
    assert_eq!(idle["ok"], true, "{idle}");
    assert_eq!(idle["state"], "idle", "{idle}");
}

#[test]
fn names_backend_quotes_public_claim_fee_covered_short_and_error() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    let schedule = linear_schedule();
    let s = [0x45u8; 32];
    let payer = format!("Public/{}", names::base58(&[2; 32]));

    // Import schedule 0.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let imported = parse(module.import_schedule(&hex::encode(s)));
    assert_eq!(imported["ok"], true, "{imported}");

    parse(
        module.set_accounts(
            &json!([{
                "account": payer,
                "account_kind": "public",
                "balance": "10000000"
            }])
            .to_string(),
        ),
    );

    // 1. Covered public claim quote via NamesBackend::estimate_fee (with explicit Public/ payer).
    // Calls: schedule (pre_claim_summary_here, reused by the summary), clock (try_now),
    // schedule (load), schedule (state_of), getFeeState, native_balance_of (falls back to accounts).
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    rpc.push_ok(
        "getFeeState",
        json!({ "base_fee_exec": 8, "base_fee_stor": 8 }),
    );
    rpc.push(
        "getAccountView",
        Err(names::RpcError::Server {
            code: -32000,
            message: "balance unavailable".into(),
        }),
    );

    let covered = parse(module.pre_claim_summary(0, &payer));
    assert_eq!(covered["ok"], true, "{covered}");
    assert_eq!(covered["summary"]["claimable"], "400");
    assert_eq!(covered["summary"]["fee_simulated"], true);
    assert_eq!(covered["summary"]["estimated_fee"], "473368");
    assert_eq!(covered["summary"]["fee_needed"], "590296");
    assert_eq!(covered["summary"]["fee_available"], "10000000");
    assert_eq!(covered["summary"]["short_by"], "0");
    assert_eq!(covered["summary"]["fee_covered"], true);

    // 2. Shortfall: native balance reads as empty (0 LEZ) -> fee_covered = false with exact shortfall.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "exec_base_fee": "8", "stor_base_fee": "8" } }),
    );
    rpc.push_ok("getAccountView", Value::Null);

    let short = parse(module.pre_claim_summary(0, &payer));
    assert_eq!(short["ok"], true, "{short}");
    assert_eq!(short["summary"]["fee_simulated"], true);
    assert_eq!(short["summary"]["fee_covered"], false);
    assert_eq!(short["summary"]["fee_available"], "0");
    assert_eq!(short["summary"]["short_by"], "590296");

    // 3. RPC failure on getFeeState surfaces an error so the UI falls back without blocking.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    rpc.push_ok("getAccountView", clock_answer(400));
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    rpc.push(
        "getFeeState",
        Err(names::RpcError::Server {
            code: -32601,
            message: "method not found".into(),
        }),
    );

    let failed = parse(module.pre_claim_summary(0, &payer));
    assert_eq!(failed["ok"], false, "{failed}");
}

#[test]
fn add_token_validates_bad_address_wrong_program_duplicate_and_persists() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = fresh(500, 0);
    let own = [0x99u8; 32];
    let tok_prog = [0x55u8; 32];
    let tok_def = [0x62u8; 32];
    let wrong_def = [0x63u8; 32];
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "program": hex::encode(own),
                "token_program": hex::encode(tok_prog),
                "accounts": [
                    { "id": hex_id(1), "private": false, "balance": "5000000" },
                    { "id": hex_id(2), "private": false, "balance": "10000" },
                ],
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");

    // 1. Bad address, empty, LEZ zero address, and Public/ prefix are all refused before any RPC.
    for bad in [
        "",
        "not-an-address",
        &"00".repeat(32),
        &format!("Public/{}", names::base58(&tok_def)),
    ] {
        let r = parse(module.add_token(bad));
        assert_eq!(r["ok"], false, "expected refusal for '{bad}': {r}");
    }

    // 2. Wrong token program (no Definition under canonical token program) -> exact existing refusal.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok("getAccountView", Value::Null);
    let wrong = parse(module.add_token(&names::base58(&wrong_def)));
    assert_eq!(wrong["ok"], false, "{wrong}");
    assert_eq!(
        wrong["error"],
        names_backend::NON_CANONICAL_TOKEN_MSG,
        "{wrong}"
    );

    // 3. Valid canonical token: reads name + supply, persists in settings.json, shows in token_holdings.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok("getAccountView", token_definition_answer(&tok_prog, "GOLD"));
    // find_holding_account_for checks the 2 public accounts (neither holds GOLD yet).
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok("getAccountView", Value::Null);
    let added = parse(module.add_token(&names::base58(&tok_def)));
    assert_eq!(added["ok"], true, "{added}");
    assert_eq!(added["token"]["name"], "GOLD");
    assert_eq!(added["token"]["definition"], names::base58(&tok_def));
    assert_eq!(added["token"]["total_supply"], "50000000");
    assert_eq!(added["token"]["holding_ready"], false);
    assert_eq!(added["added_tokens"].as_array().unwrap().len(), 1);

    // 4. Duplicate add_token is refused cleanly with duplicate: true.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok("getAccountView", token_definition_answer(&tok_prog, "GOLD"));
    let dup = parse(module.add_token(&names::base58(&tok_def)));
    assert_eq!(dup["ok"], false, "{dup}");
    assert_eq!(dup["duplicate"], true, "{dup}");
    assert!(
        dup["error"]
            .as_str()
            .unwrap_or("")
            .contains("already added"),
        "{dup}"
    );

    // 5. Persisted across reload: token_holdings() returns added_tokens even at zero balance.
    let saved: Settings =
        serde_json::from_slice(&std::fs::read(module.dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved.added_tokens.len(), 1);
    assert_eq!(saved.added_tokens[0].definition, names::base58(&tok_def));
    assert_eq!(saved.added_tokens[0].total_supply, "50000000");

    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok("getAccountView", Value::Null); // ordinary acct 1
    rpc.push_ok("getAccountView", Value::Null); // ordinary acct 2
    rpc.push_ok("getAccountView", Value::Null); // fixed ATA (acct 1, GOLD)
    rpc.push_ok("getAccountView", Value::Null); // fixed ATA (acct 2, GOLD)
    let th = parse(module.token_holdings());
    assert_eq!(th["ok"], true, "{th}");
    assert_eq!(th["holdings"].as_array().unwrap().len(), 0);
    assert_eq!(th["added_tokens"].as_array().unwrap().len(), 1);
    assert_eq!(th["added_tokens"][0]["name"], "GOLD");

    // 6. remove_token removes it cleanly.
    let removed = parse(module.remove_token(&names::base58(&tok_def)));
    assert_eq!(removed["ok"], true, "{removed}");
    assert_eq!(removed["added_tokens"].as_array().unwrap().len(), 0);
}

#[test]
fn wallet_add_token_plan_and_resumable_background_setup() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = fresh(500, 0);
    let own = [0x99u8; 32];
    let tok_prog = [0x55u8; 32];
    let tok_def = [0x64u8; 32];
    let def_b58 = names::base58(&tok_def);
    let owner = [1u8; 32];
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "program": hex::encode(own),
                "token_program": hex::encode(tok_prog),
                "accounts": [
                    { "id": hex_id(1), "private": false, "balance": "5000000" },
                    { "id": hex_id(2), "private": false, "balance": "10000" },
                ],
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    let ata_prog = module.effective_network().unwrap().ata_program.unwrap();
    let (expected_ata, _) =
        vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owner, tok_def);

    // token_setup_plan returns the deterministic fixed ATA, 1-step fee quote, and fee payer.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok("getAccountView", token_definition_answer(&tok_prog, "ACME"));
    // resolve_token_account_for: owner (1), fixed ATA, other ordinary acct (2)
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );
    let plan = parse(module.token_setup_plan(&def_b58));
    assert_eq!(plan["ok"], true, "{plan}");
    assert_eq!(plan["signer"], "wallet");
    assert_eq!(plan["ready"], false);
    assert_eq!(plan["is_ata"], true);
    assert_eq!(plan["account"], names::base58(&expected_ata));
    assert_eq!(plan["owner"], names::base58(&owner));
    assert_eq!(plan["fee_payer"], names::base58(&owner));
    assert_eq!(plan["setup_fee"], "471224");
    assert_eq!(plan["setup_reserve"], "587672");
    assert_eq!(plan["covered"], true);

    // Run background add_token job (creates fixed ATA in 1 transaction; creates 0 new ordinary accounts).
    // Parent validation in wallet_send_start:
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok("getAccountView", token_definition_answer(&tok_prog, "ACME"));
    // Worker fetch_canonical_token + resolve_token_account_for (owner, ata, acct2) + getFeeState:
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok("getAccountView", token_definition_answer(&tok_prog, "ACME"));
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );

    let started =
        parse(module.wallet_send_start("add_token", &json!({ "definition": def_b58 }).to_string()));
    assert_eq!(started["ok"], true, "{started}");
    assert_eq!(started["kind"], "add_token");
    let job_id = started["job"].as_str().unwrap().to_string();

    let mut done = Value::Null;
    for _ in 0..200 {
        let st = parse(module.wallet_send_status(&job_id));
        if st["state"] == "done" || st["state"] == "failed" {
            done = st;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["result"]["account"], names::base58(&expected_ata));
    assert_eq!(done["result"]["is_ata"], true);
    assert_eq!(done["result"]["already_ready"], false);
    assert_eq!(
        module.settings.accounts.len(),
        2,
        "must not create a new ordinary account"
    );
    assert_eq!(module.settings.added_tokens.len(), 1);
    assert_eq!(module.settings.added_tokens[0].definition, def_b58);

    // Safe resume: once the fixed ATA exists on chain, token_setup_plan reports ready=true
    // and points straight to the fixed ATA (no second tx needed).
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok("getAccountView", token_definition_answer(&tok_prog, "ACME"));
    rpc.push_ok("getAccountView", Value::Null); // owner holds none
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 0),
    ); // fixed ATA exists!
    let ready_plan = parse(module.token_setup_plan(&def_b58));
    assert_eq!(ready_plan["ok"], true, "{ready_plan}");
    assert_eq!(ready_plan["ready"], true, "{ready_plan}");
    assert_eq!(ready_plan["is_ata"], true, "{ready_plan}");
    assert_eq!(
        ready_plan["account"],
        names::base58(&expected_ata),
        "{ready_plan}"
    );
}

#[test]
fn import_schedule_accepts_token_share_code_and_old_bare_code() {
    let (sched_old, tok_old) = Module::parse_schedule_code_input("4J7bxxExampleSchedule");
    assert_eq!(sched_old, "4J7bxxExampleSchedule");
    assert_eq!(tok_old, None);

    let (sched_new, tok_new) =
        Module::parse_schedule_code_input("4J7bxxExampleSchedule token:87b129ExampleToken");
    assert_eq!(sched_new, "4J7bxxExampleSchedule");
    assert_eq!(tok_new, Some("87b129ExampleToken"));
}

#[test]
fn claim_public_to_and_wallet_send_claim_with_explicit_public_destination() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    assert_eq!(
        parse(module.create(&create_row("1000", linear(0, 1000))))["ok"],
        true
    );
    let token_acct = format!("Public/{}", names::base58(&[9u8; 32]));
    let summary = parse(module.pre_claim_summary(0, &token_acct));
    assert_eq!(summary["ok"], true, "{summary}");
    assert_eq!(summary["summary"]["destination"], token_acct);
    assert_eq!(summary["summary"]["destination_kind"], "public");

    let claimed = parse(module.claim_public_to(0, &token_acct));
    assert_eq!(claimed["ok"], true, "{claimed}");
    assert_eq!(claimed["amount"], "500");
}

// ── Job F fix verification tests ────────────────────────────────────────────────────────────

#[test]
fn setup_token_checks_funder_lez_before_creating_account() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = fresh(500, 0);
    let own = [0x99u8; 32];
    let tok_prog = [0x55u8; 32];
    let tok_def = [0x71u8; 32];
    let def_b58 = names::base58(&tok_def);
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "program": hex::encode(own),
                "token_program": hex::encode(tok_prog),
                "accounts": [
                    { "id": hex_id(1), "private": false, "balance": "100" },
                ],
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    assert_eq!(module.settings.accounts.len(), 1);

    // Parent validation + worker fetch_canonical_token + resolve_token_account_for (owner + ATA) + getFeeState.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "BROKE"),
    );
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "BROKE"),
    );
    rpc.push_ok("getAccountView", Value::Null); // owner holding check
    rpc.push_ok("getAccountView", Value::Null); // fixed ATA holding check
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );

    let started =
        parse(module.wallet_send_start("add_token", &json!({ "definition": def_b58 }).to_string()));
    assert_eq!(started["ok"], true, "{started}");
    let job_id = started["job"].as_str().unwrap().to_string();

    let mut done = Value::Null;
    for _ in 0..200 {
        let st = parse(module.wallet_send_status(&job_id));
        if st["state"] == "done" || st["state"] == "failed" {
            done = st;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Fails for insufficient LEZ without creating any new account or persisting an entry.
    assert_eq!(done["state"], "failed", "{done}");
    assert_eq!(
        module.settings.accounts.len(),
        1,
        "must not create a new account when funder LEZ is too low"
    );
    assert!(module.settings.added_tokens.is_empty());
    let on_disk: Settings =
        serde_json::from_slice(&std::fs::read(module.dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(on_disk.accounts.len(), 1);
    assert!(on_disk.added_tokens.is_empty());

    // Also test with 0 public accounts (only a private account): gives plain message.
    let reconf = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "accounts": [
                    { "id": hex_id(3), "private": true, "balance": "5000000" },
                ],
            })
            .to_string(),
        ),
    );
    assert_eq!(reconf["ok"], true, "{reconf}");
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "BROKE"),
    );
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "BROKE"),
    );
    let started2 =
        parse(module.wallet_send_start("add_token", &json!({ "definition": def_b58 }).to_string()));
    assert_eq!(started2["ok"], true, "{started2}");
    let job_id2 = started2["job"].as_str().unwrap().to_string();
    let mut done2 = Value::Null;
    for _ in 0..200 {
        let st = parse(module.wallet_send_status(&job_id2));
        if st["state"] == "done" || st["state"] == "failed" {
            done2 = st;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(done2["state"], "failed", "{done2}");
    assert!(
        done2["result"]["error"]
            .as_str()
            .unwrap_or("")
            .contains("No public account in this wallet folder."),
        "{done2}"
    );
    assert_eq!(module.settings.accounts.len(), 1);
}

#[test]
fn setup_token_retry_after_failed_step2_reuses_single_account_and_single_transfer() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = fresh(500, 0);
    let own = [0x99u8; 32];
    let tok_prog = [0x55u8; 32];
    let tok_def = [0x72u8; 32];
    let def_b58 = names::base58(&tok_def);
    let owner = [1u8; 32];
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "program": hex::encode(own),
                "token_program": hex::encode(tok_prog),
                "accounts": [
                    { "id": hex::encode(owner), "private": false, "balance": "5000000" },
                ],
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    let ata_prog = module.effective_network().unwrap().ata_program.unwrap();
    let (expected_ata, _) =
        vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owner, tok_def);
    let expected_ata_b58 = names::base58(&expected_ata);

    // Attempt 1: single-step ATA Create fails cleanly (no new wallet account, no stray entry).
    module
        .test_fail_next_token_init
        .store(true, std::sync::atomic::Ordering::SeqCst);
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "STALE"),
    );
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "STALE"),
    );
    rpc.push_ok("getAccountView", Value::Null); // owner holding check
    rpc.push_ok("getAccountView", Value::Null); // fixed ATA holding check
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );
    let started1 =
        parse(module.wallet_send_start("add_token", &json!({ "definition": def_b58 }).to_string()));
    assert_eq!(started1["ok"], true, "{started1}");

    for _ in 0..200 {
        if !module.wallet_send_running() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!module.wallet_send_running());
    assert_eq!(
        module
            .test_setup_transfers
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );

    let on_disk_1: Settings =
        serde_json::from_slice(&std::fs::read(module.dir.join("settings.json")).unwrap()).unwrap();
    assert!(on_disk_1.added_tokens.is_empty());
    assert_eq!(on_disk_1.accounts.len(), 1);

    // 1. token_setup_plan returns the deterministic fixed ATA address and fee estimate.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "STALE"),
    );
    rpc.push_ok("getAccountView", Value::Null); // owner
    rpc.push_ok("getAccountView", Value::Null); // fixed ATA
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );
    let plan = parse(module.token_setup_plan(&def_b58));
    assert_eq!(plan["ok"], true, "{plan}");
    assert_eq!(plan["ready"], false, "{plan}");
    assert_eq!(plan["is_ata"], true, "{plan}");
    assert_eq!(plan["account"], expected_ata_b58, "{plan}");
    assert_eq!(plan["covered"], true, "{plan}");

    // 2. Retry add_token: creates the fixed ATA in 1 step and remembers the token id cleanly.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "STALE"),
    );
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "STALE"),
    );
    rpc.push_ok("getAccountView", Value::Null); // owner
    rpc.push_ok("getAccountView", Value::Null); // fixed ATA
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );
    let started2 =
        parse(module.wallet_send_start("add_token", &json!({ "definition": def_b58 }).to_string()));
    assert_eq!(started2["ok"], true, "{started2}");
    let job_id2 = started2["job"].as_str().unwrap().to_string();

    let mut done2 = Value::Null;
    for _ in 0..200 {
        let st = parse(module.wallet_send_status(&job_id2));
        if st["state"] == "done" || st["state"] == "failed" {
            done2 = st;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(done2["state"], "done", "{done2}");
    assert_eq!(done2["result"]["account"], expected_ata_b58, "{done2}");
    assert_eq!(done2["result"]["is_ata"], true, "{done2}");
    assert_eq!(done2["result"]["already_ready"], false, "{done2}");
    assert_eq!(
        module
            .test_setup_transfers
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );

    // Non-network configure (e.g., guide_done) preserves added_tokens.
    let conf_guide =
        parse(module.configure(&json!({ "guide_done": ["Public/example"] }).to_string()));
    assert_eq!(conf_guide["ok"], true, "{conf_guide}");
    let after_guide: Settings =
        serde_json::from_slice(&std::fs::read(module.dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(after_guide.accounts.len(), 1);
    assert_eq!(after_guide.added_tokens.len(), 1);
    assert!(after_guide.added_tokens[0].account.is_empty());

    // 3. Safe resume: if fixed ATA already landed on chain, running add_token again does NOT send
    // a second ATA Create transaction.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "STALE"),
    );
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "STALE"),
    );
    rpc.push_ok("getAccountView", Value::Null); // owner
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 0), // fixed ATA already exists!
    );
    let started3 =
        parse(module.wallet_send_start("add_token", &json!({ "definition": def_b58 }).to_string()));
    assert_eq!(started3["ok"], true, "{started3}");
    let job_id3 = started3["job"].as_str().unwrap().to_string();
    let mut done3 = Value::Null;
    for _ in 0..200 {
        let st = parse(module.wallet_send_status(&job_id3));
        if st["state"] == "done" || st["state"] == "failed" {
            done3 = st;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(done3["state"], "done", "{done3}");
    assert_eq!(done3["result"]["already_ready"], true, "{done3}");
    assert_eq!(done3["result"]["account"], expected_ata_b58, "{done3}");
    assert_eq!(
        module
            .test_setup_transfers
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "must not send a second ATA Create when the fixed account already exists on chain"
    );

    // 4. Removing the token cleanly drops it from added_tokens (no hidden tombstone).
    let removed = parse(module.remove_token(&def_b58));
    assert_eq!(removed["ok"], true, "{removed}");
    assert_eq!(removed["added_tokens"].as_array().unwrap().len(), 0);
    let final_disk: Settings =
        serde_json::from_slice(&std::fs::read(module.dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(final_disk.accounts.len(), 1);
    assert!(final_disk.added_tokens.is_empty());
}

#[test]
fn claim_private_status_empty_delivers_finished_job_once_and_syncs() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    assert_eq!(
        parse(module.create(&create_row("1000", linear(0, 1000))))["ok"],
        true
    );
    let started = parse(module.claim_private_start(0, &hex_id(5)));
    assert_eq!(started["ok"], true, "{started}");
    let job_id = started["job"].as_str().unwrap().to_string();

    // Wait for background private claim to finish without polling by job id.
    for _ in 0..200 {
        if !module.private_claim_running() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!module.private_claim_running());

    // First empty-id status call delivers the finished result and runs sync_after_worker().
    let status = parse(module.claim_private_status(""));
    assert_eq!(status["ok"], true, "{status}");
    assert_eq!(status["status"], "done", "{status}");
    assert_eq!(status["job"], job_id, "{status}");
    assert_eq!(status["amount"], "500", "{status}");

    // Parent was synced by sync_after_worker() and sees the updated claimed amount.
    let listed = parse(module.list());
    assert_eq!(listed["schedules"][0]["claimed"], "500", "{listed}");

    // Second empty-id status call returns idle: delivered exactly once.
    let again = parse(module.claim_private_status(""));
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!(again["status"], "idle", "{again}");
}

#[test]
fn direct_write_methods_and_import_schedule_refuse_while_wallet_job_runs() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    assert_eq!(
        parse(module.create(&create_row("1000", linear(0, 1000))))["ok"],
        true
    );

    // 1. While a wallet send job is running, every direct write and import_schedule refuses with SEND_ALREADY_RUNNING.
    let send_state = Arc::new(std::sync::Mutex::new(WalletSendState::Running {
        step: None,
        steps: None,
        step_label: None,
        tx_hash: None,
        signer: None,
        nonce: None,
        submitted_at: None,
        included_block: None,
        confirmations: None,
        reorged_from: None,
        needs_chain_refresh: false,
    }));
    module.wallet_send_jobs.insert(
        "ws-busy".to_string(),
        WalletSendJob {
            kind: "create".to_string(),
            schedule_id: None,
            action_key: String::new(),
            signer: None,
            definition: None,
            owner: None,
            account: None,
            token_label: None,
            started_ms: now_epoch_ms(),
            state: Arc::clone(&send_state),
            refreshed_parent: false,
            detached: false,
            detached_delivered: false,
        },
    );
    let tok_b58 = names::base58(&[0x77; 32]);
    let checks: Vec<(&str, String)> = vec![
        ("create", module.create(&create_row("500", linear(0, 1000)))),
        (
            "create_batch",
            module.create_batch(
                &json!([
                    serde_json::from_str::<Value>(&create_row("500", linear(0, 1000))).unwrap()
                ])
                .to_string(),
            ),
        ),
        ("claim_public", module.claim_public(0)),
        ("claim_public_to", module.claim_public_to(0, &hex_id(2))),
        ("claim_private", module.claim_private(0, &hex_id(3))),
        ("cancel", module.cancel(0)),
        ("make_irrevocable", module.make_irrevocable(0)),
        ("signal_milestone", module.signal_milestone(0, 0)),
        (
            "transfer_beneficiary",
            module.transfer_beneficiary(0, &hex_id(4)),
        ),
        ("import_schedule", module.import_schedule(&hex_id(9))),
        ("add_token", module.add_token(&tok_b58)),
        ("remove_token", module.remove_token(&tok_b58)),
    ];
    for (name, raw) in checks {
        let r = parse(raw);
        assert_eq!(r["ok"], false, "{name}: {r}");
        assert_eq!(r["busy"], true, "{name}: {r}");
        assert_eq!(r["sending"], true, "{name}: {r}");
        assert_eq!(r["error"], SEND_ALREADY_RUNNING, "{name}: {r}");
    }
    *send_state.lock().unwrap() = WalletSendState::Done(json!({ "ok": true }));

    // 2. While a private claim is proving, direct writes and import_schedule refuse with PROVING_IN_PROGRESS.
    let prov_state = Arc::new(std::sync::Mutex::new(PrivateClaimState::Running {
        tx_hash: None,
        signer: None,
        nonce: None,
        submitted_at: None,
        included_block: None,
        confirmations: None,
        reorged_from: None,
        needs_chain_refresh: false,
    }));
    module.private_claim_jobs.insert(
        "pc-busy".to_string(),
        PrivateClaimJob {
            schedule_id: 0,
            started_ms: now_epoch_ms(),
            state: Arc::clone(&prov_state),
            refreshed_parent: false,
            detached: false,
            detached_delivered: false,
        },
    );
    for (name, raw) in [
        ("create", module.create(&create_row("500", linear(0, 1000)))),
        ("claim_public", module.claim_public(0)),
        ("import_schedule", module.import_schedule(&hex_id(9))),
    ] {
        let r = parse(raw);
        assert_eq!(r["ok"], false, "{name}: {r}");
        assert_eq!(r["proving"], true, "{name}: {r}");
        assert_eq!(r["error"], PROVING_IN_PROGRESS, "{name}: {r}");
    }
    *prov_state.lock().unwrap() = PrivateClaimState::Done(json!({ "ok": true }));
}

#[test]
fn settings_filters_added_tokens_by_network_token_program() {
    let _serial = lock();
    let mut module = fresh(500, 0);
    let tp_active = [0x55u8; 32];
    let tp_other = [0x66u8; 32];
    let def_a = names::base58(&[0x71; 32]);
    let def_b = names::base58(&[0x72; 32]);
    let def_hidden = names::base58(&[0x73; 32]);
    let _ = module.configure(
        &json!({
            "signer": "wallet",
            "rpc": "http://127.0.0.1:9",
            "token_program": hex::encode(tp_active),
        })
        .to_string(),
    );
    module.settings.added_tokens = vec![
        AddedToken {
            definition: def_a.clone(),
            name: "ACTIVE".into(),
            token_program: b58(&tp_active),
            ..Default::default()
        },
        AddedToken {
            definition: def_b,
            name: "OTHERNET".into(),
            token_program: b58(&tp_other),
            ..Default::default()
        },
        AddedToken {
            definition: def_hidden,
            name: "HIDDEN".into(),
            token_program: b58(&tp_active),
            account: names::base58(&[0x44; 32]),
            hidden: true,
            ..Default::default()
        },
    ];
    let s = parse(module.settings());
    let list = s["settings"]["added_tokens"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{s}");
    assert_eq!(list[0]["definition"], def_a, "{s}");
}

#[test]
fn wallet_find_holding_account_prefers_saved_account_else_larger_balance() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = fresh(500, 0);
    let own = [0x99u8; 32];
    let tok_prog = [0x55u8; 32];
    let tok_def = [0x74u8; 32];
    let acct1 = [1u8; 32];
    let acct2 = [2u8; 32];
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "program": hex::encode(own),
                "token_program": hex::encode(tok_prog),
                "accounts": [
                    { "id": hex::encode(acct1), "private": false, "balance": "5000000" },
                    { "id": hex::encode(acct2), "private": false, "balance": "5000000" },
                ],
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");

    // Case 1: picks the holding with the larger balance (acct2: 500 > 10).
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 10),
    );
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 500),
    );
    let picked = module
        .find_holding_account_for(&tok_def, &tok_prog)
        .unwrap();
    assert_eq!(picked, Some(acct2));

    // Case 2: resolve_token_account_for follows rule (a) owner itself -> rule (b) fixed ATA ->
    // legacy ordinary account -> missing fixed ATA.
    let ata_prog = module.effective_network().unwrap().ata_program.unwrap();
    let (expected_ata, _) =
        vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, acct1, tok_def);
    // (a) owner itself holds token -> returns acct1, exists=true, is_ata=false.
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 10),
    );
    let got_a = module
        .resolve_token_account_for(&acct1, &tok_def, &tok_prog, Some(&ata_prog))
        .unwrap();
    assert_eq!(got_a, (acct1, true, false, 10));

    // (b) owner empty, fixed ATA exists -> returns expected_ata, exists=true, is_ata=true.
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 250),
    );
    let got_b = module
        .resolve_token_account_for(&acct1, &tok_def, &tok_prog, Some(&ata_prog))
        .unwrap();
    assert_eq!(got_b, (expected_ata, true, true, 250));

    // (c) owner & ATA empty, legacy ordinary acct2 holds it -> keeps working via acct2.
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 500),
    );
    let got_c = module
        .resolve_token_account_for(&acct1, &tok_def, &tok_prog, Some(&ata_prog))
        .unwrap();
    assert_eq!(got_c, (acct2, true, false, 500));

    // (d) none holds it -> returns fixed ATA with exists=false.
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok("getAccountView", Value::Null);
    let got_d = module
        .resolve_token_account_for(&acct1, &tok_def, &tok_prog, Some(&ata_prog))
        .unwrap();
    assert_eq!(got_d, (expected_ata, false, true, 0));
}

#[test]
fn token_holdings_reports_existing_ata_with_owner_and_is_ata_flag() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = fresh(500, 0);
    let own = [0x99u8; 32];
    let tok_prog = [0x55u8; 32];
    let tok_def = [0x75u8; 32];
    let def_b58 = names::base58(&tok_def);
    let owner = [1u8; 32];
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": "http://127.0.0.1:9",
                "chain_id": "",
                "zone_id": "",
                "program": hex::encode(own),
                "token_program": hex::encode(tok_prog),
                "accounts": [
                    { "id": hex::encode(owner), "private": false, "balance": "5000000" },
                ],
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    module.settings.added_tokens.push(AddedToken {
        definition: def_b58.clone(),
        name: "ACME".into(),
        token_program: b58(&tok_prog),
        ..Default::default()
    });
    let ata_prog = module.effective_network().unwrap().ata_program.unwrap();
    let (expected_ata, _) =
        vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owner, tok_def);

    // 1. config_answer, 2. ordinary owner account (no holding), 3. fixed ATA holding (777 ACME),
    // 4. token definition lookup for ACME.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 777),
    );
    rpc.push_ok("getAccountView", token_definition_answer(&tok_prog, "ACME"));

    let th = parse(module.token_holdings());
    assert_eq!(th["ok"], true, "{th}");
    let rows = th["holdings"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{th}");
    assert_eq!(rows[0]["account_base58"], names::base58(&expected_ata));
    assert_eq!(rows[0]["definition"], def_b58);
    assert_eq!(rows[0]["balance"], "777");
    assert_eq!(rows[0]["is_ata"], true);
    assert_eq!(rows[0]["owner_base58"], names::base58(&owner));
    // Unlisted token ACME has unknown decimals -> `null` on the wire, formatted in base units.
    assert_eq!(rows[0]["decimals"], Value::Null);
    assert_eq!(rows[0]["balance_display"], "777 base units of ACME");
}

#[test]
fn fail_maps_nonce_already_pending_never_shows_raw() {
    let raw = "Backend I/O error: Sequencer client error: Refused by the mempool: Account 4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME nonce 0 is already pending.";
    let out = parse(fail(raw));
    assert_eq!(out["ok"], false);
    assert_eq!(out["already_pending"], true);
    assert_eq!(
        out["pending_account"],
        "4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME"
    );
    assert_eq!(out["pending_nonce"], 0);
    let err = out["error"].as_str().unwrap();
    assert_eq!(
        err,
        "An earlier transaction from 4AfzbX…C6ME is still waiting for the network. Vest will continue when it lands."
    );
    assert!(!err.contains("Sequencer"));
    assert!(!err.contains("mempool"));
    assert!(!err.contains("nonce"));
}

#[test]
fn wallet_send_reopen_resumes_pending_send_attaches_blocks_same_signer_and_lands() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};

    let _serial = lock();
    let (dir, _guard) = make_temp_dir("vesting-pending-resume");

    // Mock JSON-RPC server: returns `null` for getTransaction until `release` flips true,
    // then returns `[{"Public":{}}, 16500]` for getTransaction and `16506` for getLastBlockId (6 deep).
    let release = Arc::new(AtomicBool::new(false));
    let release_srv = Arc::clone(&release);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        use std::net::Shutdown;
        for stream in listener.incoming().flatten() {
            if stop_srv.load(Ordering::SeqCst) {
                break;
            }
            let mut stream = stream;
            let mut buf = Vec::new();
            let mut chunk = [0u8; 2048];
            let mut header_end = None;
            let mut content_len = 0usize;
            loop {
                let n = match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                buf.extend_from_slice(&chunk[..n]);
                if header_end.is_none() {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        let headers = String::from_utf8_lossy(&buf[..pos]);
                        for line in headers.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("content-length") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                }
                if let Some(end) = header_end {
                    if buf.len() >= end + content_len {
                        break;
                    }
                }
            }
            let req_body = String::from_utf8_lossy(&buf[header_end.unwrap_or(buf.len())..]);
            let done = release_srv.load(Ordering::SeqCst);
            let body = if req_body.contains("getLastBlockId") {
                if done {
                    r#"{"jsonrpc":"2.0","id":1,"result":16506}"#
                } else {
                    r#"{"jsonrpc":"2.0","id":1,"result":16499}"#
                }
            } else if done {
                r#"{"jsonrpc":"2.0","id":1,"result":[{"Public":{}},16500]}"#
            } else {
                r#"{"jsonrpc":"2.0","id":1,"result":null}"#
            };
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(reply.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(Shutdown::Write);
            if done && req_body.contains("getLastBlockId") {
                break;
            }
        }
    });

    let own = [0x99u8; 32];
    let tok_prog = [0x55u8; 32];
    let tok_def = [0x75u8; 32];
    let owner = [0x11u8; 32];
    let def_b58 = names::base58(&tok_def);
    let owner_b58 = names::base58(&owner);
    let tx_hash = "deadbeef0123456789abcdef0123456789abcdef";
    let rpc_url = format!("http://{addr}");

    // Persist a submitted add_token send on disk before opening the module (simulates app reopen).
    let rec = pending_send::PendingSend {
        job_id: "ws-7".into(),
        kind: "add_token".into(),
        tx_hash: tx_hash.into(),
        signer: owner_b58.clone(),
        nonce: Some(0),
        submitted_at: 1_765_660_000_000,
        wallet_dir: String::new(),
        network_rpc: rpc_url.clone(),
        schedule_id: Some(0),
        action_key: pending_send::action_key_add_token(&owner_b58, &def_b58),
        definition: Some(def_b58.clone()),
        owner: Some(owner_b58.clone()),
        account: Some("ATA1111111111111111111111111111111111111111".into()),
        token_label: Some("Names".into()),
        ..Default::default()
    };
    pending_send::upsert(&dir, rec).unwrap();

    // Open a fresh Module and configure wallet-folder mode (triggers resume + populates wallet_accounts).
    let rpc = Arc::new(MockRpc::new());
    let mut module = Module::new(&dir);
    module.set_finality_poll_ms(25);
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "rpc": rpc_url,
                "chain_id": "",
                "zone_id": "",
                "program": hex::encode(own),
                "token_program": hex::encode(tok_prog),
                "now": 1_000,
                "accounts": [
                    { "id": hex::encode(owner), "private": false, "balance": "5000000" },
                ],
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    assert_eq!(configured["wallet_open"], true);
    assert_eq!(
        configured["wallet_accounts"].as_array().map(|a| a.len()),
        Some(1),
        "configure must return wallet_accounts immediately so Status never flashes 0 accounts"
    );

    // 1. Resumed job is immediately visible via wallet_send_status("") with its tx_hash & signer.
    let st = parse(module.wallet_send_status(""));
    assert_eq!(st["ok"], true, "{st}");
    assert_eq!(st["state"], "running", "{st}");
    assert_eq!(st["job"], "ws-7");
    assert_eq!(st["tx_hash"], tx_hash);
    assert_eq!(st["signer"], owner_b58);
    assert_eq!(st["nonce"], 0);

    // 2. Starting the exact same add_token action attaches to ws-7 instead of sending again.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "Names"),
    );
    let attached = parse(module.wallet_send_start(
        "add_token",
        &json!({ "definition": def_b58, "owner": owner_b58 }).to_string(),
    ));
    assert_eq!(attached["ok"], true, "{attached}");
    assert_eq!(attached["attached"], true, "{attached}");
    assert_eq!(attached["job"], "ws-7");
    assert_eq!(attached["tx_hash"], tx_hash);

    // 3. Starting a different action from the same signer returns mapped already_pending (never raw).
    let blocked = parse(
        module.wallet_send_start(
            "create",
            &json!({
                "creator": owner_b58,
                "beneficiary": owner_b58,
                "token": "LEZ",
                "total": "1000",
                "kind": { "type": "linear", "start": 0, "end": 2000 }
            })
            .to_string(),
        ),
    );
    assert_eq!(blocked["ok"], false, "{blocked}");
    assert_eq!(blocked["already_pending"], true, "{blocked}");
    let msg = blocked["error"].as_str().unwrap();
    assert!(
        msg.contains("An earlier transaction from")
            && msg.contains("still waiting for the network"),
        "{msg}"
    );

    // 4. Release the transaction on the mock RPC -> poller finishes, clears disk record, delivers result.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "Names"),
    );
    release.store(true, Ordering::SeqCst);

    let mut landed = Value::Null;
    for _ in 0..80 {
        let cur = parse(module.wallet_send_status("ws-7"));
        if cur["state"] == "done" {
            landed = cur;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    assert_eq!(landed["state"], "done", "{landed}");
    assert_eq!(landed["tx_hash"], tx_hash);
    assert_eq!(landed["result"]["tx"]["block"], 16500);
    assert!(
        pending_send::load(&dir).is_empty(),
        "pending-sends.json must be cleared once the transaction lands"
    );

    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(addr);
    let _ = server.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_schedule_returns_immediate_schedule_row_with_zero_extra_rpcs() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc.clone());
    let program = module.effective_network().unwrap().program.unwrap();
    let schedule = linear_schedule();
    let s_addr = [0x66u8; 32];
    parse(module.set_accounts(
        &json!([{ "account": format!("Public/{}", names::base58(&[2; 32])), "account_kind": "public", "balance": "5" }]).to_string(),
    ));
    // Exactly ONE getAccountView response: import_schedule must return the full `schedule` row
    // from the state it just decoded without making any extra RPC calls.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, vesting_program::Asset::Native),
    );
    let imported = parse(module.import_schedule(&names::base58(&s_addr)));
    assert_eq!(imported["ok"], true, "{imported}");
    assert_eq!(imported["id"], 0);
    assert_eq!(imported["address_base58"], names::base58(&s_addr));
    let row = &imported["schedule"];
    assert_eq!(
        row["id"], 0,
        "schedule row must be present immediately: {imported}"
    );
    assert_eq!(row["address_base58"], names::base58(&s_addr));
    assert_eq!(row["total"], schedule.total.to_string());
    assert_eq!(row["claimed"], "0");
    assert_eq!(row["mine"]["beneficiary"], true);
    assert_eq!(row["program"], names::base58(&program));
    assert_eq!(row["earlier"], false);
    assert_eq!(rpc.call_count("getAccountView"), 1);
}

#[test]
fn wallet_public_claim_returns_updated_claimable_locked_and_status() {
    let _serial = lock();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vesting-job-j-claim-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut module = Module::new(&dir);
    let alice = hex_id(1);
    let bob = hex_id(2);
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "now": 1_000,
                "accounts": [
                    { "id": alice, "private": false, "balance": "10000" },
                    { "id": bob, "private": false, "balance": "10000" }
                ]
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    // Fully unlocked linear schedule (0..1000 at now=1000).
    let created = parse(
        module.create(
            &json!({
                "creator": alice,
                "beneficiary": bob,
                "token": "LEZ",
                "total": "120",
                "kind": { "type": "linear", "start": 0, "end": 1_000 }
            })
            .to_string(),
        ),
    );
    assert_eq!(created["ok"], true, "{created}");
    let id = created["id"].as_u64().unwrap();
    let claimed = parse(module.claim_public(id));
    assert_eq!(claimed["ok"], true, "{claimed}");
    assert_eq!(claimed["amount"], "120");
    assert_eq!(claimed["claimed_total"], "120");
    assert_eq!(claimed["claimable"], "0");
    assert_eq!(claimed["locked"], "0");
    assert_eq!(claimed["status"], "closed");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn token_setup_plan_uses_minimal_rpc_reads_and_skips_fee_read_when_ready() {
    let _serial = lock();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vesting-job-j-token-setup-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let own = [0x71u8; 32];
    let tok_prog = [0x72u8; 32];
    let tok_def = [0x73u8; 32];
    let owner = [0x74u8; 32];
    let def_b58 = names::base58(&tok_def);

    let net_file = dir.join("net.json");
    std::fs::write(
        &net_file,
        json!({
            "format": "names-network/2", "lez": "0.4", "name": "Local",
            "rpc": "http://127.0.0.1:9", "chain_id": "",
            "programs": {
                "vesting": { "id": names::base58(&own), "floor_block": 1 },
                "token": names::base58(&tok_prog),
                "ata": "6mQ47y5C6cH5a4T2kQ2cN5Q8r3p6L9m2N5p8Q1r4S7t"
            }
        })
        .to_string(),
    )
    .unwrap();
    let rpc = Arc::new(MockRpc::new());
    let mut module = Module::new(&dir);
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(module.configure(
        &json!({
            "signer": "wallet",
            "network_file": net_file.display().to_string(),
            "accounts": [{ "id": names::base58(&owner), "private": false, "balance": "10000000" }]
        })
        .to_string(),
    ));
    assert_eq!(configured["ok"], true, "{configured}");

    // When owner already holds the token: only 3 getAccountView calls (config, definition, owner)
    // and 0 getFeeState calls!
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "Names"),
    );
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 500),
    );
    let ready = parse(module.token_setup_plan(&def_b58));
    assert_eq!(ready["ok"], true, "{ready}");
    assert_eq!(ready["ready"], true, "{ready}");
    assert_eq!(ready["account"], names::base58(&owner));
    assert_eq!(rpc.call_count("getAccountView"), 3);
    assert_eq!(rpc.call_count("getFeeState"), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn job_k_two_owners_in_one_wallet_never_share_fixed_account_and_holdings_lists_both() {
    let _serial = lock();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vesting-job-k-two-owners-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let own = [0x81u8; 32];
    let tok_prog = [0x82u8; 32];
    let tok_def = [0x83u8; 32];
    let owner_d = [0x84u8; 32];
    let owner_r = [0x85u8; 32];
    let def_b58 = names::base58(&tok_def);

    let net_file = dir.join("net.json");
    std::fs::write(
        &net_file,
        json!({
            "format": "names-network/2", "lez": "0.4", "name": "Local",
            "rpc": "http://127.0.0.1:9", "chain_id": "",
            "programs": {
                "vesting": { "id": names::base58(&own), "floor_block": 1 },
                "token": names::base58(&tok_prog),
                "ata": "6mQ47y5C6cH5a4T2kQ2cN5Q8r3p6L9m2N5p8Q1r4S7t"
            }
        })
        .to_string(),
    )
    .unwrap();
    let rpc = Arc::new(MockRpc::new());
    let mut module = Module::new(&dir);
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "network_file": net_file.display().to_string(),
                "accounts": [
                    { "id": names::base58(&owner_d), "private": false, "balance": "10000000" },
                    { "id": names::base58(&owner_r), "private": false, "balance": "10000000" }
                ]
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    let ata_prog = module.effective_network().unwrap().ata_program.unwrap();
    let (ata_d, _) = vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owner_d, tok_def);
    let (ata_r, _) = vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owner_r, tok_def);
    assert_ne!(ata_d, ata_r);

    // 1. D's fixed account holds 250 Names, R's fixed account does not exist yet, neither ordinary
    //    account holds Names. `token_setup_plan` for R must return R's fixed account (ready=false),
    //    NEVER D's fixed account.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "Names"),
    );
    rpc.push_ok("getAccountView", Value::Null); // owner_r ordinary holding: none
    rpc.push_ok("getAccountView", Value::Null); // ata_r holding: does not exist yet
    rpc.push_ok("getAccountView", Value::Null); // owner_d ordinary holding: none
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );
    let plan_r = parse(module.token_setup_plan(
        &json!({ "definition": def_b58, "owner": names::base58(&owner_r) }).to_string(),
    ));
    assert_eq!(plan_r["ok"], true, "{plan_r}");
    assert_eq!(plan_r["ready"], false, "{plan_r}");
    assert_eq!(plan_r["account"], names::base58(&ata_r), "{plan_r}");
    assert_ne!(plan_r["account"], names::base58(&ata_d));
    assert_eq!(plan_r["owner"], names::base58(&owner_r));

    // 2. Once both D's fixed account (250) and R's fixed account (180) exist, `token_holdings()`
    //    returns BOTH fixed accounts, each tagged with its own owner and balance.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog)); // canonical check in token_holdings_rpc
    rpc.push_ok("getAccountView", Value::Null); // owner_d ordinary
    rpc.push_ok("getAccountView", Value::Null); // owner_r ordinary
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 250),
    ); // ata_d holding
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 180),
    ); // ata_r holding
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "Names"),
    ); // definition lookup (once for both ATAs)
    let holdings_reply = parse(module.token_holdings());
    assert_eq!(holdings_reply["ok"], true, "{holdings_reply}");
    let rows = holdings_reply["holdings"].as_array().unwrap();
    assert_eq!(
        rows.len(),
        2,
        "must list both owners' fixed accounts: {rows:?}"
    );
    assert_eq!(rows[0]["account_base58"], names::base58(&ata_d));
    assert_eq!(rows[0]["owner_base58"], names::base58(&owner_d));
    assert_eq!(rows[0]["balance"], "250");
    assert_eq!(rows[0]["is_ata"], true);
    assert_eq!(rows[1]["account_base58"], names::base58(&ata_r));
    assert_eq!(rows[1]["owner_base58"], names::base58(&owner_r));
    assert_eq!(rows[1]["balance"], "180");
    assert_eq!(rows[1]["is_ata"], true);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn job_m_holdings_lists_all_owners_on_first_open_in_bounded_batches_and_setup_plan_returns_fresh_balance(
) {
    let _serial = lock();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vesting-job-m-holdings-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let own = [0x91u8; 32];
    let tok_prog = [0x92u8; 32];
    let tok_names = [0x93u8; 32];
    let tok_extra = [0x94u8; 32];
    let def_names_b58 = names::base58(&tok_names);
    let def_extra_b58 = names::base58(&tok_extra);

    // 6 public owners × 2 known tokens = 12 ATAs (> TOKEN_VIEW_BATCH_SIZE = 10) -> must split into
    // bounded batches of <= 10 views each, with ZERO prior claims and empty `added_tokens`.
    let owners: Vec<[u8; 32]> = (0..6u8).map(|i| [0xA0 + i; 32]).collect();

    let net_file = dir.join("net.json");
    std::fs::write(
        &net_file,
        json!({
            "format": "names-network/2", "lez": "0.4", "name": "Local",
            "rpc": "http://127.0.0.1:9", "chain_id": "",
            "programs": {
                "vesting": { "id": names::base58(&own), "floor_block": 1 },
                "token": names::base58(&tok_prog),
                "ata": "6mQ47y5C6cH5a4T2kQ2cN5Q8r3p6L9m2N5p8Q1r4S7t"
            },
            "tokens": [
                { "symbol": "Names", "name": "Names", "definitionId": def_names_b58, "decimals": 0 },
                { "symbol": "EXTRA", "name": "Extra", "definitionId": def_extra_b58, "decimals": 0 }
            ]
        })
        .to_string(),
    )
    .unwrap();

    // Scripted RPC supporting JSON-RPC batching and recording every batch size.
    struct BatchHoldingsRpc {
        batch_sizes: std::sync::Mutex<Vec<usize>>,
        views: std::collections::BTreeMap<String, Value>,
    }

    impl vesting_sdk::names::Transport for BatchHoldingsRpc {
        fn call(&self, method: &str, params: Value) -> Result<Value, vesting_sdk::names::RpcError> {
            match method {
                "getAccountView" => {
                    let acct = params[0]["account_id"].as_str().unwrap_or("");
                    Ok(self.views.get(acct).cloned().unwrap_or(Value::Null))
                }
                other => Err(vesting_sdk::names::RpcError::Server {
                    code: -32601,
                    message: format!("unexpected method {other}"),
                }),
            }
        }

        fn call_batch(
            &self,
            method: &str,
            params: &[Value],
        ) -> Result<Vec<Value>, vesting_sdk::names::RpcError> {
            assert_eq!(method, "getAccountView");
            self.batch_sizes.lock().unwrap().push(params.len());
            Ok(params
                .iter()
                .map(|p| {
                    let acct = p[0]["account_id"].as_str().unwrap_or("");
                    self.views.get(acct).cloned().unwrap_or(Value::Null)
                })
                .collect())
        }
    }

    let mut module = Module::new(&dir);
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "network_file": net_file.display().to_string(),
                "accounts": owners.iter().map(|o| json!({
                    "id": names::base58(o),
                    "private": false,
                    "balance": "10000000"
                })).collect::<Vec<_>>()
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    let ata_prog = module.effective_network().unwrap().ata_program.unwrap();
    let cfg_addr =
        vesting_program::config_address(&lee_core::account::AccountId::new(own)).into_value();

    let (ata_0, _) =
        vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owners[0], tok_names);
    let (ata_1, _) =
        vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owners[1], tok_names);
    let (ata_2, _) =
        vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owners[2], tok_names);

    let mut views = std::collections::BTreeMap::new();
    views.insert(names::base58(&cfg_addr), config_answer(&own, &tok_prog));
    views.insert(
        def_names_b58.clone(),
        token_definition_answer(&tok_prog, "Names"),
    );
    views.insert(
        def_extra_b58.clone(),
        token_definition_answer(&tok_prog, "Extra"),
    );
    // Owner 5 holds an ordinary Names account (997,872); owners 0, 1, 2 hold fixed Names accounts.
    views.insert(
        names::base58(&owners[5]),
        token_holding_answer(&tok_prog, tok_names, 997_872),
    );
    views.insert(
        names::base58(&ata_0),
        token_holding_answer(&tok_prog, tok_names, 261),
    );
    views.insert(
        names::base58(&ata_1),
        token_holding_answer(&tok_prog, tok_names, 180),
    );
    views.insert(
        names::base58(&ata_2),
        token_holding_answer(&tok_prog, tok_names, 1_001),
    );

    let batch_rpc = Arc::new(BatchHoldingsRpc {
        batch_sizes: std::sync::Mutex::new(Vec::new()),
        views,
    });
    module.set_wallet_rpc(RpcClient::new(batch_rpc.clone()));

    // First call on fresh open (no claims, no added_tokens): must return ordinary holding AND all
    // three fixed accounts, each with its exact owner_base58 and balance, using bounded batches.
    let reply = parse(module.token_holdings());
    assert_eq!(reply["ok"], true, "{reply}");
    let rows = reply["holdings"].as_array().unwrap();
    assert_eq!(
        rows.len(),
        4,
        "must list ordinary + all 3 fixed accounts: {rows:?}"
    );
    let find_acct = |acct: &[u8; 32]| {
        let want = names::base58(acct);
        rows.iter()
            .find(|r| r["account_base58"].as_str() == Some(want.as_str()))
            .cloned()
            .unwrap_or_else(|| panic!("missing account {want} in {rows:?}"))
    };
    let r_ord = find_acct(&owners[5]);
    assert_eq!(r_ord["is_ata"], false);
    assert_eq!(r_ord["balance"], "997872");
    let r_0 = find_acct(&ata_0);
    assert_eq!(r_0["is_ata"], true);
    assert_eq!(r_0["owner_base58"], names::base58(&owners[0]));
    assert_eq!(r_0["balance"], "261");
    let r_1 = find_acct(&ata_1);
    assert_eq!(r_1["is_ata"], true);
    assert_eq!(r_1["owner_base58"], names::base58(&owners[1]));
    assert_eq!(r_1["balance"], "180");
    let r_2 = find_acct(&ata_2);
    assert_eq!(r_2["is_ata"], true);
    assert_eq!(r_2["owner_base58"], names::base58(&owners[2]));
    assert_eq!(r_2["balance"], "1001");

    let sizes = batch_rpc.batch_sizes.lock().unwrap().clone();
    assert!(
        sizes.len() >= 3,
        "expected ordinary batch (6) + 2 bounded ATA batches (10, 2), got {sizes:?}"
    );
    assert!(
        sizes
            .iter()
            .all(|&sz| sz <= names_backend::TOKEN_VIEW_BATCH_SIZE),
        "every batch must stay within TOKEN_VIEW_BATCH_SIZE ({}): {sizes:?}",
        names_backend::TOKEN_VIEW_BATCH_SIZE
    );

    // `token_setup_plan` for owner 0 returns ready=true with its fixed account and fresh balance,
    // and for owner 3 (whose fixed ATA does not exist) returns the wallet's ordinary holding with
    // fresh balance 997,872 (matching the destination rule and Settings -> Tokens).
    let plan_0 = parse(module.token_setup_plan(
        &json!({ "definition": def_names_b58, "owner": names::base58(&owners[0]) }).to_string(),
    ));
    assert_eq!(plan_0["ok"], true, "{plan_0}");
    assert_eq!(plan_0["ready"], true, "{plan_0}");
    assert_eq!(plan_0["account"], names::base58(&ata_0), "{plan_0}");
    assert_eq!(plan_0["is_ata"], true, "{plan_0}");
    assert_eq!(plan_0["balance"], "261", "{plan_0}");
    assert_eq!(plan_0["balance_display"], "261 Names", "{plan_0}");

    let plan_3 = parse(module.token_setup_plan(
        &json!({ "definition": def_names_b58, "owner": names::base58(&owners[3]) }).to_string(),
    ));
    assert_eq!(plan_3["ok"], true, "{plan_3}");
    assert_eq!(plan_3["ready"], true, "{plan_3}");
    assert_eq!(plan_3["account"], names::base58(&owners[5]), "{plan_3}");
    assert_eq!(plan_3["is_ata"], false, "{plan_3}");
    assert_eq!(plan_3["balance"], "997872", "{plan_3}");
    assert_eq!(plan_3["balance_display"], "997,872 Names", "{plan_3}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn job_o_token_setup_plan_simulates_exact_fee_when_requested_and_keeps_fast_path_otherwise() {
    let _serial = lock();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vesting-job-o-setup-fee-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let own = [0x91u8; 32];
    let tok_prog = [0x92u8; 32];
    let tok_def = [0x93u8; 32];
    let owner = [0x94u8; 32];
    let def_b58 = names::base58(&tok_def);

    let net_file = dir.join("net.json");
    std::fs::write(
        &net_file,
        json!({
            "format": "names-network/2", "lez": "0.4", "name": "Local",
            "rpc": "http://127.0.0.1:9", "chain_id": "",
            "programs": {
                "vesting": { "id": names::base58(&own), "floor_block": 1 },
                "token": names::base58(&tok_prog),
                "ata": "6mQ47y5C6cH5a4T2kQ2cN5Q8r3p6L9m2N5p8Q1r4S7t"
            }
        })
        .to_string(),
    )
    .unwrap();
    let rpc = Arc::new(MockRpc::new());
    let mut module = Module::new(&dir);
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "network_file": net_file.display().to_string(),
                "accounts": [{ "id": names::base58(&owner), "private": false, "balance": "10000000" }]
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");

    // Seed the test wallet backend with an exact simulated ATA Create fee (471,224 LEZ).
    if let AppBackend::Wallet(ref mut b) = module.client.as_mut().unwrap().backend_mut() {
        b.set_ata_fee_estimate(Some(vesting_sdk::FeeEstimate {
            fee: 471_224,
            reserve: 587_672,
            payer: FeePayer::Caller,
            available: Some(9_500_000),
            revert_reason: None,
        }));
    }

    // 1. Background destination check (`simulate` omitted / false): skips simulation, uses calibrated head-base-fee estimate.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "Names"),
    );
    rpc.push_ok("getAccountView", Value::Null); // owner ordinary holding
    rpc.push_ok("getAccountView", Value::Null); // fixed ATA holding
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );
    let fast = parse(module.token_setup_plan(
        &json!({ "definition": def_b58, "owner": names::base58(&owner) }).to_string(),
    ));
    assert_eq!(fast["ok"], true, "{fast}");
    assert_eq!(fast["ready"], false, "{fast}");
    assert_eq!(fast["fee_simulated"], false, "{fast}");
    assert_eq!(fast["setup_fee"], "471224", "{fast}");
    assert_eq!(fast["setup_reserve"], "587672", "{fast}");

    // 2. Interactive sheet (`simulate: true`): runs exact dry run and reports `fee_simulated: true`.
    rpc.push_ok("getAccountView", config_answer(&own, &tok_prog));
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "Names"),
    );
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok("getAccountView", Value::Null);
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 10, "base_fee_stor": 10 } }),
    );
    let exact = parse(
        module.token_setup_plan(
            &json!({ "definition": def_b58, "owner": names::base58(&owner), "simulate": true })
                .to_string(),
        ),
    );
    assert_eq!(exact["ok"], true, "{exact}");
    assert_eq!(exact["ready"], false, "{exact}");
    assert_eq!(exact["fee_simulated"], true, "{exact}");
    assert_eq!(exact["setup_fee"], "471224", "{exact}");
    assert_eq!(exact["setup_fee_display"], "471,224 LEZ", "{exact}");
    assert_eq!(exact["setup_reserve"], "587672", "{exact}");
    assert_eq!(exact["fee_payer_balance"], "9500000", "{exact}");
    assert_eq!(exact["covered"], true, "{exact}");

    let _ = std::fs::remove_dir_all(&dir);
}

fn names_ata_token_module(
    rpc: Arc<MockRpc>,
    program: [u8; 32],
    token_program: [u8; 32],
) -> (Module, PathBuf, [u8; 32]) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vesting-job-p-names-ata-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let net_file = dir.join("net.json");
    let ata_b58 = "6mQ47y5C6cH5a4T2kQ2cN5Q8r3p6L9m2N5p8Q1r4S7t";
    std::fs::write(
        &net_file,
        json!({
            "format": "names-network/2", "lez": "0.4", "name": "Local",
            "rpc": "http://127.0.0.1:9", "chain_id": "",
            "programs": {
                "vesting": { "id": names::base58(&program), "floor_block": 1 },
                "token": names::base58(&token_program),
                "ata": ata_b58
            }
        })
        .to_string(),
    )
    .unwrap();
    let mut module = Module::new(&dir);
    module.set_chain_client(RpcClient::new(rpc));
    let configured = parse(
        module.configure(
            &json!({
                "signer": "names",
                "network_file": net_file.display().to_string(),
            })
            .to_string(),
        ),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    let ata_prog = module.effective_network().unwrap().ata_program.unwrap();
    (module, dir, ata_prog)
}

#[test]
fn job_p_names_claim_call_for_owner_with_existing_fixed_account_returns_fixed_dest() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let program = [0x91u8; 32];
    let tok_prog = [0x92u8; 32];
    let tok_def = [0x93u8; 32];
    let creator = [0x11u8; 32];
    let owner = [0x22u8; 32];
    let other_shared = [0x23u8; 32];
    let sched_addr = [0x44u8; 32];

    let (mut module, dir, ata_prog) = names_ata_token_module(rpc.clone(), program, tok_prog);
    let (ata, _) = vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owner, tok_def);
    let ata_b58 = names::base58(&ata);
    let other_b58 = names::base58(&other_shared);

    assert_eq!(
        parse(
            module.set_accounts(
                &json!([
                    { "account": format!("Public/{}", names::base58(&owner)), "account_kind": "public", "balance": "5000000" },
                    { "account": format!("Public/{}", other_b58), "account_kind": "public", "balance": "5000000" },
                ])
                .to_string(),
            )
        )["ok"],
        true
    );

    let asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(tok_prog),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    let schedule = vesting_core::create(
        vesting_core::CreateParams::linear(creator, owner, tok_def, 1_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;

    // Import schedule: state_of + canonical config (cached afterwards).
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset.clone()),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    assert_eq!(
        parse(module.import_schedule(&hex::encode(sched_addr)))["ok"],
        true
    );

    // 1. Check claim via claim_call_to passing the beneficiary's existing fixed account directly.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset.clone()),
    ); // self.schedule(0)
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset.clone()),
    ); // backend.claim_call_to state_of
    rpc.push_ok("getAccountView", clock_answer(500));
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 250), // fixed ATA already exists!
    );
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "Names"),
    );
    let via_to = parse(module.claim_call_to(0, &format!("Public/{ata_b58}")));
    assert_eq!(via_to["ok"], true, "{via_to}");
    assert_ne!(via_to["needs_holding"], true, "{via_to}");
    assert_eq!(via_to["to"], format!("Public/{ata_b58}"), "{via_to}");
    assert_eq!(via_to["to_hex"], hex::encode(ata), "{via_to}");
    assert_eq!(via_to["ata_account"], ata_b58, "{via_to}");
    assert_eq!(via_to["ata_account_hex"], hex::encode(ata), "{via_to}");
    let bytes = hex::decode(via_to["instruction_hex"].as_str().unwrap()).unwrap();
    let vesting_program::Instruction::ClaimAsOf { to, to_private, .. } =
        borsh::from_slice(&bytes).unwrap()
    else {
        panic!("expected ClaimAsOf");
    };
    assert_eq!(to.into_value(), ata);
    assert!(!to_private);

    // 2. Check claim via claim_call (NO receiver) resolves to the existing fixed account by rule.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset.clone()),
    ); // self.schedule(0)
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset.clone()),
    ); // backend.claim_call_to state_of
    rpc.push_ok("getAccountView", clock_answer(500));
    rpc.push_ok("getAccountView", Value::Null); // owner has no ordinary holding
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 250), // fixed ATA exists
    );
    let via_default = parse(module.claim_call(0));
    assert_eq!(via_default["ok"], true, "{via_default}");
    assert_ne!(via_default["needs_holding"], true, "{via_default}");
    assert_eq!(
        via_default["to"],
        format!("Public/{ata_b58}"),
        "{via_default}"
    );
    assert_eq!(via_default["to_hex"], hex::encode(ata), "{via_default}");
    assert_eq!(via_default["ata_account"], ata_b58, "{via_default}");

    // 3. Check claim via claim_call (NO receiver) when fixed ATA does NOT exist yet, but another
    //    shared ordinary account ALREADY holds the token: picks that ordinary account by rule.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset.clone()),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    rpc.push_ok("getAccountView", clock_answer(500));
    rpc.push_ok("getAccountView", Value::Null); // owner ordinary holding: none
    rpc.push_ok("getAccountView", Value::Null); // fixed ATA: does not exist
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 100), // other_shared holds the token
    );
    let via_ordinary = parse(module.claim_call(0));
    assert_eq!(via_ordinary["ok"], true, "{via_ordinary}");
    assert_ne!(via_ordinary["needs_holding"], true, "{via_ordinary}");
    assert_eq!(
        via_ordinary["to"],
        format!("Public/{other_b58}"),
        "{via_ordinary}"
    );
    assert_eq!(
        via_ordinary["to_hex"],
        hex::encode(other_shared),
        "{via_ordinary}"
    );
    assert!(via_ordinary["ata_account"].is_null(), "{via_ordinary}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn job_p_names_second_claim_after_setup_works_from_fresh_check_claim() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let program = [0x91u8; 32];
    let tok_prog = [0x92u8; 32];
    let tok_def = [0x94u8; 32];
    let creator = [0x11u8; 32];
    let owner = [0x22u8; 32];
    let sched_addr = [0x45u8; 32];

    let (mut module, dir, ata_prog) = names_ata_token_module(rpc.clone(), program, tok_prog);
    let (ata, _) = vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owner, tok_def);
    let ata_b58 = names::base58(&ata);

    assert_eq!(
        parse(
            module.set_accounts(
                &json!([
                    { "account": format!("Public/{}", names::base58(&owner)), "account_kind": "public", "balance": "5000000" },
                ])
                .to_string(),
            )
        )["ok"],
        true
    );

    let asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(tok_prog),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    let schedule1 = vesting_core::create(
        vesting_core::CreateParams::linear(creator, owner, tok_def, 1_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;

    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule1, asset.clone()),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    assert_eq!(
        parse(module.import_schedule(&hex::encode(sched_addr)))["ok"],
        true
    );

    // Step 1: Before set-up, Check claim asks to set up the fixed account.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule1, asset.clone()),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule1, asset.clone()),
    );
    rpc.push_ok("getAccountView", clock_answer(300));
    rpc.push_ok("getAccountView", Value::Null); // owner holding: none
    rpc.push_ok("getAccountView", Value::Null); // fixed ATA: does not exist
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );
    rpc.push_ok(
        "getAccountView",
        token_definition_answer(&tok_prog, "Names"),
    );
    let setup = parse(module.claim_call(0));
    assert_eq!(setup["ok"], true, "{setup}");
    assert_eq!(setup["needs_holding"], true, "{setup}");
    assert_eq!(setup["needs_ata"], true, "{setup}");
    assert_eq!(setup["ata_account"], ata_b58, "{setup}");

    // Step 2: Set-up landed (ATA exists at 0 balance); first claim goes through.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule1, asset.clone()),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule1, asset.clone()),
    );
    rpc.push_ok("getAccountView", clock_answer(300));
    rpc.push_ok("getAccountView", Value::Null); // owner holding: none
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 0), // fixed ATA now exists
    );
    let first_claim = parse(module.claim_call(0));
    assert_eq!(first_claim["ok"], true, "{first_claim}");
    assert_ne!(first_claim["needs_holding"], true, "{first_claim}");
    assert_eq!(first_claim["amount"], "300", "{first_claim}");
    assert_eq!(
        first_claim["to"],
        format!("Public/{ata_b58}"),
        "{first_claim}"
    );

    // Step 3: After first claim landed (claimed = 300, ATA balance = 300), a fresh Check claim
    // later (time = 800, claimable = 500) works both via claim_call_to(ATA) and claim_call().
    let mut schedule2 = schedule1;
    schedule2.claimed = 300;
    schedule2.last_time = 300;
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule2, asset.clone()),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule2, asset.clone()),
    );
    rpc.push_ok("getAccountView", clock_answer(800));
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 300),
    );
    let second_via_to = parse(module.claim_call_to(0, &format!("Public/{ata_b58}")));
    assert_eq!(second_via_to["ok"], true, "{second_via_to}");
    assert_eq!(second_via_to["amount"], "500", "{second_via_to}");
    assert_eq!(
        second_via_to["to"],
        format!("Public/{ata_b58}"),
        "{second_via_to}"
    );
    assert_eq!(second_via_to["ata_account"], ata_b58, "{second_via_to}");

    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule2, asset.clone()),
    );
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule2, asset),
    );
    rpc.push_ok("getAccountView", clock_answer(800));
    rpc.push_ok("getAccountView", Value::Null); // owner holding: none
    rpc.push_ok(
        "getAccountView",
        token_holding_answer(&tok_prog, tok_def, 300),
    );
    let second_via_default = parse(module.claim_call(0));
    assert_eq!(second_via_default["ok"], true, "{second_via_default}");
    assert_eq!(second_via_default["amount"], "500", "{second_via_default}");
    assert_eq!(
        second_via_default["to"],
        format!("Public/{ata_b58}"),
        "{second_via_default}"
    );
    assert_eq!(
        second_via_default["ata_account"], ata_b58,
        "{second_via_default}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn job_p_names_claim_call_to_other_owners_fixed_account_is_refused() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let program = [0x91u8; 32];
    let tok_prog = [0x92u8; 32];
    let tok_def = [0x95u8; 32];
    let creator = [0x11u8; 32];
    let owner_a = [0x22u8; 32];
    let owner_b = [0x33u8; 32];
    let unshared_owner = [0x34u8; 32];
    let sched_addr = [0x46u8; 32];

    let (mut module, dir, ata_prog) = names_ata_token_module(rpc.clone(), program, tok_prog);
    let (ata_b, _) = vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owner_b, tok_def);
    let (ata_unshared, _) =
        vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, unshared_owner, tok_def);

    // Both owner_a (beneficiary) and owner_b are shared, yet owner_b's fixed account is NOT
    // owner_a's fixed account and is NOT itself a shared public account -> must be refused!
    assert_eq!(
        parse(
            module.set_accounts(
                &json!([
                    { "account": format!("Public/{}", names::base58(&owner_a)), "account_kind": "public", "balance": "5000000" },
                    { "account": format!("Public/{}", names::base58(&owner_b)), "account_kind": "public", "balance": "5000000" },
                ])
                .to_string(),
            )
        )["ok"],
        true
    );

    let asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(tok_prog),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    let schedule = vesting_core::create(
        vesting_core::CreateParams::linear(creator, owner_a, tok_def, 1_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;

    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset.clone()),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    assert_eq!(
        parse(module.import_schedule(&hex::encode(sched_addr)))["ok"],
        true
    );

    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset.clone()),
    );
    let refused_other_shared =
        parse(module.claim_call_to(0, &format!("Public/{}", names::base58(&ata_b))));
    assert_eq!(refused_other_shared["ok"], false, "{refused_other_shared}");
    assert!(
        refused_other_shared["error"]
            .as_str()
            .unwrap_or("")
            .contains("hasn't been shared with Vest"),
        "{refused_other_shared}"
    );

    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    let refused_other_unshared =
        parse(module.claim_call_to(0, &format!("Public/{}", names::base58(&ata_unshared))));
    assert_eq!(
        refused_other_unshared["ok"], false,
        "{refused_other_unshared}"
    );
    assert!(
        refused_other_unshared["error"]
            .as_str()
            .unwrap_or("")
            .contains("hasn't been shared with Vest"),
        "{refused_other_unshared}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn job_p_names_claim_call_to_unshared_ordinary_account_is_refused() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let program = [0x91u8; 32];
    let tok_prog = [0x92u8; 32];
    let tok_def = [0x96u8; 32];
    let creator = [0x11u8; 32];
    let owner = [0x22u8; 32];
    let unshared_ordinary = [0xeeu8; 32];
    let sched_addr = [0x47u8; 32];

    let (mut module, dir, ata_prog) = names_ata_token_module(rpc.clone(), program, tok_prog);
    let (owner_ata, _) = vesting_sdk::lez::derive_token_account(ata_prog, tok_prog, owner, tok_def);

    assert_eq!(
        parse(
            module.set_accounts(
                &json!([
                    { "account": format!("Public/{}", names::base58(&owner)), "account_kind": "public", "balance": "5000000" },
                ])
                .to_string(),
            )
        )["ok"],
        true
    );

    let asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(tok_prog),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    let schedule = vesting_core::create(
        vesting_core::CreateParams::linear(creator, owner, tok_def, 1_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;

    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset.clone()),
    );
    rpc.push_ok("getAccountView", config_answer(&program, &tok_prog));
    assert_eq!(
        parse(module.import_schedule(&hex::encode(sched_addr)))["ok"],
        true
    );

    // 1. Unshared ordinary account is refused.
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset.clone()),
    );
    let refused =
        parse(module.claim_call_to(0, &format!("Public/{}", names::base58(&unshared_ordinary))));
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap_or("")
            .contains("hasn't been shared with Vest"),
        "{refused}"
    );

    // 2. If the beneficiary itself is NOT shared, even the beneficiary's own fixed ATA is refused.
    assert_eq!(parse(module.set_accounts("[]"))["ok"], true);
    rpc.push_ok(
        "getAccountView",
        schedule_answer(&program, &schedule, asset),
    );
    let refused_unshared_ben =
        parse(module.claim_call_to(0, &format!("Public/{}", names::base58(&owner_ata))));
    assert_eq!(refused_unshared_ben["ok"], false, "{refused_unshared_ben}");
    assert!(
        refused_unshared_ben["error"]
            .as_str()
            .unwrap_or("")
            .contains("hasn't been shared with Vest"),
        "{refused_unshared_ben}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn job_t_item11_failed_wallet_open_does_not_stick_in_wallet_mode() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = names_module(rpc);
    let dir = module.dir.clone();
    module.set_expected_wallet_password(Some("correct-secret".into()));

    // Attempting to open a wallet folder from Names/read-only mode with the wrong password fails
    // and must NOT persist `signer = "wallet"` or leave `wallet_open` / `wallet_locked` true.
    let failed = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "wallet_dir": dir.join("missing-wallet").display().to_string(),
                "password": "wrong-password"
            })
            .to_string(),
        ),
    );
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(failed["signer"], "names", "{failed}");
    assert_eq!(failed["wallet_open"], false, "{failed}");
    assert_eq!(failed["wallet_locked"], false, "{failed}");

    let settings = parse(module.settings());
    assert_eq!(settings["signer"], "names", "{settings}");
    assert_eq!(settings["wallet_open"], false, "{settings}");
    assert_eq!(settings["wallet_locked"], false, "{settings}");
    assert_eq!(settings["settings"]["wallet_dir"], "", "{settings}");
}

#[test]
fn job_t_item13_test_temp_dirs_are_removed_on_drop() {
    let _serial = lock();
    let dir = {
        let module = fresh(500, 0);
        let d = module.dir.clone();
        assert!(d.exists(), "temp dir must exist while Module is alive");
        d
    };
    assert!(
        !dir.exists(),
        "vesting-module-* temp dir must be removed when Module drops: {}",
        dir.display()
    );
}

#[test]
fn item_a2_claim_finality_fallback_tracks_claimed_seen_block_until_6_deep() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let program = [0x91u8; 32];
    let tok_prog = [0x92u8; 32];
    let creator = [0x11u8; 32];
    let beneficiary = [0x22u8; 32];
    let sched_addr = [0x51u8; 32];

    let (mut module, dir, _ata_prog) = names_ata_token_module(rpc.clone(), program, tok_prog);
    assert_eq!(
        parse(
            module.set_accounts(
                &json!([{
                    "account": format!("Public/{}", names::base58(&beneficiary)),
                    "account_kind": "public",
                    "balance": "5000000"
                }])
                .to_string(),
            )
        )["ok"],
        true
    );

    let mut schedule = vesting_core::create(
        vesting_core::CreateParams::linear(creator, beneficiary, [0u8; 32], 1_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;
    schedule.claimed = 1_000;
    let mut nonce_536 = [0u8; 32];
    nonce_536[0..3].copy_from_slice(b"sdk");
    nonce_536[24..32].copy_from_slice(&536u64.to_le_bytes());
    let sched_state = vesting_program::ScheduleState {
        version: 1,
        nonce: nonce_536,
        asset: vesting_program::Asset::Native,
        schedule: Some(schedule.clone()),
        float: 0,
        per_claim: 0,
        pending: None,
    };

    let sched_state_bytes = borsh::to_vec(&sched_state).unwrap();
    let sched_view = json!({
        "data": { "actor_states": { names::base58(&program): sched_state_bytes } }
    });
    rpc.push_ok("getAccountView", sched_view.clone());
    assert_eq!(
        parse(module.import_schedule(&hex::encode(sched_addr)))["ok"],
        true
    );

    // Persist a scan state where claimed=1000 was first observed at block 17053 and tip is 17057
    // (only 4 blocks deep, NO persisted pending_names_request record).
    let net = module.effective_network().unwrap();
    let mut scan_state =
        discover::ScanState::fresh_in_zone(&net.chain_id, &net.zone_id, &program, 1);
    scan_state.last_block = Some(17_057);
    scan_state.tip = 17_057;
    let known = discover::known_of(&sched_state, 17_053).expect("known_of");
    assert_eq!(known.chain_id, Some(536));
    assert_eq!(known.claimed_seen_block, Some(17_053));
    scan_state
        .schedules
        .insert(names::base58(&sched_addr), known);
    scan_state.save(&module.dir).unwrap();

    // 1. At tip 17057 (4 of 6 blocks): list() reports claim_not_final = true with claimed_block = 17053.
    rpc.push_ok("getAccountView", clock_answer(2_000));
    rpc.push_ok("getAccountView", sched_view.clone());
    let listed_4 = parse(module.list());
    assert_eq!(listed_4["ok"], true, "{listed_4}");
    let row_4 = listed_4["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["address"] == hex::encode(sched_addr))
        .expect("schedule row present");
    assert_eq!(row_4["claimed_block"], 17_053, "{row_4}");
    assert_eq!(row_4["chain_tip"], 17_057, "{row_4}");
    assert_eq!(row_4["claim_confirmations"], 4, "{row_4}");
    assert_eq!(row_4["claim_finality_depth"], 6, "{row_4}");
    assert_eq!(row_4["claim_not_final"], true, "{row_4}");
    assert_eq!(row_4["chain_id"], 536, "{row_4}");

    // 2. Once chain advances to tip 17059 (6 blocks unchanged): claim_not_final flips to false.
    scan_state.tip = 17_059;
    scan_state.last_block = Some(17_059);
    scan_state.save(&module.dir).unwrap();

    rpc.push_ok("getAccountView", clock_answer(2_000));
    rpc.push_ok("getAccountView", sched_view);
    let listed_6 = parse(module.list());
    assert_eq!(listed_6["ok"], true, "{listed_6}");
    let row_6 = listed_6["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["address"] == hex::encode(sched_addr))
        .expect("schedule row present");
    assert_eq!(row_6["claimed_block"], 17_053, "{row_6}");
    assert_eq!(row_6["chain_tip"], 17_059, "{row_6}");
    assert_eq!(row_6["claim_confirmations"], 6, "{row_6}");
    assert_eq!(row_6["claim_not_final"], false, "{row_6}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn item_b_chain_id_from_nonce_and_two_signers_see_same_chain_id() {
    let _serial = lock();

    // 1. Unit check of chain_id_from_nonce: bytes 25..32 of ScheduleState == nonce[24..32] LE u64.
    let mut nonce_536 = [0u8; 32];
    nonce_536[0..3].copy_from_slice(b"sdk");
    nonce_536[24..32].copy_from_slice(&536u64.to_le_bytes());
    assert_eq!(discover::chain_id_from_nonce(&nonce_536), Some(536));

    let mut nonce_785 = [0u8; 32];
    nonce_785[0..16].copy_from_slice(b"0123456789abcdef");
    nonce_785[24..32].copy_from_slice(&785u64.to_le_bytes());
    assert_eq!(discover::chain_id_from_nonce(&nonce_785), Some(785));

    let random_nonce = [0xabu8; 32];
    assert_eq!(discover::chain_id_from_nonce(&random_nonce), None);

    // Helper encoding a ScheduleState with a chosen nonce (bytes 1..33).
    let schedule_with_nonce = |prog: &[u8; 32], s: &vesting_core::Schedule, nonce: [u8; 32]| {
        let state = vesting_program::ScheduleState {
            version: 1,
            nonce,
            asset: vesting_program::Asset::Native,
            schedule: Some(s.clone()),
            float: 0,
            per_claim: 0,
            pending: None,
        };
        let bytes = borsh::to_vec(&state).unwrap();
        // Verify on-chain byte layout: bytes 25..33 carry the LE u64 when nonce[16..24] == 0.
        if nonce[16..24] == [0u8; 8] {
            let from_bytes = u64::from_le_bytes(bytes[25..33].try_into().unwrap());
            assert_eq!(Some(from_bytes), discover::chain_id_from_nonce(&nonce));
        }
        json!({
            "data": { "actor_states": { names::base58(prog): bytes } }
        })
    };

    let program = [0x91u8; 32];
    let tok_prog = [0x92u8; 32];
    let creator = [0x11u8; 32];
    let signer_a = [0x22u8; 32];
    let signer_b = [0x33u8; 32];
    let other_addr = [0x61u8; 32];
    let shared_addr = [0x62u8; 32];
    let random_addr = [0x63u8; 32];

    let sched_other = vesting_core::create(
        vesting_core::CreateParams::linear(creator, signer_a, [0u8; 32], 500, 0, 1_000),
        0,
    )
    .unwrap()
    .0;
    let sched_shared = vesting_core::create(
        vesting_core::CreateParams::linear(creator, signer_a, [0u8; 32], 1_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;

    // Signer 1 learns `other_addr` (local 0) first, then `shared_addr` (local 1, chain_id 785)
    // and `random_addr` (local 2, random nonce -> chain_id null).
    let rpc1 = Arc::new(MockRpc::new());
    let (mut mod1, dir1, _) = names_ata_token_module(rpc1.clone(), program, tok_prog);
    assert_eq!(
        parse(mod1.set_accounts(
            &json!([{ "account": format!("Public/{}", names::base58(&signer_a)), "account_kind": "public" }]).to_string()
        ))["ok"],
        true
    );
    rpc1.push_ok(
        "getAccountView",
        schedule_with_nonce(&program, &sched_other, nonce_536),
    );
    let imp1_other = parse(mod1.import_schedule(&hex::encode(other_addr)));
    assert_eq!(imp1_other["ok"], true, "{imp1_other}");
    assert_eq!(imp1_other["id"], 0);
    assert_eq!(imp1_other["chain_id"], 536);

    rpc1.push_ok(
        "getAccountView",
        schedule_with_nonce(&program, &sched_shared, nonce_785),
    );
    let imp1_shared = parse(mod1.import_schedule(&hex::encode(shared_addr)));
    assert_eq!(imp1_shared["ok"], true, "{imp1_shared}");
    assert_eq!(imp1_shared["id"], 1);
    assert_eq!(imp1_shared["chain_id"], 785);

    rpc1.push_ok(
        "getAccountView",
        schedule_with_nonce(&program, &sched_shared, random_nonce),
    );
    let imp1_rand = parse(mod1.import_schedule(&hex::encode(random_addr)));
    assert_eq!(imp1_rand["ok"], true, "{imp1_rand}");
    assert_eq!(imp1_rand["id"], 2);
    assert!(
        imp1_rand["chain_id"].is_null(),
        "random nonce must not leak local id: {imp1_rand}"
    );

    // Signer 2 learns ONLY `shared_addr` (so its local id is 0, while chain_id is STILL 785!).
    let rpc2 = Arc::new(MockRpc::new());
    let (mut mod2, dir2, _) = names_ata_token_module(rpc2.clone(), program, tok_prog);
    assert_eq!(
        parse(mod2.set_accounts(
            &json!([{ "account": format!("Public/{}", names::base58(&signer_b)), "account_kind": "public" }]).to_string()
        ))["ok"],
        true
    );
    rpc2.push_ok(
        "getAccountView",
        schedule_with_nonce(&program, &sched_shared, nonce_785),
    );
    let imp2_shared = parse(mod2.import_schedule(&hex::encode(shared_addr)));
    assert_eq!(imp2_shared["ok"], true, "{imp2_shared}");
    assert_eq!(imp2_shared["id"], 0);
    assert_eq!(imp2_shared["chain_id"], 785);

    // Both signers' list() rows emit identical chain_id 785 for `shared_addr` despite different local ids (1 vs 0).
    rpc1.push_ok("getAccountView", clock_answer(500));
    rpc1.push_ok(
        "getAccountView",
        schedule_with_nonce(&program, &sched_other, nonce_536),
    );
    rpc1.push_ok(
        "getAccountView",
        schedule_with_nonce(&program, &sched_shared, nonce_785),
    );
    rpc1.push_ok(
        "getAccountView",
        schedule_with_nonce(&program, &sched_shared, random_nonce),
    );
    let list1 = parse(mod1.list());
    assert_eq!(list1["ok"], true, "{list1}");
    let row1_shared = list1["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["address"] == hex::encode(shared_addr))
        .expect("signer1 shared row");
    let row1_rand = list1["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["address"] == hex::encode(random_addr))
        .expect("signer1 random row");

    rpc2.push_ok("getAccountView", clock_answer(500));
    rpc2.push_ok(
        "getAccountView",
        schedule_with_nonce(&program, &sched_shared, nonce_785),
    );
    let list2 = parse(mod2.list());
    assert_eq!(list2["ok"], true, "{list2}");
    let row2_shared = list2["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["address"] == hex::encode(shared_addr))
        .expect("signer2 shared row");

    assert_ne!(row1_shared["id"], row2_shared["id"]);
    assert_eq!(row1_shared["chain_id"], 785, "{row1_shared}");
    assert_eq!(row2_shared["chain_id"], 785, "{row2_shared}");
    assert!(
        row1_rand["chain_id"].is_null(),
        "unknown chain_id must remain null: {row1_rand}"
    );

    let _ = std::fs::remove_dir_all(&dir1);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn item_c_detach_stuck_send_unlocks_app_persists_blocks_duplicate_and_delivers_on_land() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = fresh(500, 0);
    let signer = [0x31u8; 32];
    let signer_b58 = names::base58(&signer);
    module.set_wallet_rpc(RpcClient::new(rpc.clone()));
    assert_eq!(
        parse(module.create(&create_row("1000", linear(0, 1000))))["ok"],
        true
    );

    let tx_hash = "deadbeef0123456789abcdef0123456789abcdef0123456789abcdef01234567".to_string();
    let job_id = "ws-stuck-1".to_string();

    // Persist matching PendingSend record and seed an in-flight WalletSendJob.
    pending_send::upsert(
        &module.dir,
        pending_send::PendingSend {
            job_id: job_id.clone(),
            kind: "claim".into(),
            schedule_id: Some(0),
            signer: signer_b58.clone(),
            nonce: Some(5),
            tx_hash: tx_hash.clone(),
            submitted_at: 1_700_000_000_000,
            detached: false,
            ..pending_send::PendingSend::default()
        },
    )
    .unwrap();
    let job_state = Arc::new(std::sync::Mutex::new(WalletSendState::Running {
        step: None,
        steps: None,
        step_label: None,
        tx_hash: Some(tx_hash.clone()),
        signer: Some(signer_b58.clone()),
        nonce: Some(5),
        submitted_at: Some(1_700_000_000_000),
        included_block: None,
        confirmations: None,
        reorged_from: None,
        needs_chain_refresh: false,
    }));
    module.wallet_send_jobs.insert(
        job_id.clone(),
        WalletSendJob {
            kind: "claim".into(),
            schedule_id: Some(0),
            action_key: "claim:0:".into(),
            signer: Some(signer_b58.clone()),
            definition: None,
            owner: None,
            account: None,
            token_label: None,
            started_ms: 1_700_000_000_000,
            state: job_state.clone(),
            refreshed_parent: false,
            detached: false,
            detached_delivered: false,
        },
    );

    // 1. While attached: blocks network/signer configure and reports running.
    assert!(module.wallet_send_running());
    let blocked_cfg = parse(module.configure(r#"{"rpc":"http://127.0.0.1:19"}"#));
    assert_eq!(blocked_cfg["ok"], false, "{blocked_cfg}");
    assert!(
        blocked_cfg["error"]
            .as_str()
            .unwrap_or("")
            .contains("still being sent"),
        "{blocked_cfg}"
    );

    // 2. Detach ("Stop waiting here"): unlocks app, persists detached=true, hides from active poll.
    let detached = parse(module.wallet_send_status(&format!("detach:{job_id}")));
    assert_eq!(detached["ok"], true, "{detached}");
    assert_eq!(detached["detached"], true, "{detached}");
    assert!(!module.wallet_send_running());
    assert_eq!(parse(module.wallet_send_status(""))["state"], "idle");
    let on_disk = pending_send::load(&module.dir);
    assert_eq!(on_disk.len(), 1);
    assert!(on_disk[0].detached, "detached flag must persist on disk");

    // App is now unlocked for signer/network configure!
    let unlocked_cfg = parse(module.configure(r#"{"rpc":"http://127.0.0.1:19"}"#));
    assert_eq!(unlocked_cfg["ok"], true, "{unlocked_cfg}");

    // 3. Same action on the same schedule is STILL blocked while signer nonce has not advanced.
    rpc.push_ok("getAccountView", json!({ "data": { "nonce": 5 } }));
    let dup = parse(module.wallet_send_start("claim", r#"{"id":"0"}"#));
    assert_eq!(dup["ok"], false, "{dup}");
    assert_eq!(dup["detached_blocked"], true, "{dup}");
    assert!(
        dup["error"]
            .as_str()
            .unwrap_or("")
            .contains("already has a transaction waiting"),
        "{dup}"
    );

    // 4. Once signer's on-chain nonce advances past 5 (e.g. nonce=6), is_detached_nonce_used -> true.
    rpc.push_ok("getAccountView", json!({ "data": { "nonce": 6 } }));
    assert!(module.is_detached_nonce_used(Some(&signer_b58), Some(5)));

    // 5. Detached poll sees running job while still in flight, then delivers result once it lands!
    let det_running = parse(module.wallet_send_status("detached"));
    assert_eq!(det_running["ok"], true, "{det_running}");
    assert_eq!(det_running["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(det_running["jobs"][0]["state"], "running");

    *job_state.lock().unwrap() = WalletSendState::Done(json!({
        "ok": true,
        "amount": "100",
        "amount_display": "100 LEZ",
        "tx": { "hash": tx_hash }
    }));
    let det_done = parse(module.wallet_send_status("detached"));
    assert_eq!(det_done["ok"], true, "{det_done}");
    assert_eq!(det_done["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(det_done["jobs"][0]["state"], "done");
    assert_eq!(det_done["jobs"][0]["result"]["amount_display"], "100 LEZ");

    // Delivered once; subsequent detached poll has empty list.
    let det_after = parse(module.wallet_send_status("detached"));
    assert_eq!(det_after["jobs"].as_array().unwrap().len(), 0);
}

#[test]
fn public_token_claim_fee_estimate_covers_post_v06_cost() {
    // Post-V-06 floor from `docs/COSTS.md` (2026-12-14 `Ag79c…` + `FWX7CE…`) and the 2026-12-16
    // V-06 side-by-side measurement (`FIX-REPORT.md` §5, image `7c29037c`):
    // - pre-fix testnet max token claim: 107,287 cycles, 774 wire bytes
    // - worst-case V-06 delta (clock Claim 133,801 -> 180,352): +46,551 cycles (+0 bytes)
    // - fee-sponsor overhead (`Ag79c…` Create with sponsor 196,744 - linear 189,164): +7,580 cycles
    const PRE_FIX_MAX_CYCLES: u128 = 107_287;
    const V06_MAX_DELTA_CYCLES: u128 = 46_551;
    const SPONSOR_DELTA_CYCLES: u128 = 196_744 - 189_164;
    const MEASURED_WIRE_BYTES: u128 = 774;

    let token = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new([0x61; 32]),
        definition: lee_core::account::AccountId::new([0x62; 32]),
    };
    let exec = names_backend::MEASURED_BASE_FEE_EXEC;
    let stor = names_backend::MEASURED_BASE_FEE_STOR;

    let (no_float_fee, no_float_reserve) =
        names_backend::estimate_public_claim_fee(&token, false, false, exec, stor);
    let min_no_float_fee =
        (PRE_FIX_MAX_CYCLES + V06_MAX_DELTA_CYCLES) * exec + MEASURED_WIRE_BYTES * stor;
    assert!(
        no_float_fee >= min_no_float_fee,
        "non-float token claim fee {no_float_fee} dropped below post-V-06 floor {min_no_float_fee}"
    );
    assert_eq!(no_float_fee, 154_000 * exec + 880 * stor);
    assert_eq!(
        no_float_reserve,
        (154_000 + 154_000 / 4) * exec + 880 * stor
    );

    let (float_fee, float_reserve) =
        names_backend::estimate_public_claim_fee(&token, true, false, exec, stor);
    let min_float_fee = (PRE_FIX_MAX_CYCLES + SPONSOR_DELTA_CYCLES + V06_MAX_DELTA_CYCLES) * exec
        + MEASURED_WIRE_BYTES * stor;
    assert!(
        float_fee >= min_float_fee,
        "float token claim fee {float_fee} dropped below post-V-06 floor {min_float_fee}"
    );
    assert_eq!(float_fee, 162_000 * exec + 950 * stor);
    assert_eq!(float_reserve, (162_000 + 162_000 / 4) * exec + 950 * stor);
    assert!(float_fee > no_float_fee);
    assert!(float_reserve > no_float_reserve);

    // Native and milestone figures remain unchanged.
    assert_eq!(
        names_backend::estimate_public_claim_fee(
            &vesting_program::Asset::Native,
            false,
            false,
            exec,
            stor
        ),
        (
            58_462 * exec + 709 * stor,
            (58_462 + 58_462_u128.div_ceil(4)) * exec + 709 * stor
        ),
    );
    assert_eq!(
        names_backend::estimate_public_claim_fee(
            &vesting_program::Asset::Native,
            false,
            true,
            exec,
            stor
        ),
        (
            57_417 * exec + 709 * stor,
            (57_417 + 57_417_u128.div_ceil(4)) * exec + 709 * stor
        ),
    );
}
