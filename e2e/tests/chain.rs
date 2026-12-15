//! End to end (RFP-017 Supportability 2, Functionality 6): a LEZ v0.4.1 standalone sequencer
//! runs in this process (its home made as `sequencer_service setup` makes it), `scripts/e2e.sh`
//! drives every operation through the vesting CLI over its RPC, and the program's events are read
//! back from the sequencer's own event store (the storage behind `getEvents`), which the JSON-RPC
//! of a standalone sequencer does not serve.
//!
//! Ignored by default; run with `cargo test -p vesting-e2e -- --ignored --nocapture` and:
//!   LOCAL_JSON   v0.4.1 lez/sequencer/service/networks/local.json
//!   VESTING_BIN  the vesting CLI (built with --features lez)
//!   VESTING_ELF, TOKEN_ELF   guest ELFs (target/riscv-guest/.../vesting_guest.bin, token_guest.bin)
//!   E2E_PORT     optional RPC port (default 3071)
//!   E2E_ALLOW_EMPTY_EVENTS   set to `1` to explicitly allow skipping the sequencer-stored event
//!                            check when a standalone sequencer with mock Bedrock stores 0 events
//! Proofs are dev-mode (RISC0_DEV_MODE=1 is set for the sequencer and the CLI).

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

use borsh::BorshDeserialize;
use lee_core::account::AccountId;
use sequencer_storage_actor::protocol::GetBlockEvents;
use vesting_program::{ConfigInitializedEvent, ScheduleState, VestingEvent};

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn rpc_actor_state(rpc: &str, account: AccountId, program: AccountId) -> Vec<u8> {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getAccountView",
        "params": [{
            "account_id": account.to_string(),
            "program_account_id": program.to_string(),
        }]
    })
    .to_string();
    let out = Command::new("curl")
        .args([
            "-s",
            "-X",
            "POST",
            rpc,
            "-H",
            "Content-Type: application/json",
            "-d",
            &body,
        ])
        .output()
        .expect("curl getAccountView");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let Some(bytes) = v["result"]["data"]["actor_states"][program.to_string()].as_array() else {
        return Vec::new();
    };
    bytes
        .iter()
        .map(|b| u8::try_from(b.as_u64().expect("u8")).expect("byte"))
        .collect()
}

fn rpc_native_balance(rpc: &str, account: AccountId) -> u128 {
    let bytes = rpc_actor_state(
        rpc,
        account,
        lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID,
    );
    if bytes.is_empty() {
        0
    } else {
        lee_core::native_token::decode_balance(&bytes).expect("decode native balance")
    }
}

fn parse_applied_block(stderr: &str) -> Option<(String, u64)> {
    for line in stderr.lines().rev() {
        if let Some(rest) = line.strip_prefix("lez: tx ") {
            let mut parts = rest.split_whitespace();
            let hash = parts.next()?.to_string();
            if parts.next()? == "applied" && parts.next()? == "in" && parts.next()? == "block" {
                let block = parts.next()?.parse().ok()?;
                return Some((hash, block));
            }
        }
    }
    None
}

fn parse_public_account_and_key(output: &str) -> (String, String) {
    let mut base58 = None;
    let mut init_key = None;
    for token in
        output.split(|c: char| c.is_whitespace() || matches!(c, ',' | ')' | '(' | '\'' | '"'))
    {
        if let Some(addr) = token.strip_prefix("Public/") {
            if addr.len() >= 32 && base58.is_none() {
                base58 = Some(addr.to_string());
            }
        }
        if token.len() == 66 && token.chars().all(|c| c.is_ascii_hexdigit()) && init_key.is_none() {
            init_key = Some(token.to_string());
        }
    }
    (
        base58.unwrap_or_else(|| panic!("no Public/<addr> in wallet output:\n{output}")),
        init_key.unwrap_or_else(|| panic!("no 66-hex initial key in wallet output:\n{output}")),
    )
}

/// RFP Reliability 3 (e2e sequencer level): create three independent fully-vested native schedules
/// for three distinct funded beneficiaries, then submit all three claims simultaneously from three
/// OS threads synchronized on a `Barrier` against the live in-process LEZ v0.4.1 standalone
/// sequencer. Verifies every schedule's on-chain state and every escrow + beneficiary balance
/// directly from `getAccountView` afterwards.
fn run_r3_concurrent_claims(
    rpc: &str,
    vesting_bin: &str,
    work_run: &Path,
    program: AccountId,
    program_hex: &str,
) {
    let results = std::fs::read_to_string(work_run.join("RESULTS.txt")).unwrap_or_default();
    let creator_b58 = results
        .lines()
        .find_map(|line| line.strip_prefix("creator "))
        .and_then(|rest| rest.split_whitespace().next())
        .expect("creator base58 in RESULTS.txt")
        .to_string();
    let creator_id: AccountId = creator_b58.parse().expect("creator AccountId");
    let creator_hex = hex::encode(creator_id.value());
    let creator_wallet = work_run.join("wallet-creator");
    let creator_map = work_run.join("r3-creator-ids.json");

    let totals: [u128; 3] = [10_000_000, 11_000_000, 12_000_000];
    let mut bene_wallets = Vec::new();
    let mut bene_ids = Vec::new();
    let mut bene_hexes = Vec::new();

    for i in 0..3 {
        let wb = work_run.join(format!("r3-wallet-bene-{i}"));
        let init = Command::new(vesting_bin)
            .args([
                "--network",
                rpc,
                "--wallet",
                wb.to_str().unwrap(),
                "wallet",
                "init",
                "--allow-empty-password",
            ])
            .env("LEE_WALLET_PASSWORD", "")
            .output()
            .expect("init beneficiary wallet");
        assert!(
            init.status.success(),
            "wallet init failed:\n{}\n{}",
            String::from_utf8_lossy(&init.stdout),
            String::from_utf8_lossy(&init.stderr)
        );
        let out = Command::new(vesting_bin)
            .args([
                "--network",
                rpc,
                "--wallet",
                wb.to_str().unwrap(),
                "wallet",
                "account",
                "new",
                "public",
            ])
            .env("LEE_WALLET_PASSWORD", "")
            .output()
            .expect("create beneficiary wallet");
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.status.success(),
            "wallet account new failed:\n{combined}"
        );
        let (b58, ik) = parse_public_account_and_key(&combined);
        let id: AccountId = b58.parse().expect("beneficiary AccountId");

        // Fund beneficiary for claim gas.
        let fund = Command::new(vesting_bin)
            .args([
                "--network",
                rpc,
                "--wallet",
                creator_wallet.to_str().unwrap(),
                "wallet",
                "auth-transfer",
                "send",
                "--from",
                &format!("Public/{creator_b58}"),
                "--to-initial-key",
                &ik,
                "--amount",
                "20000000",
            ])
            .env("LEE_WALLET_PASSWORD", "")
            .output()
            .expect("fund beneficiary");
        assert!(
            fund.status.success(),
            "funding beneficiary {i} failed:\n{}\n{}",
            String::from_utf8_lossy(&fund.stdout),
            String::from_utf8_lossy(&fund.stderr)
        );
        bene_hexes.push(hex::encode(id.value()));
        bene_ids.push(id);
        bene_wallets.push(wb);
    }

    // Create 3 independent fully-vested native schedules in one batch transaction.
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let batch_path = work_run.join("r3-batch.json");
    let zero = "0".repeat(64);
    let batch_json: Vec<serde_json::Value> = (0..3)
        .map(|i| {
            serde_json::json!({
                "creator": creator_hex,
                "beneficiary": bene_hexes[i],
                "token": zero,
                "total": totals[i].to_string(),
                "kind": {
                    "type": "linear",
                    "start": now_ms.saturating_sub(120_000),
                    "end": now_ms.saturating_sub(60_000),
                }
            })
        })
        .collect();
    std::fs::write(&batch_path, serde_json::to_vec_pretty(&batch_json).unwrap()).unwrap();
    let create = Command::new(vesting_bin)
        .args([
            "--network",
            rpc,
            "--wallet",
            creator_wallet.to_str().unwrap(),
            "--program",
            program_hex,
            "--lez-map",
            creator_map.to_str().unwrap(),
            "create-batch",
            batch_path.to_str().unwrap(),
            "--yes-really",
        ])
        .env("LEE_WALLET_PASSWORD", "")
        .output()
        .expect("create-batch for r3");
    assert!(
        create.status.success(),
        "r3 create-batch failed:\n{}\n{}",
        String::from_utf8_lossy(&create.stdout),
        String::from_utf8_lossy(&create.stderr)
    );

    let map_val: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&creator_map).unwrap()).unwrap();
    let mut schedule_ids = Vec::new();
    let mut bene_maps = Vec::new();
    let mut bene_before = Vec::new();

    for i in 0..3 {
        let sched_hex = map_val["ids"][i.to_string()]
            .as_str()
            .expect("schedule hex in map");
        let sched_bytes: [u8; 32] = hex::decode(sched_hex).unwrap().try_into().unwrap();
        let sched_id = AccountId::new(sched_bytes);
        assert_eq!(
            rpc_native_balance(rpc, sched_id),
            totals[i],
            "schedule {i} escrow funded before claim"
        );
        bene_before.push(rpc_native_balance(rpc, bene_ids[i]));

        let bmap = work_run.join(format!("r3-bene-{i}-ids.json"));
        let imp = Command::new(vesting_bin)
            .args([
                "--network",
                rpc,
                "--wallet",
                bene_wallets[i].to_str().unwrap(),
                "--program",
                program_hex,
                "--lez-map",
                bmap.to_str().unwrap(),
                "import",
                sched_hex,
            ])
            .env("LEE_WALLET_PASSWORD", "")
            .output()
            .expect("import schedule for beneficiary");
        assert!(
            imp.status.success(),
            "import schedule {i} failed:\n{}\n{}",
            String::from_utf8_lossy(&imp.stdout),
            String::from_utf8_lossy(&imp.stderr)
        );
        schedule_ids.push(sched_id);
        bene_maps.push(bmap);
    }

    // Submit all three claims simultaneously from three OS threads against the sequencer.
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(3));
    let mut handles = Vec::new();
    for i in 0..3 {
        let barrier = std::sync::Arc::clone(&barrier);
        let bin = vesting_bin.to_string();
        let rpc_url = rpc.to_string();
        let wallet_dir = bene_wallets[i].clone();
        let prog_hex = program_hex.to_string();
        let bmap = bene_maps[i].clone();
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            Command::new(&bin)
                .args([
                    "--network",
                    &rpc_url,
                    "--wallet",
                    wallet_dir.to_str().unwrap(),
                    "--program",
                    &prog_hex,
                    "--lez-map",
                    bmap.to_str().unwrap(),
                    "claim",
                    "0",
                    "--yes",
                ])
                .env("LEE_WALLET_PASSWORD", "")
                .output()
                .expect("concurrent claim")
        }));
    }

    let mut landed_blocks = Vec::new();
    for (i, handle) in handles.into_iter().enumerate() {
        let out = handle.join().expect("claim thread joined");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "R3 concurrent claim {i} failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        if let Some((hash, block)) = parse_applied_block(&stderr) {
            println!("R3 concurrent claim {i}: tx {hash} applied in block {block}");
            landed_blocks.push(block);
        }
    }
    println!("R3 concurrent claim blocks: {landed_blocks:?}");

    // Verify every schedule state and every escrow + beneficiary balance on chain afterwards.
    for i in 0..3 {
        let state_bytes = rpc_actor_state(rpc, schedule_ids[i], program);
        let decoded = ScheduleState::try_from_slice(&state_bytes).expect("ScheduleState");
        assert!(decoded.pending.is_none(), "schedule {i} has no pending op");
        let sched = decoded.schedule.expect("schedule present");
        assert_eq!(
            sched.claimed, totals[i],
            "schedule {i} claimed amount matches total"
        );
        assert_eq!(
            rpc_native_balance(rpc, schedule_ids[i]),
            0,
            "schedule {i} escrow drained to 0"
        );
        let after = rpc_native_balance(rpc, bene_ids[i]);
        let expected_gross = bene_before[i] + totals[i];
        assert!(
            after > bene_before[i] && after < expected_gross,
            "beneficiary {i} balance before={} after={} total={} (expected net gain after fee)",
            bene_before[i],
            after,
            totals[i]
        );
        let fee_paid = expected_gross - after;
        assert!(
            fee_paid < 5_000_000,
            "beneficiary {i} fee {fee_paid} out of expected range"
        );
    }
    println!("PASS r3-concurrent-claims :: 3 independent schedules claimed concurrently; all states and balances verified");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a sequencer binary, the CLI and guest ELFs (see the module docs)"]
async fn every_operation_on_a_standalone_sequencer() {
    // SAFETY: set before any thread of ours reads the environment.
    unsafe { std::env::set_var("RISC0_DEV_MODE", "1") };
    let work = PathBuf::from(std::env::var("E2E_DIR").unwrap_or_else(|_| {
        std::env::temp_dir()
            .join(format!("vesting-e2e-{}", std::process::id()))
            .display()
            .to_string()
    }));
    std::fs::create_dir_all(&work).unwrap();
    let home = work.join("seq");
    let port: u16 = std::env::var("E2E_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3071);

    // 1. A fresh chain home from LEZ's own setup (keys, channel, genesis of local.json), made in
    // process the way `sequencer_service setup --create-channel` makes it.
    vesting_e2e::setup_home(&home, std::path::Path::new(&env("LOCAL_JSON")));
    let config_path = home.join("sequencer_config.json");

    // 2. The sequencer, in process, serving JSON-RPC on loopback.
    let sequencer_config = sequencer_service::SequencerConfig::from_path(&config_path).unwrap();
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let handle = sequencer_service::run(sequencer_config, addr)
        .await
        .expect("sequencer starts");
    let rpc = format!("http://127.0.0.1:{port}");

    // 3. Every operation through the CLI.
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../scripts/e2e.sh");
    let (rpc2, work2) = (rpc.clone(), work.join("run"));
    let ok = tokio::task::spawn_blocking(move || {
        Command::new("bash")
            .arg(script)
            .env("V", env("VESTING_BIN"))
            .env("RPC", rpc2)
            .env("W", &work2)
            .env("VESTING_ELF", env("VESTING_ELF"))
            .env("TOKEN_ELF", env("TOKEN_ELF"))
            .status()
            .unwrap()
            .success()
    })
    .await
    .unwrap();
    println!(
        "{}",
        std::fs::read_to_string(work.join("run/RESULTS.txt")).unwrap_or_default()
    );

    // 4. The vesting program's events, from the sequencer's event store, block by block.
    let program_hex = std::fs::read_to_string(work.join("run/program.hex"))
        .expect("the script deployed the program");
    let program_hex_trimmed = program_hex.trim().to_string();
    let program = lee_core::account::AccountId::new(
        hex::decode(&program_hex_trimmed)
            .unwrap()
            .try_into()
            .unwrap(),
    );

    // 3b. R3: submit claims on three independent schedules concurrently from three OS threads.
    if ok {
        let rpc_r3 = rpc.clone();
        let bin_r3 = env("VESTING_BIN");
        let work_run = work.join("run");
        let prog_hex_r3 = program_hex_trimmed.clone();
        tokio::task::spawn_blocking(move || {
            run_r3_concurrent_claims(&rpc_r3, &bin_r3, &work_run, program, &prog_hex_r3);
        })
        .await
        .unwrap();
    }
    let tip: u64 = {
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"getLastBlockId","params":[]}"#;
        let out = Command::new("curl")
            .args([
                "-s",
                "-X",
                "POST",
                &rpc,
                "-H",
                "Content-Type: application/json",
                "-d",
                body,
            ])
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()["result"]
            .as_u64()
            .unwrap()
    };
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for block_id in 1..=tip {
        let stored = handle
            .storage_ref()
            .ask(GetBlockEvents { block_id })
            .send()
            .await
            .unwrap();
        let groups = stored.unwrap_or_default();
        if !groups.is_empty() {
            let programs: Vec<String> = groups
                .iter()
                .flat_map(|g| g.events.iter().map(|e| e.account_id.to_string()))
                .collect();
            println!(
                "block {block_id}: {} transaction(s) with events from {programs:?}",
                groups.len()
            );
        }
        for group in groups {
            for e in group.events {
                if e.account_id != program {
                    continue;
                }
                if e.event.selector == vesting_program::config_initialized_selector() {
                    let decoded: ConfigInitializedEvent = borsh::from_slice(&e.event.data)
                        .expect("a ConfigInitialized event decodes");
                    println!(
                        "block {block_id} tx {} ConfigInitialized config {} token_program {}",
                        hex::encode(group.tx_hash.0),
                        decoded.config,
                        decoded.token_program
                    );
                    *seen.entry("ConfigInitialized".to_string()).or_default() += 1;
                    continue;
                }
                let decoded: VestingEvent =
                    borsh::from_slice(&e.event.data).expect("a vesting event decodes");
                assert_eq!(
                    e.event.selector,
                    vesting_program::selector(&decoded.event),
                    "selector matches the event"
                );
                let name = format!("{:?}", decoded.event)
                    .split([' ', '{'])
                    .next()
                    .unwrap()
                    .to_string();
                println!(
                    "block {block_id} tx {} {name} schedule {}",
                    hex::encode(group.tx_hash.0),
                    decoded.schedule
                );
                *seen.entry(name).or_default() += 1;
            }
        }
    }
    println!("events: {seen:?}");
    handle.shutdown().await;
    assert!(ok, "scripts/e2e.sh reported a failure (see RESULTS above)");
    // An rc3 sequencer drops the events of blocks it produces (lez/sequencer/core/src/lib.rs at
    // bafd07be: `Ok((_events, tx_reverted))`, `events: Vec::new()`) and stores them when a block
    // comes back through Bedrock; a standalone sequencer's Bedrock is a mock, so only genesis events
    // are stored here.
    // Each transition's event is checked natively in program/tests/events.rs. On a chain with
    // Bedrock (the testnet) the same check reads them through the indexer's getEvents.
    if seen.is_empty() {
        let allow_empty_events = std::env::var("E2E_ALLOW_EMPTY_EVENTS")
            .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        if allow_empty_events {
            let msg = format!(
                "SKIP [F6 sequencer getEvents]: E2E_ALLOW_EMPTY_EVENTS=1 — standalone sequencer \
                 stored 0 vesting events across {tip} block(s) (events are stored on Bedrock \
                 finalization, which standalone mode mocks; response event emission for every \
                 kind is enforced in program/tests/events.rs)"
            );
            println!("{msg}");
            eprintln!("{msg}");
        } else {
            panic!(
                "F6: sequencer stored 0 vesting events across {tip} block(s); refusing to skip \
                 silently. Set E2E_ALLOW_EMPTY_EVENTS=1 to explicitly opt into the standalone \
                 mock-Bedrock skip."
            );
        }
    } else {
        for name in [
            "Created",
            "Claimed",
            "Cancelled",
            "MilestoneSignalled",
            "MadeIrrevocable",
            "BeneficiaryTransferred",
            "ConfigInitialized",
        ] {
            assert!(seen.contains_key(name), "no {name} event was stored");
        }
    }
}
