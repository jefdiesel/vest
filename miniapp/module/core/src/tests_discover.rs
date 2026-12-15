//! `discover` and `incoming` against REAL chain bytes: `getBlockRange`, `getChannelId`,
//! `getZoneId`, and `getAccountView` answers captured from Logos's official LEZ v0.4.1 testnet
//! (`https://testnet.lez.logos.co`, fixtures/). Account ids are derived directly from the decoded
//! v0.4.1 blocks rather than hard-coded.

use super::*;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use vesting_sdk::names::MockRpc;

static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

const PROGRAM: &str = "H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN";
const CHAIN: &str = "0404040404040404040404040404040404040404040404040404040404040404";
const ZONE: &str = "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb";
// Schedule 0 (create-linear, block 2776; partial claim of 141_696 in block 2777).
const BLOCK_CREATE1: u64 = 2776;
const TX1: &str = "baf3057765c4b99a969dddfd7e2c440242c9653619359cd97bd7b66f1e546942";
// Schedule 2 (milestone, created in block 2784, tranche 0 signalled in 2785 and claimed in 2787,
// made irrevocable in 2789, transferred to NEW_PAYEE in block 2790).
const BLOCK_CREATE2: u64 = 2784;
const BLOCK_TRANSFER: u64 = 2790;
const TX_CREATE2: &str = "7de57dfe529d86f9f050b2a42be612d8aff50b9bf0d7515d7646aab186f1d1eb";
const TX_TRANSFER: &str = "f8695b93a91a9935e6d2a8b141ce4cfd6ab65a0fc33b5fab11c8170e78152917";
const NEW_PAYEE: &str = "8QgSAwq6DiDeZykKdJsMpT6DjcxKHdJPHePoKQwazExV";

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn result(text: &str) -> Value {
    let answer: Value = serde_json::from_str(text).unwrap();
    answer["result"].clone()
}

fn block_2776() -> Value {
    result(include_str!("../fixtures/getBlockRange-2776.json"))
}
fn block_2777() -> Value {
    result(include_str!("../fixtures/getBlockRange-2777.json"))
}
fn block_2778() -> Value {
    result(include_str!("../fixtures/getBlockRange-2778.json"))
}
fn block_2781() -> Value {
    result(include_str!("../fixtures/getBlockRange-2781.json"))
}
fn block_2782() -> Value {
    result(include_str!("../fixtures/getBlockRange-2782.json"))
}
fn block_2783() -> Value {
    result(include_str!("../fixtures/getBlockRange-2783.json"))
}
fn block_2784() -> Value {
    result(include_str!("../fixtures/getBlockRange-2784.json"))
}
fn block_2785() -> Value {
    result(include_str!("../fixtures/getBlockRange-2785.json"))
}
fn block_2787() -> Value {
    result(include_str!("../fixtures/getBlockRange-2787.json"))
}
fn block_2789() -> Value {
    result(include_str!("../fixtures/getBlockRange-2789.json"))
}
fn block_2790() -> Value {
    result(include_str!("../fixtures/getBlockRange-2790.json"))
}
fn chain_id() -> Value {
    result(include_str!("../fixtures/getChannelId.json"))
}
fn zone_id() -> Value {
    result(include_str!("../fixtures/getZoneId.json"))
}

fn id(b58: &str) -> AccountId {
    names::parse_address(b58).unwrap()
}

fn parse(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

/// Accounts and creation parameters derived directly from the real v0.4.1 testnet blocks.
struct Derived {
    /// Schedule 0 (linear, created in block 2776), base58.
    s1: String,
    /// Schedule 2 (milestone, created in block 2784, transferred in block 2790), base58.
    s2: String,
    /// Creator of schedules 0 and 2, base58.
    creator: String,
    /// Initial beneficiary of schedules 0 and 2 (signer of transfer in block 2790), base58.
    payee: String,
    /// Beneficiary schedule 2 was transferred to in block 2790, base58.
    new_payee: String,
    /// Schedule 0's total and kind from its `Create` instruction in block 2776.
    s1_total: u128,
    s1_kind: vesting_core::ScheduleKind,
    /// Schedule 2's total and kind from its `Create` instruction in block 2784.
    s2_total: u128,
    s2_kind: vesting_core::ScheduleKind,
}

/// First Vest public root call in `block`: `(caller_account, tx_hash_hex, instruction)`.
fn vest_call(
    block: &common::block::Block,
    program: &AccountId,
) -> (AccountId, String, vesting_program::Instruction) {
    block
        .body
        .transactions
        .iter()
        .find_map(|tx| {
            let (to, msg) = tx.public_call()?;
            if to.program_account_id.value() != program {
                return None;
            }
            let instr = borsh::from_slice::<vesting_program::Instruction>(msg).ok()?;
            Some((*to.account_id.value(), hex::encode(tx.hash().0), instr))
        })
        .expect("block contains a Vest public transaction")
}

fn derived() -> &'static Derived {
    static DERIVED: OnceLock<Derived> = OnceLock::new();
    DERIVED.get_or_init(|| {
        let program = id(PROGRAM);
        let program_lee = lee_core::account::AccountId::new(program);

        let b1 = discover::decode_blocks(&block_2776()).unwrap().remove(0);
        let (creator_id, tx1, instr1) = vest_call(&b1, &program);
        assert_eq!(tx1, TX1);
        let vesting_program::Instruction::Create { schedules: s1_list } = instr1 else {
            panic!("block 2776 is not Create");
        };
        assert_eq!(s1_list.len(), 1);
        let n1 = &s1_list[0];
        let s1_id = *vesting_program::schedule_address(
            &program_lee,
            &lee_core::account::AccountId::new(creator_id),
            &n1.nonce,
        )
        .value();
        let payee_id = *n1.beneficiary.value();

        let b2 = discover::decode_blocks(&block_2784()).unwrap().remove(0);
        let (creator2_id, tx_create2, instr2) = vest_call(&b2, &program);
        assert_eq!(tx_create2, TX_CREATE2);
        assert_eq!(creator2_id, creator_id);
        let vesting_program::Instruction::Create { schedules: s2_list } = instr2 else {
            panic!("block 2784 is not Create");
        };
        assert_eq!(s2_list.len(), 1);
        let n2 = &s2_list[0];
        let s2_id = *vesting_program::schedule_address(
            &program_lee,
            &lee_core::account::AccountId::new(creator2_id),
            &n2.nonce,
        )
        .value();
        assert_eq!(*n2.beneficiary.value(), payee_id);

        let b3 = discover::decode_blocks(&block_2790()).unwrap().remove(0);
        let (caller_id, tx_transfer, instr3) = vest_call(&b3, &program);
        assert_eq!(tx_transfer, TX_TRANSFER);
        assert_eq!(caller_id, payee_id);
        let vesting_program::Instruction::TransferBeneficiary {
            schedule: transferred_schedule,
            new_beneficiary,
        } = instr3
        else {
            panic!("block 2790 is not TransferBeneficiary");
        };
        assert_eq!(*transferred_schedule.value(), s2_id);
        let new_payee_id = *new_beneficiary.value();
        assert_eq!(names::base58(&new_payee_id), NEW_PAYEE);

        Derived {
            s1: names::base58(&s1_id),
            s2: names::base58(&s2_id),
            creator: names::base58(&creator_id),
            payee: names::base58(&payee_id),
            new_payee: names::base58(&new_payee_id),
            s1_total: n1.total,
            s1_kind: n1.kind.clone(),
            s2_total: n2.total,
            s2_kind: n2.kind.clone(),
        }
    })
}

/// Load a captured `getAccountView` JSON-RPC answer for `account` (base58) from
/// `fixtures/getAccountView-<account>.json`.
fn view_account(account: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(format!("getAccountView-{account}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "missing getAccountView fixture {}: {e} (capture getAccountView for {account} from the LEZ v0.4.1 testnet)",
            path.display()
        )
    });
    result(&text)
}

fn view_s1() -> Value {
    view_account(&derived().s1)
}
fn view_s2() -> Value {
    view_account(&derived().s2)
}
fn view_creator() -> Value {
    view_account(&derived().creator)
}
fn view_payee() -> Value {
    view_account(&derived().payee)
}

fn decode_view_state(view: Value, account: &AccountId) -> vesting_program::ScheduleState {
    let rpc = Arc::new(MockRpc::new());
    rpc.push_ok("getAccountView", view);
    discover::read_state(&RpcClient::new(rpc), account, &id(PROGRAM))
        .unwrap()
        .expect("expected a Vest ScheduleState in getAccountView fixture")
}

/// Schedule 2's real state as it is now, with its beneficiary put back to `payee`: the state
/// before the transfer of block 2790.
fn view_s2_before_transfer() -> Value {
    let d = derived();
    let mut state = decode_view_state(view_s2(), &id(&d.s2));
    state.schedule.as_mut().unwrap().beneficiary = id(&d.payee);
    json!({ "data": { "actor_states": { PROGRAM: borsh::to_vec(&state).unwrap() } } })
}

fn view_s1_paying(beneficiary: &str) -> Value {
    let d = derived();
    let mut state = decode_view_state(view_s1(), &id(&d.s1));
    state.schedule.as_mut().unwrap().beneficiary = id(beneficiary);
    json!({ "data": { "actor_states": { PROGRAM: borsh::to_vec(&state).unwrap() } } })
}

/// An empty block with block_id `id`, encoded as `getBlockRange` returns it (LEZ v0.4.1:
/// `BlockBody` carries both `transactions` and `receipts`).
fn empty_block(id: u64) -> Value {
    let mut block = discover::decode_blocks(&block_2776()).unwrap().remove(0);
    block.header.block_id = id;
    block.body.transactions.clear();
    block.body.receipts.clear();
    block.header.hash = block.recompute_hash();
    serde_json::to_value(&block).unwrap()
}

fn empty_range(from: u64, to: u64) -> Value {
    Value::Array((from..=to).map(empty_block).collect())
}

fn range_with(from: u64, to: u64, at: u64, fixture: Value) -> Value {
    let real = fixture.as_array().unwrap()[0].clone();
    Value::Array(
        (from..=to)
            .map(|id| {
                if id == at {
                    real.clone()
                } else {
                    empty_block(id)
                }
            })
            .collect(),
    )
}

fn block_with_id(fixture: &Value, id: u64) -> Value {
    let mut block = discover::decode_blocks(fixture).unwrap().remove(0);
    block.header.block_id = id;
    block.header.hash = block.recompute_hash();
    json!([serde_json::to_value(&block).unwrap()])
}

/// The network clock's account, as the RPC answers it.
fn clock(timestamp: u64) -> Value {
    let program = vesting_program::clock::clock_account_id().into_value();
    json!({ "data": { "actor_states": { names::base58(&program): borsh::to_vec(&(7u64, timestamp)).unwrap() } } })
}

/// A module signing with Names Wallet on a scripted chain that is the official LEZ v0.4.1
/// testnet's Vest deployment, with `floor` as the program's first block. Its temp folder is
/// removed automatically when the returned `Module` drops.
fn scan_module(rpc: &Arc<MockRpc>, floor: u64) -> Module {
    let (dir, guard) = make_temp_dir("vesting-discover");
    let file = dir.join("net.json");
    std::fs::write(
        &file,
        json!({
            "format": "names-network/2", "lez": "0.4", "name": "Scripted",
            "rpc": "http://127.0.0.1:9", "chain_id": "",
            "programs": { "vesting": { "id": PROGRAM, "floor_block": floor } }
        })
        .to_string(),
    )
    .unwrap();
    let mut module = Module::new(&dir);
    module.temp_dir_guard = Some(Arc::new(guard));
    module.set_chain_client(RpcClient::new(rpc.clone()));
    module.set_scan_client(RpcClient::new(rpc.clone()));
    module.set_scan_pacing(Duration::ZERO, Duration::from_secs(60));
    let answer = parse(module.configure(
        &json!({ "signer": "names", "network_file": file.display().to_string() }).to_string(),
    ));
    assert_eq!(answer["ok"], true, "{answer}");
    module
}

fn give(module: &mut Module, accounts: &[&str]) {
    let rows: Vec<Value> = accounts
        .iter()
        .map(|a| json!({ "account": format!("Public/{a}"), "account_kind": "public" }))
        .collect();
    assert_eq!(
        parse(module.set_accounts(&Value::Array(rows).to_string()))["ok"],
        true
    );
}

/// The answers of the start of a call: the chain id and the tip.
fn start(rpc: &MockRpc, tip: u64) {
    rpc.push_ok("getChannelId", chain_id());
    rpc.push_ok("getLastBlockId", json!(tip));
}

fn calls(rpc: &MockRpc, method: &str) -> Vec<Value> {
    rpc.calls()
        .into_iter()
        .filter(|c| c.method == method)
        .map(|c| c.params)
        .collect()
}

fn viewed(rpc: &MockRpc) -> Vec<String> {
    calls(rpc, "getAccountView")
        .iter()
        .map(|p| p[0]["account_id"].as_str().unwrap_or("").to_string())
        .collect()
}

// ── Decoding real blocks ─────────────────────────────────────────────────────────────

#[test]
fn real_blocks_decode_to_the_accounts_vest_touched() {
    let program = id(PROGRAM);
    let d = derived();
    let shown = |answer: Value| -> Vec<(u64, String, String)> {
        let blocks = discover::decode_blocks(&answer).unwrap();
        blocks
            .iter()
            .flat_map(|b| {
                discover::vest_accounts(b, &program)
                    .into_iter()
                    .map(|(a, tx)| (b.header.block_id, names::base58(&a), tx))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    // Block 2776 has three transactions (Vest create + fee + clock) and one user receipt.
    let first_block = discover::decode_blocks(&block_2776()).unwrap().remove(0);
    assert_eq!(first_block.body.transactions.len(), 3);
    assert_eq!(first_block.body.receipts.len(), 1);
    assert!(!first_block.body.is_reverted(0));
    assert_eq!(d.s1_total, 600_000);
    assert_eq!(d.s2_total, 200_000);
    assert_eq!(
        d.s2_kind,
        vesting_core::ScheduleKind::Milestone {
            tranches: vec![100_000, 100_000],
        }
    );
    assert_eq!(
        shown(block_2776()),
        vec![
            (BLOCK_CREATE1, d.s1.clone(), TX1.into()),
            (BLOCK_CREATE1, d.creator.clone(), TX1.into())
        ]
    );
    assert_eq!(
        shown(block_2784()),
        vec![
            (BLOCK_CREATE2, d.s2.clone(), TX_CREATE2.into()),
            (BLOCK_CREATE2, d.creator.clone(), TX_CREATE2.into())
        ]
    );
    assert_eq!(
        shown(block_2790()),
        vec![
            (BLOCK_TRANSFER, d.payee.clone(), TX_TRANSFER.into()),
            (BLOCK_TRANSFER, d.s2.clone(), TX_TRANSFER.into())
        ]
    );
    // Every other smoke-test block decodes and surfaces its Vest transaction hash.
    for (expected_block, expected_tx, fixture) in [
        (
            2777,
            "64e2095499f6fa7af878c01e359f15c5af2cbe43d2fd6839ea1e3d090dc5df0c",
            block_2777(),
        ),
        (
            2778,
            "214a9996db1dcc54470ba682babe9773f0e88eb273f046e07c3962271f18f9e6",
            block_2778(),
        ),
        (
            2781,
            "ba9e70b7e9c7e090c31788b782b85ad9ce8ca2771b86936dc7ca0e63733cc7c9",
            block_2781(),
        ),
        (
            2782,
            "4edf6dc1f5375b067c584420da6aaa0e6ec9186a7297debe1d54ed2c07fa668f",
            block_2782(),
        ),
        (
            2783,
            "d798a2d895beacf3401cb4049bb652d5bedb08af5bc3ce1c2badd2e9ef5a0c0e",
            block_2783(),
        ),
        (
            2785,
            "3ad4991d1812c0c40a42c6958c5876c69d08888b94ed33ddc9beff191e0a227c",
            block_2785(),
        ),
        (
            2787,
            "467ef76d13293195e03d1272b0e62dd711c0a8830ee4b83b52c9bb4b11ed5e40",
            block_2787(),
        ),
        (
            2789,
            "93268d48627d8d808669a79be99affc1447b5e41352ad18f4328b1c22182abbb",
            block_2789(),
        ),
    ] {
        let decoded = discover::decode_blocks(&fixture).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].header.block_id, expected_block);
        let touched = discover::vest_accounts(&decoded[0], &program);
        assert!(
            touched.iter().any(|(_, tx)| tx == expected_tx),
            "block {expected_block} missing tx {expected_tx}: {touched:?}"
        );
    }
    // Synthetic empty blocks round-trip cleanly with empty transactions and receipts.
    let synth = discover::decode_blocks(&Value::Array(vec![empty_block(2777)]))
        .unwrap()
        .remove(0);
    assert_eq!(synth.header.block_id, 2777);
    assert!(synth.body.transactions.is_empty());
    assert!(synth.body.receipts.is_empty());
    assert_eq!(synth.recompute_hash(), synth.header.hash);
    // Another program id finds nothing in the same bytes.
    let other = discover::decode_blocks(&block_2776()).unwrap();
    assert!(discover::vest_accounts(&other[0], &[7u8; 32]).is_empty());
    // Not a block: refused in plain words.
    assert!(discover::decode_blocks(&json!(["AAAA"])).is_err());
    assert!(discover::decode_blocks(&json!({})).is_err());
}

#[test]
fn a_real_view_decodes_to_its_schedule_and_beneficiary() {
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let client = RpcClient::new(rpc.clone());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    let state = discover::read_state(&client, &id(&d.s1), &id(PROGRAM))
        .unwrap()
        .unwrap();
    let s = state.schedule.unwrap();
    assert_eq!(names::base58(&s.creator), d.creator);
    assert_eq!(names::base58(&s.beneficiary), d.payee);
    assert_eq!((s.total, s.claimed), (d.s1_total, 141_696));
    assert_eq!(s.kind, d.s1_kind);
    assert!(matches!(
        s.kind,
        vesting_core::ScheduleKind::Linear { start, end } if start < end
    ));
    // The creator's own account holds no Vest state (an empty list under the program).
    assert_eq!(
        discover::read_state(&client, &id(&d.creator), &id(PROGRAM)).unwrap(),
        None
    );
}

// ── discover ─────────────────────────────────────────────────────────────────────────

#[test]
fn discover_imports_a_real_schedule_for_its_beneficiary() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1()); // the schedule
    rpc.push_ok("getAccountView", view_creator()); // the creator's account: no schedule
    rpc.push_ok("getAccountView", view_s1()); // the import's own check
    let found = parse(module.discover(""));
    assert_eq!(found["ok"], true, "{found}");
    assert_eq!(found["chain_id"], CHAIN);
    assert_eq!(found["from_block"], BLOCK_CREATE1);
    assert_eq!(found["to_block"], BLOCK_CREATE1);
    assert_eq!(found["done"], true);
    assert_eq!(found["found"], json!([d.s1]));
    assert_eq!(found["new"][0]["creator"], hex::encode(id(&d.creator)));
    assert_eq!(found["incoming"], 1);
    assert_eq!(found["known"], 1);
    assert_eq!(
        calls(&rpc, "getBlockRange"),
        vec![json!([BLOCK_CREATE1, BLOCK_CREATE1])]
    );
    assert_eq!(
        viewed(&rpc),
        vec![d.s1.clone(), d.creator.clone(), d.s1.clone()]
    );

    // list() shows it, with the role.
    rpc.push_ok("getAccountView", clock(1796268400000));
    rpc.push_ok("getAccountView", view_s1());
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["schedules"][0]["address"], hex::encode(id(&d.s1)));
    assert_eq!(listed["schedules"][0]["mine"]["beneficiary"], true);
    assert_eq!(listed["schedules"][0]["mine"]["creator"], false);

    // At the tip already: nothing read, nothing announced twice.
    start(&rpc, BLOCK_CREATE1);
    let again = parse(module.discover("2000"));
    assert_eq!(again["done"], true, "{again}");
    assert_eq!(again["found"], json!([]));
    assert_eq!(again["incoming"], 1);
    assert_eq!(calls(&rpc, "getBlockRange").len(), 1);

    // incoming(): from the saved scan, no network read; the creator is paid nothing.
    let before = rpc.calls().len();
    let mine = parse(module.incoming(&json!([d.payee]).to_string()));
    assert_eq!(mine["ok"], true, "{mine}");
    let row = &mine["schedules"][0];
    assert_eq!(row["address"], hex::encode(id(&d.s1)));
    assert_eq!(row["beneficiary_base58"], d.payee);
    assert_eq!(row["creator_base58"], d.creator);
    assert_eq!(row["total"], "600000");
    // Ended with 141696 of 600000 claimed (block 2777): the rest is claimable.
    assert_eq!(row["status"], "claimable");
    assert_eq!(row["claimable"], "458304");
    let hex_too = parse(module.incoming(&json!([hex::encode(id(&d.payee))]).to_string()));
    assert_eq!(hex_too["schedules"].as_array().unwrap().len(), 1);
    let creator = parse(module.incoming(&json!([d.creator]).to_string()));
    assert_eq!(creator["schedules"], json!([]));
    assert_eq!(rpc.calls().len(), before);
}

#[test]
fn an_account_shared_later_gets_its_schedules_without_new_blocks() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.new_payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    let first = parse(module.discover(""));
    assert_eq!(
        (first["found"].clone(), first["incoming"].clone()),
        (json!([]), json!(0)),
        "{first}"
    );
    // Names Wallet shares the payee's account: the next call imports it from the saved scan.
    give(&mut module, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getAccountView", view_s1()); // the import's own check
    let second = parse(module.discover(""));
    assert_eq!(second["found"], json!([d.s1]), "{second}");
    assert_eq!(calls(&rpc, "getBlockRange").len(), 1);
}

#[test]
fn discover_resumes_and_reads_at_most_max_blocks() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    // 150 blocks of a far tip (newest first): two ranges, 100 at the tip then 50 older.
    start(&rpc, 50_000);
    rpc.push_ok(
        "getBlockRange",
        range_with(49_901, 50_000, 50_000, block_with_id(&block_2776(), 50_000)),
    );
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1()); // import
    rpc.push_ok("getBlockRange", empty_range(49_851, 49_900));
    let first = parse(module.discover("150"));
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["to_block"], BLOCK_CREATE1 + 149);
    assert_eq!(first["tip_scanned"], 50_000);
    assert_eq!(first["done"], false);
    assert_eq!(first["found"], json!([d.s1]));
    assert_eq!(
        calls(&rpc, "getBlockRange"),
        vec![json!([49_901, 50_000]), json!([49_851, 49_900])]
    );
    // A new module on the same folder (Basecamp restarted) carries on where it stopped,
    // covering any new tip advance first, then older backlog.
    let dir = module.dir.clone();
    let mut again = Module::new(&dir);
    again.set_chain_client(RpcClient::new(rpc.clone()));
    again.set_scan_client(RpcClient::new(rpc.clone()));
    again.set_scan_pacing(Duration::ZERO, Duration::from_secs(60));
    give(&mut again, &[d.payee.as_str()]);
    start(&rpc, 50_015);
    rpc.push_ok("getBlockRange", empty_range(50_001, 50_015));
    rpc.push_ok("getBlockRange", empty_range(49_841, 49_850));
    let second = parse(again.discover("25"));
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(second["tip_scanned"], 50_015);
    assert_eq!(second["to_block"], BLOCK_CREATE1 + 174);
    assert_eq!(second["done"], false);
    assert_eq!(second["found"], json!([]));
    assert_eq!(second["incoming"], 1);
    assert_eq!(
        calls(&rpc, "getBlockRange")[2..],
        [json!([50_001, 50_015]), json!([49_841, 49_850])]
    );
    // The default is 2000 blocks; more than the cap is cut to it; 0 and words are refused.
    assert_eq!(discover::parse_max_blocks("").unwrap(), 2000);
    assert_eq!(
        discover::parse_max_blocks("99999999").unwrap(),
        discover::MAX_BLOCKS_CAP
    );
    assert_eq!(parse(again.discover("0"))["ok"], false);
    assert_eq!(parse(again.discover("lots"))["ok"], false);
}

#[test]
fn a_view_that_fails_is_read_first_on_the_next_call() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    // The view's answer is broken: the block is read, its accounts wait for the next call.
    rpc.push_ok("getAccountView", json!({}));
    let failed = parse(module.discover(""));
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(failed["to_block"], BLOCK_CREATE1);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1());
    let next = parse(module.discover(""));
    assert_eq!(next["found"], json!([d.s1]), "{next}");
    assert_eq!(next["done"], true);
    assert_eq!(calls(&rpc, "getBlockRange").len(), 1);
}

#[test]
fn another_chain_id_starts_over_from_the_floor() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1());
    assert_eq!(parse(module.discover(""))["known"], 1);
    // The network was reset: a new chain id. The old scan is dropped, reading starts again.
    rpc.push_ok("getChannelId", json!("ab".repeat(32)));
    rpc.push_ok("getLastBlockId", json!(2838));
    rpc.push_ok("getBlockRange", empty_range(BLOCK_CREATE1, 2838));
    let reset = parse(module.discover(""));
    assert_eq!(reset["ok"], true, "{reset}");
    assert_eq!(reset["chain_id"], "ab".repeat(32));
    assert_eq!(reset["from_block"], BLOCK_CREATE1);
    assert_eq!(reset["to_block"], 2838);
    assert_eq!(reset["known"], 0);
    assert_eq!(reset["incoming"], 0);
    let saved = discover::ScanState::load(&module.dir).unwrap();
    assert_eq!(saved.chain_id, "ab".repeat(32));
    assert!(saved.touched.is_empty());
    assert_eq!(
        calls(&rpc, "getBlockRange").last().unwrap(),
        &json!([BLOCK_CREATE1, 2838])
    );
}

#[test]
fn a_transfer_away_is_read_again() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE2);
    give(&mut module, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE2);
    rpc.push_ok("getBlockRange", block_2784());
    rpc.push_ok("getAccountView", view_s2_before_transfer());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s2_before_transfer()); // import
    let made = parse(module.discover(""));
    assert_eq!(
        (made["found"].clone(), made["incoming"].clone()),
        (json!([d.s2]), json!(1)),
        "{made}"
    );
    // Block 2790 moves it to NEW_PAYEE: the scan reads it again, and it no longer pays `payee`.
    start(&rpc, BLOCK_TRANSFER);
    rpc.push_ok(
        "getBlockRange",
        range_with(
            BLOCK_CREATE2 + 1,
            BLOCK_TRANSFER,
            BLOCK_TRANSFER,
            block_2790(),
        ),
    );
    rpc.push_ok("getAccountView", view_payee());
    rpc.push_ok("getAccountView", view_s2());
    let moved = parse(module.discover(""));
    assert_eq!(moved["ok"], true, "{moved}");
    assert_eq!(moved["changed"], true, "{moved}");
    assert_eq!(moved["incoming"], 0);
    assert_eq!(viewed(&rpc)[3..], [d.payee.clone(), d.s2.clone()]);
    assert_eq!(
        parse(module.incoming(&json!([d.payee]).to_string()))["schedules"],
        json!([])
    );
    let theirs = parse(module.incoming(&json!([d.new_payee]).to_string()));
    assert_eq!(theirs["schedules"][0]["address_base58"], d.s2);
    assert_eq!(theirs["schedules"][0]["total"], "200000");
    assert_eq!(theirs["schedules"][0]["claimed"], "100000");
    // As captured from the chain: tranche 0 signalled and claimed, tranche 1 signalled later
    // (after the transfer), so the new beneficiary can claim it.
    assert_eq!(theirs["schedules"][0]["status"], "claimable");
    let saved = discover::ScanState::load(&module.dir).unwrap();
    assert_eq!(
        saved.touched[d.s2.as_str()],
        vec![
            (BLOCK_CREATE2, TX_CREATE2.to_string()),
            (BLOCK_TRANSFER, TX_TRANSFER.to_string())
        ]
    );
}

#[test]
fn a_transfer_to_you_is_found() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE2);
    give(&mut module, &[d.new_payee.as_str()]);
    start(&rpc, BLOCK_CREATE2);
    rpc.push_ok("getBlockRange", block_2784());
    rpc.push_ok("getAccountView", view_s2_before_transfer());
    rpc.push_ok("getAccountView", view_creator());
    let before = parse(module.discover(""));
    assert_eq!(
        (before["found"].clone(), before["incoming"].clone()),
        (json!([]), json!(0)),
        "{before}"
    );
    start(&rpc, BLOCK_TRANSFER);
    rpc.push_ok(
        "getBlockRange",
        range_with(
            BLOCK_CREATE2 + 1,
            BLOCK_TRANSFER,
            BLOCK_TRANSFER,
            block_2790(),
        ),
    );
    rpc.push_ok("getAccountView", view_payee());
    rpc.push_ok("getAccountView", view_s2());
    rpc.push_ok("getAccountView", view_s2()); // import
    let after = parse(module.discover(""));
    assert_eq!(after["found"], json!([d.s2]), "{after}");
    assert_eq!(after["changed"], true);
    assert_eq!(after["incoming"], 1);
}

// ── incoming(): the status buckets ───────────────────────────────────────────────────

#[test]
fn incoming_sorts_schedules_into_unvested_claimable_and_closed() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, 0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let (me, other) = ([2u8; 32], [3u8; 32]);
    let day = 86_400_000;
    let linear = |start: u64, end: u64, beneficiary: [u8; 32]| {
        let p =
            vesting_core::CreateParams::linear([1; 32], beneficiary, [0; 32], 1_000, start, end);
        vesting_core::create(p, 0).unwrap().0
    };
    let unvested = linear(now + day, now + 2 * day, me);
    let claimable = linear(now - day, now + day, me);
    let mut claimed = linear(now - 2 * day, now - day, me);
    claimed.claimed = 1_000;
    let mut cancelled = linear(now - 2 * day, now + day, me);
    cancelled.cancelled = Some(vesting_core::CancelRecord {
        at: now - day,
        vested_at_cancel: 300,
    });
    cancelled.claimed = 300;
    let not_mine = linear(now - day, now + day, other);
    let mut state = discover::ScanState::fresh(CHAIN, &id(PROGRAM), 0);
    for (i, s) in [&unvested, &claimable, &claimed, &cancelled, &not_mine]
        .into_iter()
        .enumerate()
    {
        state.schedules.insert(
            names::base58(&[10 + i as u8; 32]),
            discover::Known {
                schedule: hex::encode(borsh::to_vec(s).unwrap()),
                native: true,
                token_program: None,
                block: 1,
                ..Default::default()
            },
        );
    }
    state.save(&module.dir).unwrap();
    let answer = parse(module.incoming(&json!([names::base58(&me)]).to_string()));
    assert_eq!(answer["ok"], true, "{answer}");
    let by: std::collections::BTreeMap<String, (String, Value)> = answer["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["address_base58"].as_str().unwrap().to_string(),
                (
                    r["status"].as_str().unwrap().to_string(),
                    r["next_unlock_ms"].clone(),
                ),
            )
        })
        .collect();
    assert_eq!(by.len(), 4);
    let at = |i: u8| by[&names::base58(&[10 + i; 32])].clone();
    assert_eq!(at(0).0, "unvested");
    assert!(at(0).1.as_u64().unwrap() > now + day - 1000);
    assert_eq!(at(1).0, "claimable");
    assert_eq!(at(2), ("closed".to_string(), Value::Null));
    assert_eq!(at(3), ("closed".to_string(), Value::Null));
    // Another network's scan is not answered from.
    let other_file = module.dir.join("other.json");
    std::fs::write(
        &other_file,
        json!({ "format": "names-network/2", "lez": "0.4", "rpc": "http://127.0.0.1:9",
        "programs": { "vesting": { "id": names::base58(&[7; 32]) } } })
        .to_string(),
    )
    .unwrap();
    parse(
        module.configure(&json!({ "network_file": other_file.display().to_string() }).to_string()),
    );
    assert_eq!(
        parse(module.incoming(&json!([names::base58(&me)]).to_string()))["schedules"],
        json!([])
    );
    // Not a list of accounts: refused.
    assert_eq!(parse(module.incoming("nope"))["ok"], false);
    assert_eq!(parse(module.incoming(r#"["junk!"]"#))["ok"], false);
}

#[test]
fn status_words() {
    let p = vesting_core::CreateParams::linear([1; 32], [2; 32], [0; 32], 100, 1000, 2000);
    let mut s = vesting_core::create(p, 0).unwrap().0;
    assert_eq!(discover::status(&s, 500), "unvested");
    assert_eq!(discover::status(&s, 1500), "claimable");
    s.claimed = 100;
    assert_eq!(discover::status(&s, 3000), "closed");
}

#[test]
fn imports_are_a_few_per_call() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    let program = id(PROGRAM);
    // IMPORTS_PER_CALL + 2 known schedules paying `payee`, already scanned up to the tip.
    let per_call = discover::IMPORTS_PER_CALL;
    let total_known = per_call + 2;
    let mut state = discover::ScanState::fresh(CHAIN, &program, BLOCK_CREATE1);
    state.last_block = Some(BLOCK_CREATE1);
    state.tip_scanned = Some(BLOCK_CREATE1);
    let p =
        vesting_core::CreateParams::linear(id(&d.creator), id(&d.payee), [0; 32], 1_000, 0, 1_000);
    let schedule = vesting_core::create(p, 0).unwrap().0;
    let answer = {
        let full = vesting_program::ScheduleState {
            version: 1,
            nonce: [9; 32],
            asset: vesting_program::Asset::Native,
            schedule: Some(schedule.clone()),
            float: 0,
            per_claim: 0,
            pending: None,
        };
        json!({ "data": { "actor_states": { PROGRAM: borsh::to_vec(&full).unwrap() } } })
    };
    for i in 0..(total_known as u8) {
        state.schedules.insert(
            names::base58(&[40 + i; 32]),
            discover::Known {
                schedule: hex::encode(borsh::to_vec(&schedule).unwrap()),
                native: true,
                token_program: None,
                block: BLOCK_CREATE1,
                ..Default::default()
            },
        );
    }
    state.save(&module.dir).unwrap();
    start(&rpc, BLOCK_CREATE1);
    for _ in 0..per_call {
        rpc.push_ok("getAccountView", answer.clone());
    }
    let first = parse(module.discover(""));
    assert_eq!(
        first["found"].as_array().unwrap().len(),
        per_call,
        "{first}"
    );
    assert_eq!(first["incoming"], total_known);
    assert_eq!(first["pending"], 2);
    assert_eq!(first["done"], false);
    start(&rpc, BLOCK_CREATE1);
    for _ in 0..2 {
        rpc.push_ok("getAccountView", answer.clone());
    }
    let second = parse(module.discover(""));
    assert_eq!(second["found"].as_array().unwrap().len(), 2, "{second}");
    assert_eq!(second["pending"], 0);
    assert_eq!(second["done"], true);
    assert_eq!(calls(&rpc, "getBlockRange").len(), 0);
}

#[test]
fn get_block_range_halves_on_error_down_to_one() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    // Four blocks [2776, 2779]: errors halve 4 -> 2 -> 1 before succeeding on [2776, 2776].
    // After succeeding at span 1, span doubles to 2 ([2777, 2778]) then 4 ([2779, 2779]).
    start(&rpc, 2779);
    rpc.push_ok("getBlockRange", json!({})); // [2776, 2779] fails
    rpc.push_ok("getBlockRange", json!({})); // [2776, 2777] fails
    rpc.push_ok("getBlockRange", block_2776()); // [2776, 2776] succeeds
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getBlockRange", empty_range(2777, 2778));
    rpc.push_ok("getBlockRange", empty_range(2779, 2779));
    rpc.push_ok("getAccountView", view_s1()); // import
    let res = parse(module.discover(""));
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["done"], true);
    assert_eq!(res["to_block"], 2779);
    assert_eq!(res["found"], json!([d.s1]));
    assert_eq!(
        calls(&rpc, "getBlockRange"),
        vec![
            json!([2776, 2779]),
            json!([2776, 2777]),
            json!([2776, 2776]),
            json!([2777, 2778]),
            json!([2779, 2779]),
        ]
    );
    // At a 1-block range, an error gives up without looping and keeps pacing between calls.
    module.set_scan_pacing(Duration::from_millis(15), Duration::from_secs(60));
    start(&rpc, 2781);
    rpc.push_ok("getBlockRange", json!({})); // [2780, 2781] fails
    rpc.push_ok("getBlockRange", json!({})); // [2780, 2780] fails -> gives up
    let t = std::time::Instant::now();
    let failed = parse(module.discover(""));
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(failed["to_block"], 2779);
    assert!(
        t.elapsed() >= Duration::from_millis(35),
        "expected paced calls across halving"
    );
    assert_eq!(
        calls(&rpc, "getBlockRange")[5..],
        [json!([2780, 2781]), json!([2780, 2780])]
    );
}

#[test]
fn discover_persists_halved_span_across_budget_exceeded_calls_and_advances() {
    let _serial = lock();
    let d = derived();

    struct SpanLimitRpc {
        tip: u64,
        max_span: u64,
        fail_delay: Duration,
        ranges: std::sync::Mutex<Vec<(u64, u64)>>,
    }

    impl vesting_sdk::names::Transport for SpanLimitRpc {
        fn call(&self, method: &str, params: Value) -> Result<Value, vesting_sdk::names::RpcError> {
            match method {
                "getChannelId" => Ok(chain_id()),
                "getLastBlockId" => Ok(json!(self.tip)),
                "getBlockRange" => {
                    let from = params[0].as_u64().unwrap();
                    let to = params[1].as_u64().unwrap();
                    self.ranges.lock().unwrap().push((from, to));
                    let span = to.saturating_sub(from) + 1;
                    if span > self.max_span {
                        std::thread::sleep(self.fail_delay);
                        return Err(vesting_sdk::names::RpcError::Server {
                            code: vesting_sdk::rpc_guard::GUARD_ERROR_CODE,
                            message: vesting_sdk::rpc_guard::TOO_LARGE.into(),
                        });
                    }
                    Ok(empty_range(from, to))
                }
                other => Err(vesting_sdk::names::RpcError::Server {
                    code: -32601,
                    message: format!("unexpected method {other}"),
                }),
            }
        }
    }

    let floor = 3800;
    let tip = 3900;
    let fake = Arc::new(SpanLimitRpc {
        tip,
        max_span: 12,
        fail_delay: Duration::from_millis(60),
        ranges: std::sync::Mutex::new(Vec::new()),
    });
    let rpc_dummy = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc_dummy, floor);
    module.set_scan_client(RpcClient::new(fake.clone()));
    // Each oversized failure exceeds the 40 ms budget, matching the real-world 10 s budget wedge.
    module.set_scan_pacing(Duration::ZERO, Duration::from_millis(40));
    give(&mut module, &[d.payee.as_str()]);

    // Job J #1b: oversized ("too large" / -32008) failures shrink immediately down to a working
    // size within the first call (never returning a red error or waiting a minute), remember the
    // working span (12) so later calls never bounce back into oversized ranges, and advance to tip.
    let first = parse(module.discover(""));
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["tip_scanned"], tip, "{first}");
    assert_eq!(first["to_block"], 3811, "{first}");
    let saved = discover::ScanState::load(&module.dir).unwrap();
    assert_eq!(saved.span, Some(12), "{saved:?}");
    assert_eq!(saved.span_cap, Some(12), "{saved:?}");

    // Subsequent calls keep advancing to_block at the remembered working span until tip is reached.
    let mut last_seen = 3811u64;
    let mut reached_tip = false;
    for _ in 0..40 {
        let res = parse(module.discover(""));
        assert_eq!(
            res["ok"], true,
            "never fails with TOO_LARGE once shrunk: {res}"
        );
        if let Some(to_block) = res["to_block"].as_u64() {
            assert!(to_block >= last_seen);
            last_seen = to_block;
        }
        if res["ok"] == true && res["done"] == true {
            reached_tip = true;
            break;
        }
    }
    assert!(reached_tip, "scan did not reach tip; stuck at {last_seen}");
    assert_eq!(last_seen, tip);
    let seen_ranges = fake.ranges.lock().unwrap().clone();
    // Call 1 shrank newest-first from tip (3900): 100 -> 50 -> 25 -> 12.
    assert_eq!(seen_ranges[0], (3801, 3900));
    assert_eq!(seen_ranges[1], (3851, 3900));
    assert_eq!(seen_ranges[2], (3876, 3900));
    assert_eq!(seen_ranges[3], (3889, 3900));
    // Every subsequent request respected the remembered working size (<= 12).
    assert!(seen_ranges[4..].iter().all(|(a, b)| b - a + 1 <= 12));
}

#[test]
fn short_or_gapped_block_range_never_skips_blocks() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    // RPC returns only 2776..=2777 for [2776, 2779]: next range must start at 2778.
    start(&rpc, 2779);
    rpc.push_ok(
        "getBlockRange",
        range_with(2776, 2777, BLOCK_CREATE1, block_2776()),
    );
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getBlockRange", empty_range(2778, 2779));
    rpc.push_ok("getAccountView", view_s1()); // import
    let res = parse(module.discover(""));
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["to_block"], 2779);
    assert_eq!(res["done"], true);
    assert_eq!(
        calls(&rpc, "getBlockRange"),
        vec![json!([2776, 2779]), json!([2778, 2779])]
    );
    // A gap (2780 and 2782 without 2781) advances only to 2780, then asks [2781, 2782].
    start(&rpc, 2782);
    rpc.push_ok(
        "getBlockRange",
        Value::Array(vec![empty_block(2780), empty_block(2782)]),
    );
    rpc.push_ok("getBlockRange", empty_range(2781, 2782));
    let gapped = parse(module.discover(""));
    assert_eq!(gapped["ok"], true, "{gapped}");
    assert_eq!(gapped["to_block"], 2782);
    assert_eq!(
        calls(&rpc, "getBlockRange")[2..],
        [json!([2780, 2782]), json!([2781, 2782])]
    );
    // Missing `next` (empty list or starts at next+1): errors and does not advance last_block.
    start(&rpc, 2784);
    rpc.push_ok("getBlockRange", json!([]));
    let empty = parse(module.discover(""));
    assert_eq!(empty["ok"], false, "{empty}");
    assert_eq!(empty["to_block"], 2782);
    start(&rpc, 2784);
    rpc.push_ok("getBlockRange", Value::Array(vec![empty_block(2784)]));
    let missing_next = parse(module.discover(""));
    assert_eq!(missing_next["ok"], false, "{missing_next}");
    assert_eq!(missing_next["to_block"], 2782);
}

#[test]
fn imports_skip_after_scan_error_respect_budget_and_stop_on_first_error() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    let program = id(PROGRAM);
    let mut state = discover::ScanState::fresh(CHAIN, &program, BLOCK_CREATE1);
    state.last_block = Some(BLOCK_CREATE1);
    let p =
        vesting_core::CreateParams::linear(id(&d.creator), id(&d.payee), [0; 32], 1_000, 0, 1_000);
    let schedule = vesting_core::create(p, 0).unwrap().0;
    for i in 0..3u8 {
        state.schedules.insert(
            names::base58(&[50 + i; 32]),
            discover::Known {
                schedule: hex::encode(borsh::to_vec(&schedule).unwrap()),
                native: true,
                token_program: None,
                block: BLOCK_CREATE1,
                ..Default::default()
            },
        );
    }
    state.save(&module.dir).unwrap();

    // 1. Scan error: import loop is skipped completely (zero getAccountView calls).
    start(&rpc, BLOCK_CREATE1 + 1);
    rpc.push_ok("getBlockRange", json!({}));
    let scan_err = parse(module.discover(""));
    assert_eq!(scan_err["ok"], false, "{scan_err}");
    assert!(calls(&rpc, "getAccountView").is_empty());

    // 2. Import error: stops at the first failing import instead of attempting all 3.
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getAccountView", json!({}));
    let imp_err = parse(module.discover(""));
    assert_eq!(imp_err["ok"], false, "{imp_err}");
    assert_eq!(calls(&rpc, "getAccountView").len(), 1);

    // 3. Exhausted time budget before imports: makes no import calls and reports done: false.
    module.set_scan_pacing(Duration::ZERO, Duration::ZERO);
    start(&rpc, BLOCK_CREATE1);
    let budgeted = parse(module.discover(""));
    assert_eq!(budgeted["ok"], true, "{budgeted}");
    assert_eq!(budgeted["done"], false);
    assert_eq!(budgeted["found"], json!([]));
    assert_eq!(budgeted["incoming"], 3);
    assert_eq!(calls(&rpc, "getAccountView").len(), 1);
}

#[test]
fn tip_below_last_block_resets_scan_state() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    let program = id(PROGRAM);
    let mut old = discover::ScanState::fresh(CHAIN, &program, BLOCK_CREATE1);
    old.last_block = Some(40_000);
    old.tip = 40_000;
    old.schedules.insert(
        names::base58(&[99u8; 32]),
        discover::Known {
            schedule: String::new(),
            native: true,
            token_program: None,
            block: 39_000,
            ..Default::default()
        },
    );
    old.save(&module.dir).unwrap();
    // Same chain_id, but tip (2776) is below last_block (40000): state resets from floor.
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1()); // import
    let res = parse(module.discover(""));
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["from_block"], BLOCK_CREATE1);
    assert_eq!(res["to_block"], BLOCK_CREATE1);
    assert_eq!(res["found"], json!([d.s1]));
    assert_eq!(res["known"], 1);
    assert_eq!(
        calls(&rpc, "getBlockRange"),
        vec![json!([BLOCK_CREATE1, BLOCK_CREATE1])]
    );
}

#[test]
fn creator_schedule_announced_when_transferred_to_creator_and_changed_flag() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.creator.as_str()]);
    // Block 2776: S1 is imported for creator (not beneficiary), so changed=true, found=[].
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1()); // import for creator role
    let first = parse(module.discover(""));
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["changed"], true);
    assert_eq!(first["found"], json!([]));
    assert_eq!(first["new"], json!([]));
    assert_eq!(first["incoming"], 0);

    // Idle poll: nothing changed.
    start(&rpc, BLOCK_CREATE1);
    let idle = parse(module.discover(""));
    assert_eq!(idle["changed"], false, "{idle}");
    assert_eq!(idle["found"], json!([]));

    // Block 2777 touches S1 again, now paying creator: already imported in backend, but
    // newly paying creator, so it is announced in found/new and sets changed=true.
    start(&rpc, BLOCK_CREATE1 + 1);
    rpc.push_ok(
        "getBlockRange",
        block_with_id(&block_2776(), BLOCK_CREATE1 + 1),
    );
    rpc.push_ok("getAccountView", view_s1_paying(&d.creator));
    rpc.push_ok("getAccountView", view_creator());
    let transferred = parse(module.discover(""));
    assert_eq!(transferred["ok"], true, "{transferred}");
    assert_eq!(transferred["changed"], true);
    assert_eq!(transferred["found"], json!([d.s1]));
    assert_eq!(transferred["new"][0]["id"], 0);
    assert_eq!(transferred["new"][0]["address_base58"], d.s1);
    assert_eq!(transferred["incoming"], 1);

    // Next poll: already announced, nothing changed.
    start(&rpc, BLOCK_CREATE1 + 1);
    let after = parse(module.discover(""));
    assert_eq!(after["changed"], false, "{after}");
    assert_eq!(after["found"], json!([]));
    assert_eq!(after["new"], json!([]));
}

#[test]
fn deleted_id_map_reimports_schedule_even_when_in_state_imported() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1()); // import
    assert_eq!(parse(module.discover(""))["found"], json!([d.s1]));
    assert!(discover::ScanState::load(&module.dir)
        .unwrap()
        .imported
        .contains(&d.s1));

    // Delete the backend's id map while state.imported still records S1.
    let net = module.effective_network().unwrap();
    let prog = net.program.unwrap();
    std::fs::remove_file(module.id_map_path("names", &net, &prog)).unwrap();
    let mut reopened = Module::new(&module.dir);
    reopened.set_chain_client(RpcClient::new(rpc.clone()));
    reopened.set_scan_client(RpcClient::new(rpc.clone()));
    reopened.set_scan_pacing(Duration::ZERO, Duration::from_secs(60));
    give(&mut reopened, &[d.payee.as_str()]);

    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getAccountView", view_s1()); // re-import into fresh id map
    let res = parse(reopened.discover(""));
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["changed"], true);

    rpc.push_ok("getAccountView", clock(1796268400000));
    rpc.push_ok("getAccountView", view_s1());
    let listed = parse(reopened.list());
    assert_eq!(listed["schedules"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["schedules"][0]["address"], hex::encode(id(&d.s1)));
}

#[test]
fn idle_discover_does_not_rewrite_state_file() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1());
    assert_eq!(parse(module.discover(""))["ok"], true);

    // Rewrite with pretty JSON (contains newlines); save() writes compact JSON (no newlines).
    let path = discover::ScanState::path(&module.dir);
    let saved = discover::ScanState::load(&module.dir).unwrap();
    assert!(!saved.touched.is_empty(), "touched is preserved");
    let pretty = serde_json::to_vec_pretty(&saved).unwrap();
    assert!(pretty.contains(&b'\n'));
    std::fs::write(&path, &pretty).unwrap();

    start(&rpc, BLOCK_CREATE1);
    let idle = parse(module.discover(""));
    assert_eq!(idle["ok"], true, "{idle}");
    assert_eq!(idle["done"], true);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        pretty,
        "idle discover must not rewrite vesting-discover.json"
    );
}

#[test]
fn near_u64_max_blocks_and_overflowing_milestone_do_not_panic() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, u64::MAX - 1);
    give(&mut module, &[d.payee.as_str()]);
    // Scan blocks [u64::MAX - 1, u64::MAX] without overflow.
    start(&rpc, u64::MAX);
    rpc.push_ok("getBlockRange", empty_range(u64::MAX - 1, u64::MAX));
    let res = parse(module.discover(""));
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["to_block"], u64::MAX);
    assert_eq!(res["done"], true);
    let saved = discover::ScanState::load(&module.dir).unwrap();
    assert_eq!(saved.next_block(), None);

    // Calling again at u64::MAX does not wrap or rescan.
    start(&rpc, u64::MAX);
    let again = parse(module.discover(""));
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!(again["done"], true);
    assert_eq!(again["from_block"], Value::Null);
    assert_eq!(calls(&rpc, "getBlockRange").len(), 1);

    // Crafted milestone schedule whose signalled tranches sum past u128::MAX saturates safely.
    let mut bad = vesting_core::Schedule {
        creator: id(&d.creator),
        beneficiary: id(&d.payee),
        token: [0u8; 32],
        total: u128::MAX,
        claimed: 0,
        kind: vesting_core::ScheduleKind::Milestone {
            tranches: vec![u128::MAX, 1],
        },
        cancelable: false,
        transferable: false,
        cancel_authority: id(&d.creator),
        milestone_authority: id(&d.creator),
        signalled: vec![3],
        cancelled: None,
        last_time: 0,
        version: vesting_core::STATE_VERSION,
    };
    assert_eq!(bad.signalled_total(), u128::MAX);
    assert_eq!(discover::status(&bad, 0), "claimable");
    let mut state = discover::ScanState::fresh(CHAIN, &id(PROGRAM), 0);
    state.schedules.insert(
        d.s1.clone(),
        discover::Known {
            schedule: hex::encode(borsh::to_vec(&bad).unwrap()),
            native: true,
            token_program: None,
            block: 1,
            ..Default::default()
        },
    );
    state.save(&module.dir).unwrap();
    let inc = parse(module.incoming(&json!([d.payee]).to_string()));
    assert_eq!(inc["ok"], true, "{inc}");
    assert_eq!(inc["schedules"][0]["status"], "claimable");
    assert_eq!(inc["schedules"][0]["claimable"], u128::MAX.to_string());
    bad.claimed = u128::MAX;
    assert_eq!(discover::status(&bad, 0), "closed");
}

#[test]
fn save_writes_atomically_and_leaves_no_tmp_file() {
    let (dir, _guard) = make_temp_dir("vesting-discover-save");
    let mut state = discover::ScanState::fresh(CHAIN, &id(PROGRAM), BLOCK_CREATE1);
    state.last_block = Some(BLOCK_CREATE1);
    state.tip = BLOCK_CREATE1;
    state.save(&dir).unwrap();
    assert!(discover::ScanState::path(&dir).exists());
    assert!(!dir.join(format!("{}.tmp", discover::STATE_FILE)).exists());
    assert_eq!(discover::ScanState::load(&dir), Some(state));
}

#[test]
fn another_zone_id_resets_scan_state_and_isolates_id_map() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);

    // The captured getZoneId fixture matches the testnet zone id.
    assert_eq!(zone_id(), json!(ZONE));

    // 1. id_map_path scopes by (zone_id, chain_id, program), so changing zone_id or program
    // gives a fresh ID map and never queries dead schedules from an older deployment.
    let mut net_a = module.effective_network().unwrap();
    net_a.chain_id = CHAIN.to_string();
    net_a.zone_id = ZONE.to_string();
    let mut net_b = net_a.clone();
    net_b.zone_id = "bb".repeat(32);
    let prog_a = id(PROGRAM);
    let prog_b = [0x77u8; 32];
    assert_ne!(
        module.id_map_path("names", &net_a, &prog_a),
        module.id_map_path("names", &net_b, &prog_a)
    );
    assert_ne!(
        module.id_map_path("names", &net_a, &prog_a),
        module.id_map_path("names", &net_a, &prog_b)
    );
    assert_ne!(
        module.id_map_path("lez", &net_a, &prog_a),
        module.id_map_path("lez", &net_b, &prog_a)
    );

    // Import S1 under PROGRAM, then switch to prog_b: list() must not query S1.
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1()); // import
    assert_eq!(parse(module.discover(""))["found"], json!([d.s1]));

    module.set_chain_client(RpcClient::new(rpc.clone()));
    let switched =
        parse(module.configure(&json!({ "program": names::base58(&prog_b) }).to_string()));
    assert_eq!(switched["ok"], true, "{switched}");
    let views_before = calls(&rpc, "getAccountView").len();
    rpc.push_ok("getAccountView", clock(1796268400000));
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["schedules"], json!([]));
    // Only the clock read ran; zero getAccountView calls for dead schedule S1.
    assert_eq!(calls(&rpc, "getAccountView").len(), views_before + 1);

    // 2. ScanState keys on zone_id as well as (chain_id, program).
    let p =
        vesting_core::CreateParams::linear(id(&d.creator), id(&d.payee), [0; 32], 1_000, 0, 1_000);
    let schedule = vesting_core::create(p, 0).unwrap().0;
    let mut saved = discover::ScanState::fresh_in_zone(CHAIN, ZONE, &prog_a, BLOCK_CREATE1);
    saved.last_block = Some(BLOCK_CREATE1);
    saved.schedules.insert(
        d.s1.clone(),
        discover::Known {
            schedule: hex::encode(borsh::to_vec(&schedule).unwrap()),
            native: true,
            token_program: None,
            block: BLOCK_CREATE1,
            ..Default::default()
        },
    );
    saved.save(&module.dir).unwrap();

    // Switch settings back to PROGRAM with zone_id "bb..": incoming() ignores ZONE scan,
    // and discover() resets ScanState to zone "bb..".
    module.settings.program = String::new();
    module.settings.zone_id = "bb".repeat(32);
    let inc = parse(module.incoming(&json!([d.payee]).to_string()));
    assert_eq!(inc["ok"], true, "{inc}");
    assert_eq!(inc["schedules"], json!([]));

    rpc.push_ok("getChannelId", chain_id());
    rpc.push_ok("getZoneId", json!("bb".repeat(32)));
    rpc.push_ok("getLastBlockId", json!(BLOCK_CREATE1));
    rpc.push_ok("getBlockRange", empty_range(BLOCK_CREATE1, BLOCK_CREATE1));
    let reset = parse(module.discover(""));
    assert_eq!(reset["ok"], true, "{reset}");
    assert_eq!(reset["known"], 0);
    assert_eq!(reset["from_block"], BLOCK_CREATE1);
    assert_eq!(
        discover::ScanState::load(&module.dir).unwrap().zone_id,
        "bb".repeat(32)
    );
}

#[test]
fn discover_and_incoming_skip_non_canonical_token_schedules_with_reason() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    let canonical_tp = [0x88u8; 32];
    module.set_chain_client(RpcClient::new(rpc.clone()));
    assert_eq!(
        parse(
            module.configure(&json!({ "token_program": names::base58(&canonical_tp) }).to_string())
        )["ok"],
        true
    );
    give(&mut module, &[d.payee.as_str()]);
    let net = module.effective_network().unwrap();
    let program = net.program.unwrap();
    let rogue_tp = [0x91u8; 32];
    let tok_def = [0x62u8; 32];

    let native_sched = vesting_core::create(
        vesting_core::CreateParams::linear(id(&d.creator), id(&d.payee), [0; 32], 1_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;
    let tok_sched = vesting_core::create(
        vesting_core::CreateParams::linear(id(&d.creator), id(&d.payee), tok_def, 2_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;
    let addr_native = names::base58(&[0x70u8; 32]);
    let addr_canon = names::base58(&[0x71u8; 32]);
    let addr_rogue = names::base58(&[0x72u8; 32]);

    let mut state = discover::ScanState::fresh(CHAIN, &program, BLOCK_CREATE1);
    state.last_block = Some(BLOCK_CREATE1);
    state.schedules.insert(
        addr_native.clone(),
        discover::Known {
            schedule: hex::encode(borsh::to_vec(&native_sched).unwrap()),
            native: true,
            token_program: None,
            block: BLOCK_CREATE1,
            ..Default::default()
        },
    );
    state.schedules.insert(
        addr_canon.clone(),
        discover::Known {
            schedule: hex::encode(borsh::to_vec(&tok_sched).unwrap()),
            native: false,
            token_program: Some(names::base58(&canonical_tp)),
            block: BLOCK_CREATE1,
            ..Default::default()
        },
    );
    state.schedules.insert(
        addr_rogue.clone(),
        discover::Known {
            schedule: hex::encode(borsh::to_vec(&tok_sched).unwrap()),
            native: false,
            token_program: Some(names::base58(&rogue_tp)),
            block: BLOCK_CREATE1,
            ..Default::default()
        },
    );
    state.save(&module.dir).unwrap();

    let view_of = |s: &vesting_core::Schedule, asset: vesting_program::Asset| {
        let full = vesting_program::ScheduleState {
            version: 1,
            nonce: [9; 32],
            asset,
            schedule: Some(s.clone()),
            float: 0,
            per_claim: 0,
            pending: None,
        };
        json!({ "data": { "actor_states": { PROGRAM: borsh::to_vec(&full).unwrap() } } })
    };
    let cfg_view = {
        let cfg = vesting_program::ConfigState {
            tag: vesting_program::CONFIG_STATE_TAG,
            version: vesting_program::CONFIG_VERSION,
            token_program: lee_core::account::AccountId::new(canonical_tp),
        };
        json!({ "data": { "actor_states": { PROGRAM: borsh::to_vec(&cfg).unwrap() } } })
    };

    // 1. Before InitConfig: only native schedule is imported; both token schedules are skipped with reason.
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getAccountView", json!({ "data": { "actor_states": {} } })); // uninit (C, V)
    rpc.push_ok(
        "getAccountView",
        view_of(&native_sched, vesting_program::Asset::Native),
    );
    let before_init = parse(module.discover(""));
    assert_eq!(before_init["ok"], true, "{before_init}");
    assert_eq!(before_init["found"], json!([addr_native]));
    assert_eq!(
        before_init["skipped_non_canonical"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "{before_init}"
    );
    assert_eq!(
        before_init["skipped_reason"],
        "Vest only accepts tokens made with the network's token program."
    );

    // 2. After InitConfig: canonical token schedule is imported; rogue schedule is still skipped.
    let canon_asset = vesting_program::Asset::Token {
        program: lee_core::account::AccountId::new(canonical_tp),
        definition: lee_core::account::AccountId::new(tok_def),
    };
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getAccountView", cfg_view.clone()); // discover's (C, V) check
    rpc.push_ok("getAccountView", view_of(&tok_sched, canon_asset)); // import schedule view
    rpc.push_ok("getAccountView", cfg_view); // backend import's (C, V) check
    let after_init = parse(module.discover(""));
    assert_eq!(after_init["ok"], true, "{after_init}");
    assert_eq!(after_init["found"], json!([addr_canon]));
    assert_eq!(after_init["skipped_non_canonical"], json!([addr_rogue]));
    assert_eq!(
        after_init["skipped_reason"],
        "Vest only accepts tokens made with the network's token program."
    );

    // 3. incoming() returns native + canonical token schedules and reports the rogue one as skipped.
    let inc = parse(module.incoming(&json!([d.payee]).to_string()));
    assert_eq!(inc["ok"], true, "{inc}");
    assert_eq!(inc["schedules"].as_array().unwrap().len(), 2, "{inc}");
    assert_eq!(inc["skipped_non_canonical"], json!([addr_rogue]));
    assert_eq!(
        inc["skipped_reason"],
        "Vest only accepts tokens made with the network's token program."
    );
}

// ── Two deployments: the network's own Vest program and an earlier one ───────────────

/// The new testnet Vest program; the real fixtures' program (`PROGRAM`) is its earlier one.
const NEW_PROGRAM: &str = "Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE";
const OLD_TOKEN: &str = "DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD";

/// The scripted chain's network file naming `NEW_PROGRAM` (first block `own_floor`) and the
/// real fixtures' `PROGRAM` as its earlier deployment (first block `earlier_floor`).
fn two_deployments_file(dir: &Path, own_floor: u64, earlier_floor: u64) -> PathBuf {
    let file = dir.join("two.json");
    std::fs::write(
        &file,
        json!({
            "format": "names-network/2", "lez": "0.4", "name": "Scripted",
            "rpc": "http://127.0.0.1:9", "chain_id": "",
            "programs": {
                "vesting": { "id": NEW_PROGRAM, "floor_block": own_floor },
                "vesting_legacy": [
                    { "id": PROGRAM, "floor_block": earlier_floor, "token": OLD_TOKEN }
                ]
            }
        })
        .to_string(),
    )
    .unwrap();
    file
}

/// Switch `module` to the two-deployments network file (the readers of both point at `rpc`).
fn use_two_deployments(
    module: &mut Module,
    rpc: &Arc<MockRpc>,
    own_floor: u64,
    earlier_floor: u64,
) {
    let file = two_deployments_file(&module.dir, own_floor, earlier_floor);
    module.set_chain_client(RpcClient::new(rpc.clone()));
    module.set_earlier_chain_client(RpcClient::new(rpc.clone()));
    let answer = parse(module.configure(
        &json!({ "signer": "names", "network_file": file.display().to_string() }).to_string(),
    ));
    assert_eq!(answer["ok"], true, "{answer}");
}

#[test]
fn discover_reads_both_deployments_and_finds_the_earlier_one_s_schedules() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    use_two_deployments(&mut module, &rpc, BLOCK_CREATE1, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    // The chain id and the tip once; the block once for each program; the earlier program's
    // touched accounts and its import.
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776()); // the network's own program: nothing of it
    rpc.push_ok("getBlockRange", block_2776()); // the earlier program: S1 and its creator
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1()); // the import's own check
    let found = parse(module.discover(""));
    assert_eq!(found["ok"], true, "{found}");
    assert_eq!(found["done"], true);
    assert_eq!(found["from_block"], BLOCK_CREATE1);
    assert_eq!(found["to_block"], BLOCK_CREATE1);
    assert_eq!(found["found"], json!([d.s1]));
    assert_eq!(found["new"][0]["id"], EARLIER_ID_BASE);
    assert_eq!(found["new"][0]["number"], 0);
    assert_eq!(found["new"][0]["earlier"], true);
    assert_eq!(found["new"][0]["program"], PROGRAM);
    assert_eq!(found["incoming"], 1);
    assert_eq!(found["known"], 1);
    assert_eq!(found["earlier"][0]["program"], PROGRAM);
    assert_eq!(found["earlier"][0]["to_block"], BLOCK_CREATE1);
    assert_eq!(found["earlier"][0]["done"], true);
    assert_eq!(calls(&rpc, "getChannelId").len(), 1);
    assert_eq!(calls(&rpc, "getLastBlockId").len(), 1);
    assert_eq!(
        calls(&rpc, "getBlockRange"),
        vec![
            json!([BLOCK_CREATE1, BLOCK_CREATE1]),
            json!([BLOCK_CREATE1, BLOCK_CREATE1])
        ]
    );
    assert_eq!(
        viewed(&rpc),
        vec![d.s1.clone(), d.creator.clone(), d.s1.clone()]
    );
    assert!(calls(&rpc, "getAccountView")
        .iter()
        .all(|p| p[0]["program_account_id"] == PROGRAM));
    // Each program has its own scan state.
    assert_eq!(
        discover::ScanState::load(&module.dir).unwrap().program,
        NEW_PROGRAM
    );
    let earlier_file = discover::earlier_state_file(&id(PROGRAM));
    assert_eq!(
        discover::ScanState::load_from(&module.dir, &earlier_file)
            .unwrap()
            .program,
        PROGRAM
    );

    // list(): the schedule, with the program it lives in and its own token program.
    rpc.push_ok("getAccountView", clock(1796268400000));
    rpc.push_ok("getAccountView", view_s1());
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    let row = &listed["schedules"][0];
    assert_eq!(row["id"], EARLIER_ID_BASE);
    assert_eq!(row["number"], 0);
    assert_eq!(row["earlier"], true);
    assert_eq!(row["program"], PROGRAM);
    assert_eq!(row["token_program"], OLD_TOKEN);
    assert_eq!(row["address"], hex::encode(id(&d.s1)));
    assert_eq!(row["mine"]["beneficiary"], true);

    // incoming(): from both scans, no network read.
    let before = rpc.calls().len();
    let mine = parse(module.incoming(&json!([d.payee]).to_string()));
    assert_eq!(mine["ok"], true, "{mine}");
    assert_eq!(mine["schedules"][0]["address_base58"], d.s1);
    assert_eq!(mine["schedules"][0]["earlier"], true);
    assert_eq!(mine["schedules"][0]["program"], PROGRAM);
    assert_eq!(mine["schedules"][0]["status"], "claimable");
    assert_eq!(rpc.calls().len(), before);

    // At the tip: nothing read, nothing announced twice.
    start(&rpc, BLOCK_CREATE1);
    let again = parse(module.discover(""));
    assert_eq!(again["done"], true, "{again}");
    assert_eq!(again["found"], json!([]));
    assert_eq!(again["incoming"], 1);
    assert_eq!(calls(&rpc, "getBlockRange").len(), 2);
}

#[test]
fn the_first_deployment_s_scan_and_ids_carry_over_when_it_becomes_the_earlier_one() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    // Before: PROGRAM is the network's own program; S1 is found and imported as schedule 0.
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1());
    let first = parse(module.discover(""));
    assert_eq!(first["found"], json!([d.s1]), "{first}");
    assert_eq!(first["new"][0]["id"], 0);

    // After: the profile names NEW_PROGRAM and keeps PROGRAM as the earlier deployment.
    use_two_deployments(&mut module, &rpc, BLOCK_CREATE1, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776()); // only the new program starts from its floor
    let after = parse(module.discover(""));
    assert_eq!(after["ok"], true, "{after}");
    assert_eq!(after["done"], true);
    // The earlier program's scan carried over: nothing read again, nothing announced again.
    assert_eq!(after["found"], json!([]));
    assert_eq!(after["incoming"], 1);
    assert_eq!(after["earlier"][0]["to_block"], BLOCK_CREATE1);
    assert_eq!(calls(&rpc, "getBlockRange").len(), 2);
    assert_eq!(viewed(&rpc).len(), 3);

    // The schedule keeps its place in the earlier program's id map: listed as its id there.
    rpc.push_ok("getAccountView", clock(1796268400000));
    rpc.push_ok("getAccountView", view_s1());
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["schedules"].as_array().unwrap().len(), 1);
    assert_eq!(listed["schedules"][0]["id"], EARLIER_ID_BASE);
    assert_eq!(listed["schedules"][0]["number"], 0);
    assert_eq!(listed["schedules"][0]["program"], PROGRAM);
}

#[test]
fn list_directly_adopts_known_wallet_schedules_from_existing_scan_and_own_finishes_before_earlier()
{
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);

    // 1. Read-only scan discovers S1 into `vesting-discover.json` (no wallet accounts yet).
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    let ro = parse(module.discover(""));
    assert_eq!(ro["ok"], true, "{ro}");
    assert_eq!(ro["done"], true);
    assert_eq!(ro["known"], 1);

    // 2. Wallet opens with beneficiary account: `list()` directly looks up & imports S1 from
    //    `vesting-discover.json` without needing another `discover()` scan!
    give(&mut module, &[d.payee.as_str()]);
    rpc.push_ok("getAccountView", clock(1796268400000));
    rpc.push_ok("getAccountView", view_s1()); // direct import lookup
    rpc.push_ok("getAccountView", view_s1()); // list_here state read
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    let rows = listed["schedules"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{listed}");
    assert_eq!(rows[0]["address_base58"], d.s1);
    assert_eq!(rows[0]["mine"]["beneficiary"], true);

    // 3. When `own` deployment is not done yet (max_blocks = 1 < range), `discover()` scans `own`'s
    //    tip first AND gives `earlier` its share of chunks on the same call (Job N #4).
    use_two_deployments(&mut module, &rpc, BLOCK_CREATE1, BLOCK_CREATE1);
    start(&rpc, BLOCK_CREATE1 + 5);
    rpc.push_ok(
        "getBlockRange",
        empty_range(BLOCK_CREATE1 + 5, BLOCK_CREATE1 + 5),
    ); // 1 newest block for own; 5 older blocks left
    rpc.push_ok(
        "getBlockRange",
        empty_range(BLOCK_CREATE1 + 1, BLOCK_CREATE1 + 1),
    ); // 1 next block for earlier (adopted scan at BLOCK_CREATE1, gets its chunk share)
    let partial = parse(module.discover("1"));
    assert_eq!(partial["ok"], true, "{partial}");
    assert_eq!(partial["done"], false);
    assert_eq!(
        partial["earlier"][0]["to_block"],
        BLOCK_CREATE1 + 1,
        "earlier must receive its share of chunks while own is catching up: {partial}"
    );
}

#[test]
fn newest_first_tip_shrinks_32008_advances_pointer_and_imports_wallet_first() {
    let _serial = lock();
    let d = derived();
    let program = id(PROGRAM);

    // Scripted RPC simulating the live testnet bug:
    // - Tip starts at 16_430 (with a freshly created schedule for the wallet at block 16_430),
    //   then advances to 16_433 on call 2.
    // - Any getBlockRange with span > 8 fails with JSON-RPC -32008: "Response is too big".
    // - Old pending accounts exist from an earlier stalled scan at block 16_242.
    struct LiveLikeRpc {
        tip: std::sync::atomic::AtomicU64,
        max_span: u64,
        ranges: std::sync::Mutex<Vec<(u64, u64)>>,
        views_read: std::sync::Mutex<Vec<String>>,
        fresh_block: Value,
        fresh_block_id: u64,
        views: std::collections::BTreeMap<String, Value>,
    }

    impl vesting_sdk::names::Transport for LiveLikeRpc {
        fn call(&self, method: &str, params: Value) -> Result<Value, vesting_sdk::names::RpcError> {
            match method {
                "getChannelId" => Ok(chain_id()),
                "getLastBlockId" => Ok(json!(self.tip.load(std::sync::atomic::Ordering::SeqCst))),
                "getBlockRange" => {
                    let from = params[0].as_u64().unwrap();
                    let to = params[1].as_u64().unwrap();
                    self.ranges.lock().unwrap().push((from, to));
                    let span = to.saturating_sub(from) + 1;
                    if span > self.max_span {
                        return Err(vesting_sdk::names::RpcError::Server {
                            code: -32008,
                            message: "Response is too big".into(),
                        });
                    }
                    let blocks: Vec<Value> = (from..=to)
                        .map(|id| {
                            if id == self.fresh_block_id {
                                self.fresh_block.as_array().unwrap()[0].clone()
                            } else {
                                empty_block(id)
                            }
                        })
                        .collect();
                    Ok(Value::Array(blocks))
                }
                "getAccountView" => {
                    let acct = params[0]["account_id"].as_str().unwrap_or("").to_string();
                    self.views_read.lock().unwrap().push(acct.clone());
                    Ok(self.views.get(&acct).cloned().unwrap_or(Value::Null))
                }
                other => Err(vesting_sdk::names::RpcError::Server {
                    code: -32601,
                    message: format!("unexpected method {other}"),
                }),
            }
        }
    }

    let other_payee = names::base58(&[91u8; 32]);
    let other_sched_addr = names::base58(&[92u8; 32]);
    let wallet_known_addr = names::base58(&[93u8; 32]);
    let wallet_known_view = view_s1_paying(&d.payee);
    let other_sched_view = view_s1_paying(&other_payee);

    let mut views = std::collections::BTreeMap::new();
    views.insert(d.s1.clone(), view_s1());
    views.insert(d.creator.clone(), view_creator());
    views.insert(wallet_known_addr.clone(), wallet_known_view.clone());
    views.insert(other_sched_addr.clone(), other_sched_view.clone());

    let scripted = Arc::new(LiveLikeRpc {
        tip: std::sync::atomic::AtomicU64::new(16_430),
        max_span: 8,
        ranges: std::sync::Mutex::new(Vec::new()),
        views_read: std::sync::Mutex::new(Vec::new()),
        fresh_block: block_with_id(&block_2776(), 16_430),
        fresh_block_id: 16_430,
        views,
    });

    let rpc_dummy = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc_dummy, 16_000);
    module.set_chain_client(RpcClient::new(scripted.clone()));
    module.set_scan_client(RpcClient::new(scripted.clone()));
    // Re-open Names client with the scripted RPC so imports read from `scripted`.
    let net_file = module.settings.network_file.clone();
    assert_eq!(
        parse(
            module.configure(&json!({ "signer": "names", "network_file": net_file }).to_string())
        )["ok"],
        true
    );
    give(&mut module, &[d.payee.as_str()]);

    // Seed a stalled scan state at block 16_242 with 10 unrelated old pending accounts and
    // 2 already-known schedules (1 non-wallet, 1 wallet-owned not yet imported).
    let mut state = discover::ScanState::fresh(CHAIN, &program, 16_000);
    state.last_block = Some(16_242);
    state.tip = 16_426;
    for i in 0..10u8 {
        state.pending.push(names::base58(&[100 + i; 32]));
    }
    let decoded_wallet = decode_view_state(wallet_known_view, &id(&wallet_known_addr));
    let decoded_other = decode_view_state(other_sched_view, &id(&other_sched_addr));
    state.schedules.insert(
        wallet_known_addr.clone(),
        discover::known_of(&decoded_wallet, 16_200).unwrap(),
    );
    state.schedules.insert(
        other_sched_addr.clone(),
        discover::known_of(&decoded_other, 16_200).unwrap(),
    );
    state.save(&module.dir).unwrap();

    // Limit Call 1 to 10 blocks so it exercises tip-first shrink + wallet import priority
    // without draining the entire 188-block backlog in one go.
    let first = parse(module.discover("8"));
    assert_eq!(
        first["ok"], true,
        "-32008 must shrink immediately and never return a red error: {first}"
    );
    assert_eq!(first["tip"], 16_430);
    assert_eq!(first["tip_scanned"], 16_430);
    // Block pointer strictly advanced beyond 16_242.
    assert!(
        first["to_block"].as_u64().unwrap() > 16_242,
        "pointer must advance: {first}"
    );
    // Both the fresh schedule in block 16_430 AND the pre-existing wallet-owned known schedule
    // were imported on Call 1!
    let found_list: Vec<&str> = first["found"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        found_list.contains(&d.s1.as_str()),
        "fresh tip schedule must be found on Call 1: {first}"
    );
    assert!(
        found_list.contains(&wallet_known_addr.as_str()),
        "wallet-owned known schedule must import on Call 1: {first}"
    );
    // Verify the fresh tip accounts and wallet import were read BEFORE the 10 unrelated old pending accounts!
    let read_order = scripted.views_read.lock().unwrap().clone();
    let s1_pos = read_order.iter().position(|a| a == &d.s1).unwrap();
    let wallet_known_pos = read_order
        .iter()
        .position(|a| a == &wallet_known_addr)
        .unwrap();
    let old_pending_0 = names::base58(&[100u8; 32]);
    if let Some(old_pos) = read_order.iter().position(|a| a == &old_pending_0) {
        assert!(
            s1_pos < old_pos && wallet_known_pos < old_pos,
            "fresh tip and wallet-owned schedules must be read/imported before old unrelated pending: {read_order:?}"
        );
    }

    // Call 2: tip advances 16_430 -> 16_433. The first getBlockRange covers [16_431, 16_433]
    // immediately, and backlog chunks stay within the remembered working span (<= 8).
    let ranges_before_call2 = scripted.ranges.lock().unwrap().len();
    scripted
        .tip
        .store(16_433, std::sync::atomic::Ordering::SeqCst);
    let second = parse(module.discover("11"));
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(second["tip_scanned"], 16_433);
    assert!(
        second["to_block"].as_u64().unwrap() > first["to_block"].as_u64().unwrap(),
        "pointer must keep advancing: first={first}, second={second}"
    );
    let call2_ranges = scripted.ranges.lock().unwrap()[ranges_before_call2..].to_vec();
    assert_eq!(
        call2_ranges[0],
        (16_431, 16_433),
        "Call 2 must scan the new tip blocks first: {call2_ranges:?}"
    );
    assert!(
        call2_ranges.iter().all(|(a, b)| b - a + 1 <= 8),
        "must remember working span <= 8 and never hit -32008 again: {call2_ranges:?}"
    );
}

#[test]
fn discover_batches_pending_account_views_when_rpc_supports_batch() {
    let _serial = lock();
    let d = derived();
    let program = id(PROGRAM);

    struct BatchRpc {
        batch_calls: std::sync::atomic::AtomicUsize,
        single_views: std::sync::atomic::AtomicUsize,
        view_s1: Value,
        s1_addr: String,
    }

    impl vesting_sdk::names::Transport for BatchRpc {
        fn call(
            &self,
            method: &str,
            _params: Value,
        ) -> Result<Value, vesting_sdk::names::RpcError> {
            match method {
                "getChannelId" => Ok(chain_id()),
                "getLastBlockId" => Ok(json!(BLOCK_CREATE1)),
                "getAccountView" => {
                    self.single_views
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Ok(self.view_s1.clone())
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
            self.batch_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(params
                .iter()
                .map(|p| {
                    if p[0]["account_id"].as_str() == Some(self.s1_addr.as_str()) {
                        self.view_s1.clone()
                    } else {
                        Value::Null
                    }
                })
                .collect())
        }
    }

    let batch_rpc = Arc::new(BatchRpc {
        batch_calls: std::sync::atomic::AtomicUsize::new(0),
        single_views: std::sync::atomic::AtomicUsize::new(0),
        view_s1: view_s1(),
        s1_addr: d.s1.clone(),
    });
    let rpc_dummy = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc_dummy, BLOCK_CREATE1);
    module.set_chain_client(RpcClient::new(batch_rpc.clone()));
    module.set_scan_client(RpcClient::new(batch_rpc.clone()));
    let net_file = module.settings.network_file.clone();
    assert_eq!(
        parse(
            module.configure(&json!({ "signer": "names", "network_file": net_file }).to_string())
        )["ok"],
        true
    );
    give(&mut module, &[d.payee.as_str()]);

    let mut state = discover::ScanState::fresh(CHAIN, &program, BLOCK_CREATE1);
    state.last_block = Some(BLOCK_CREATE1);
    state.tip_scanned = Some(BLOCK_CREATE1);
    state.pending = vec![
        d.s1.clone(),
        names::base58(&[61u8; 32]),
        names::base58(&[62u8; 32]),
        names::base58(&[63u8; 32]),
        names::base58(&[64u8; 32]),
    ];
    state.save(&module.dir).unwrap();

    let res = parse(module.discover(""));
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["done"], true, "{res}");
    assert_eq!(res["found"], json!([d.s1]));
    assert_eq!(
        batch_rpc
            .batch_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "5 pending accounts should be read in 1 JSON-RPC batch call"
    );
    // Only the 1 import_account read used a single getAccountView call.
    assert_eq!(
        batch_rpc
            .single_views
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

#[test]
fn wallet_with_200_schedules_stays_within_read_budget_and_answers_user_reads_in_between() {
    let _serial = lock();
    let d = derived();
    let program = id(PROGRAM);

    // Scripted RPC counting EVERY network call (single or batch) and serving 200 schedules owned
    // by the wallet, plus clock/fee_state/token_definition for interactive user reads in between.
    struct TwoHundredRpc {
        total_reads: std::sync::atomic::AtomicUsize,
        tip: u64,
        clock_view: Value,
        views: std::collections::BTreeMap<String, Value>,
    }

    impl vesting_sdk::names::Transport for TwoHundredRpc {
        fn call(&self, method: &str, params: Value) -> Result<Value, vesting_sdk::names::RpcError> {
            self.total_reads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            match method {
                "getChannelId" => Ok(chain_id()),
                "getLastBlockId" => Ok(json!(self.tip)),
                "getBlockRange" => {
                    let from = params[0].as_u64().unwrap();
                    let to = params[1].as_u64().unwrap();
                    Ok(empty_range(from, to))
                }
                "getAccountView" => {
                    let acct = params[0]["account_id"].as_str().unwrap_or("");
                    let clock_acct = names::base58(
                        &vesting_program::clock::CLOCK_PROGRAM_ACCOUNT_ID.into_value(),
                    );
                    if acct == clock_acct {
                        return Ok(self.clock_view.clone());
                    }
                    Ok(self.views.get(acct).cloned().unwrap_or(Value::Null))
                }
                "getFeeState" => {
                    Ok(json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }))
                }
                other => Err(vesting_sdk::names::RpcError::Server {
                    code: -32601,
                    message: format!("unexpected method {other}"),
                }),
            }
        }
    }

    let creator = id(&d.creator);
    let payee = id(&d.payee);
    let mut views = std::collections::BTreeMap::new();
    let mut state = discover::ScanState::fresh(CHAIN, &program, BLOCK_CREATE1);
    state.last_block = Some(BLOCK_CREATE1 + 50);
    state.tip_scanned = Some(BLOCK_CREATE1 + 50);
    state.tip = BLOCK_CREATE1 + 50;

    // Seed 200 distinct wallet-owned schedules in the saved scan state (as after a read-only scan).
    for i in 0..200u16 {
        let mut addr_bytes = [0u8; 32];
        addr_bytes[0] = 0xA0;
        addr_bytes[1] = (i >> 8) as u8;
        addr_bytes[2] = (i & 0xFF) as u8;
        let addr_b58 = names::base58(&addr_bytes);
        let is_ben = i % 2 == 0;
        let p = vesting_core::CreateParams::linear(
            if is_ben { creator } else { payee },
            if is_ben { payee } else { creator },
            [0u8; 32],
            1_000 + u128::from(i),
            0,
            1_000,
        );
        let sched = vesting_core::create(p, 0).unwrap().0;
        let full = vesting_program::ScheduleState {
            version: 1,
            nonce: addr_bytes,
            asset: vesting_program::Asset::Native,
            schedule: Some(sched.clone()),
            float: 0,
            per_claim: 0,
            pending: None,
        };
        views.insert(
            addr_b58.clone(),
            json!({ "data": { "actor_states": { PROGRAM: borsh::to_vec(&full).unwrap() } } }),
        );
        state.schedules.insert(
            addr_b58,
            discover::Known {
                schedule: hex::encode(borsh::to_vec(&sched).unwrap()),
                native: true,
                token_program: None,
                block: BLOCK_CREATE1 + u64::from(i % 50),
                ..Default::default()
            },
        );
    }

    let scripted = Arc::new(TwoHundredRpc {
        total_reads: std::sync::atomic::AtomicUsize::new(0),
        tip: BLOCK_CREATE1 + 50,
        clock_view: clock(1_796_268_400_000),
        views,
    });
    let rpc_dummy = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc_dummy, BLOCK_CREATE1);
    module.set_chain_client(RpcClient::new(scripted.clone()));
    module.set_scan_client(RpcClient::new(scripted.clone()));
    let net_file = module.settings.network_file.clone();
    assert_eq!(
        parse(
            module.configure(&json!({ "signer": "names", "network_file": net_file }).to_string())
        )["ok"],
        true
    );
    state.save(&module.dir).unwrap();
    give(&mut module, &[d.payee.as_str()]);

    // 1. Run several `discover()` calls BEFORE `list()` so the 200-schedule import backlog is
    //    exercised directly. Every single `discover()` call must stay within MAX_READS_PER_CALL.
    let mut imported_so_far = 0usize;
    for step in 0..3 {
        let before = scripted
            .total_reads
            .load(std::sync::atomic::Ordering::SeqCst);
        let res = parse(module.discover("2000"));
        let used = scripted
            .total_reads
            .load(std::sync::atomic::Ordering::SeqCst)
            - before;
        assert_eq!(res["ok"], true, "discover step {step} failed: {res}");
        assert!(
            used <= discover::MAX_READS_PER_CALL,
            "discover step {step} used {used} network reads, exceeding MAX_READS_PER_CALL ({})",
            discover::MAX_READS_PER_CALL
        );
        assert_eq!(res["done"], false, "still importing 200 schedules: {res}");
        imported_so_far += res["found"].as_array().map_or(0, Vec::len);
        assert!(imported_so_far > 0, "discover must make forward progress");

        // Interleave a user read (`pre_claim_summary` on schedule 0) right between discover calls:
        // it must answer immediately on the very next call.
        let sum_before = scripted
            .total_reads
            .load(std::sync::atomic::Ordering::SeqCst);
        let summary = parse(module.pre_claim_summary(0, ""));
        let sum_used = scripted
            .total_reads
            .load(std::sync::atomic::Ordering::SeqCst)
            - sum_before;
        assert_eq!(
            summary["ok"], true,
            "user read pre_claim_summary between scans must succeed: {summary}"
        );
        assert!(
            sum_used <= 6,
            "user read pre_claim_summary must stay lightweight (used {sum_used} reads)"
        );
    }

    // 2. Now issue `list()` with all 200 schedules: adopting the remaining schedules and listing
    //    all 200 must stay within a tiny read budget (<= 2 reads: clock only, 0 per-schedule RPCs!).
    let list_before = scripted
        .total_reads
        .load(std::sync::atomic::Ordering::SeqCst);
    let listed = parse(module.list());
    let list_used = scripted
        .total_reads
        .load(std::sync::atomic::Ordering::SeqCst)
        - list_before;
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(
        listed["schedules"].as_array().unwrap().len(),
        200,
        "list() must return all 200 wallet schedules"
    );
    assert!(
        list_used <= discover::MAX_READS_PER_CALL,
        "list() for 200 schedules must not issue unbounded RPCs (used {list_used} reads)"
    );

    // 3. The following discover() finishes cleanly within read budget and reports own_known = 200.
    let final_before = scripted
        .total_reads
        .load(std::sync::atomic::Ordering::SeqCst);
    let done = parse(module.discover("2000"));
    let final_used = scripted
        .total_reads
        .load(std::sync::atomic::Ordering::SeqCst)
        - final_before;
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(done["done"], true, "{done}");
    assert_eq!(done["own_known"], 200);
    assert_eq!(done["own_done"], true);
    assert!(
        final_used <= discover::MAX_READS_PER_CALL,
        "final discover used {final_used} reads > {}",
        discover::MAX_READS_PER_CALL
    );
}

#[test]
fn scan_done_wallet_open_new_block_is_read_by_next_discover_call() {
    let _serial = lock();
    let d = derived();

    // Scripted RPC whose tip advances AFTER the scan has already finished with a wallet open.
    struct AdvancingTipRpc {
        tip: std::sync::atomic::AtomicU64,
        blocks: std::sync::Mutex<std::collections::BTreeMap<u64, Value>>,
        views: std::collections::BTreeMap<String, Value>,
        clock_view: Value,
    }

    impl vesting_sdk::names::Transport for AdvancingTipRpc {
        fn call(&self, method: &str, params: Value) -> Result<Value, vesting_sdk::names::RpcError> {
            match method {
                "getChannelId" => Ok(chain_id()),
                "getZoneId" => Ok(zone_id()),
                "getLastBlockId" => Ok(json!(self.tip.load(std::sync::atomic::Ordering::SeqCst))),
                "getBlockRange" => {
                    let from = params[0].as_u64().unwrap();
                    let to = params[1].as_u64().unwrap();
                    let map = self.blocks.lock().unwrap();
                    let list: Vec<Value> = (from..=to)
                        .map(|id| map.get(&id).cloned().unwrap_or_else(|| empty_block(id)))
                        .collect();
                    Ok(Value::Array(list))
                }
                "getAccountView" => {
                    let acct = params[0]["account_id"].as_str().unwrap_or("");
                    let clock_acct = names::base58(
                        &vesting_program::clock::CLOCK_PROGRAM_ACCOUNT_ID.into_value(),
                    );
                    if acct == clock_acct {
                        return Ok(self.clock_view.clone());
                    }
                    Ok(self.views.get(acct).cloned().unwrap_or(Value::Null))
                }
                other => Err(vesting_sdk::names::RpcError::Server {
                    code: -32601,
                    message: format!("unexpected method {other}"),
                }),
            }
        }
    }

    let mut initial_blocks = std::collections::BTreeMap::new();
    initial_blocks.insert(BLOCK_CREATE1, block_2776().as_array().unwrap()[0].clone());
    let mut views = std::collections::BTreeMap::new();
    views.insert(d.s1.clone(), view_s1());
    views.insert(d.s2.clone(), view_s2_before_transfer());
    views.insert(d.creator.clone(), view_creator());
    views.insert(d.payee.clone(), view_payee());

    let rpc = Arc::new(AdvancingTipRpc {
        tip: std::sync::atomic::AtomicU64::new(BLOCK_CREATE1 + 5),
        blocks: std::sync::Mutex::new(initial_blocks),
        views,
        clock_view: clock(1_796_268_400_000),
    });
    let (dir, _guard) = make_temp_dir("vesting-discover-follow");
    let net_file = dir.join("net.json");
    std::fs::write(
        &net_file,
        json!({
            "format": "names-network/2", "lez": "0.4", "name": "Scripted",
            "rpc": "http://127.0.0.1:9", "chain_id": "",
            "programs": { "vesting": { "id": PROGRAM, "floor_block": BLOCK_CREATE1 } }
        })
        .to_string(),
    )
    .unwrap();
    let mut module = Module::new(&dir);
    module.set_chain_client(RpcClient::new(rpc.clone()));
    module.set_scan_client(RpcClient::new(rpc.clone()));
    module.set_scan_pacing(Duration::ZERO, Duration::from_secs(60));
    let answer = parse(module.configure(
        &json!({ "signer": "names", "network_file": net_file.display().to_string() }).to_string(),
    ));
    assert_eq!(answer["ok"], true, "{answer}");
    // Open wallet with the payee account.
    give(&mut module, &[d.payee.as_str()]);

    // 1. Initial scan finishes at tip = BLOCK_CREATE1 + 5 (`done = true`, 1 schedule found).
    let first = parse(module.discover("2000"));
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["done"], true, "{first}");
    assert_eq!(first["to_block"], BLOCK_CREATE1 + 5, "{first}");
    assert_eq!(first["tip"], BLOCK_CREATE1 + 5, "{first}");
    assert_eq!(first["known"], 1, "{first}");

    // 2. Chain advances to a new block containing schedule s2 paying the open wallet.
    let new_tip = BLOCK_CREATE1 + 6;
    {
        let shifted = block_with_id(&block_2784(), new_tip)
            .as_array()
            .unwrap()
            .first()
            .unwrap()
            .clone();
        rpc.blocks.lock().unwrap().insert(new_tip, shifted);
    }
    rpc.tip.store(new_tip, std::sync::atomic::Ordering::SeqCst);

    // 3. The very next `discover` call with the wallet open reads the new block, finds s2,
    //    advances `to_block` to `new_tip`, and reports `changed = true`.
    let follow = parse(module.discover("2000"));
    assert_eq!(follow["ok"], true, "{follow}");
    assert_eq!(follow["done"], true, "{follow}");
    assert_eq!(follow["to_block"], new_tip, "{follow}");
    assert_eq!(follow["tip"], new_tip, "{follow}");
    assert_eq!(follow["changed"], true, "{follow}");
    assert_eq!(follow["known"], 2, "{follow}");
    let found = follow["found"].as_array().unwrap();
    assert!(
        found.iter().any(|v| v.as_str() == Some(d.s2.as_str())),
        "new schedule s2 must be discovered on the next call: {follow}"
    );
}

#[test]
fn tip_rollback_1_and_5_blocks_keeps_scan_position_and_found_schedules() {
    let _serial = lock();
    let d = derived();
    let program = id(PROGRAM);
    let creator = id(&d.creator);
    let payee = id(&d.payee);

    struct RollbackRpc {
        tip: std::sync::atomic::AtomicU64,
        ranges: std::sync::Mutex<Vec<(u64, u64)>>,
        clock_view: Value,
    }

    impl vesting_sdk::names::Transport for RollbackRpc {
        fn call(&self, method: &str, params: Value) -> Result<Value, vesting_sdk::names::RpcError> {
            match method {
                "getChannelId" => Ok(chain_id()),
                "getLastBlockId" => Ok(json!(self.tip.load(std::sync::atomic::Ordering::SeqCst))),
                "getBlockRange" => {
                    let from = params[0].as_u64().unwrap();
                    let to = params[1].as_u64().unwrap();
                    self.ranges.lock().unwrap().push((from, to));
                    Ok(empty_range(from, to))
                }
                "getAccountView" => {
                    let acct = params[0]["account_id"].as_str().unwrap_or("");
                    let clock_acct = names::base58(
                        &vesting_program::clock::CLOCK_PROGRAM_ACCOUNT_ID.into_value(),
                    );
                    if acct == clock_acct {
                        return Ok(self.clock_view.clone());
                    }
                    Ok(Value::Null)
                }
                other => Err(vesting_sdk::names::RpcError::Server {
                    code: -32601,
                    message: format!("unexpected method {other}"),
                }),
            }
        }
    }

    let scripted = Arc::new(RollbackRpc {
        tip: std::sync::atomic::AtomicU64::new(16_736),
        ranges: std::sync::Mutex::new(Vec::new()),
        clock_view: clock(1_796_268_400_000),
    });
    let rpc_dummy = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc_dummy, 12_900);
    module.set_chain_client(RpcClient::new(scripted.clone()));
    module.set_scan_client(RpcClient::new(scripted.clone()));
    let net_file = module.settings.network_file.clone();
    assert_eq!(
        parse(
            module.configure(&json!({ "signer": "names", "network_file": net_file }).to_string())
        )["ok"],
        true
    );
    give(&mut module, &[d.payee.as_str()]);

    // Seed a completed scan at tip 16_736 with 15 schedules (above LIST_LIVE_THRESHOLD = 10).
    let mut state = discover::ScanState::fresh(CHAIN, &program, 12_900);
    state.last_block = Some(16_736);
    state.tip_scanned = Some(16_736);
    state.tip = 16_736;
    for i in 0..15u8 {
        let mut addr = [0u8; 32];
        addr[0] = 0xB1;
        addr[1] = i;
        let sched = vesting_core::create(
            vesting_core::CreateParams::linear(
                creator,
                payee,
                [0u8; 32],
                1_000 + u128::from(i),
                0,
                1_000,
            ),
            0,
        )
        .unwrap()
        .0;
        state.schedules.insert(
            names::base58(&addr),
            discover::Known {
                schedule: hex::encode(borsh::to_vec(&sched).unwrap()),
                native: true,
                token_program: None,
                block: 16_000 + u64::from(i),
                ..Default::default()
            },
        );
    }
    state.save(&module.dir).unwrap();
    let initial_list = parse(module.list());
    assert_eq!(initial_list["schedules"].as_array().unwrap().len(), 15);

    // 1. Tip goes back by 1 block (16_736 -> 16_735): no reset, no rows lost.
    scripted
        .tip
        .store(16_735, std::sync::atomic::Ordering::SeqCst);
    let back1 = parse(module.discover("2000"));
    assert_eq!(back1["ok"], true, "{back1}");
    assert_eq!(back1["done"], true, "{back1}");
    assert_eq!(back1["to_block"], 16_735, "{back1}");
    assert_eq!(back1["known"], 15, "{back1}");
    assert!(
        scripted.ranges.lock().unwrap().is_empty(),
        "1-block rollback must not rescan from floor: {:?}",
        scripted.ranges.lock().unwrap()
    );
    let list_after_1 = parse(module.list());
    assert_eq!(list_after_1["schedules"].as_array().unwrap().len(), 15);

    // 2. Tip goes back by 5 blocks (16_735 -> 16_730): no reset, no rows lost.
    scripted
        .tip
        .store(16_730, std::sync::atomic::Ordering::SeqCst);
    let back5 = parse(module.discover("2000"));
    assert_eq!(back5["ok"], true, "{back5}");
    assert_eq!(back5["done"], true, "{back5}");
    assert_eq!(back5["to_block"], 16_730, "{back5}");
    assert_eq!(back5["known"], 15, "{back5}");
    assert!(
        scripted.ranges.lock().unwrap().is_empty(),
        "5-block rollback must not rescan from floor: {:?}",
        scripted.ranges.lock().unwrap()
    );
    let list_after_5 = parse(module.list());
    assert_eq!(list_after_5["schedules"].as_array().unwrap().len(), 15);

    // 3. When tip advances again (16_730 -> 16_736), only the delta [16_731, 16_736] is scanned.
    scripted
        .tip
        .store(16_736, std::sync::atomic::Ordering::SeqCst);
    let fwd = parse(module.discover("2000"));
    assert_eq!(fwd["ok"], true, "{fwd}");
    assert_eq!(fwd["done"], true, "{fwd}");
    assert_eq!(fwd["to_block"], 16_736, "{fwd}");
    assert_eq!(fwd["known"], 15, "{fwd}");
    assert_eq!(*scripted.ranges.lock().unwrap(), vec![(16_731, 16_736)]);
}

#[test]
fn wallet_switch_and_close_return_cached_schedules_at_once_with_zero_rpcs() {
    let _serial = lock();
    let d = derived();
    let program = id(PROGRAM);
    let creator = id(&d.creator);
    let wallet_a = id(&d.payee);
    let wallet_b = id(&d.new_payee);
    let third = [0x55u8; 32];

    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);

    // Pre-populate vesting-discover.json with 1 schedule for wallet_a, 2 for wallet_b, and 1 other.
    let mut state = discover::ScanState::fresh(CHAIN, &program, BLOCK_CREATE1);
    state.last_block = Some(BLOCK_CREATE1 + 10);
    state.tip_scanned = Some(BLOCK_CREATE1 + 10);
    state.tip = BLOCK_CREATE1 + 10;
    let add = |st: &mut discover::ScanState, tag: u8, ben: AccountId| -> String {
        let addr = [tag; 32];
        let b58_addr = names::base58(&addr);
        let sched = vesting_core::create(
            vesting_core::CreateParams::linear(creator, ben, [0u8; 32], 1_000, 0, 1_000),
            0,
        )
        .unwrap()
        .0;
        st.schedules.insert(
            b58_addr.clone(),
            discover::Known {
                schedule: hex::encode(borsh::to_vec(&sched).unwrap()),
                native: true,
                token_program: None,
                block: BLOCK_CREATE1,
                ..Default::default()
            },
        );
        b58_addr
    };
    let addr_a = add(&mut state, 0xC1, wallet_a);
    let addr_b1 = add(&mut state, 0xC2, wallet_b);
    let addr_b2 = add(&mut state, 0xC3, wallet_b);
    let addr_other = add(&mut state, 0xC4, third);
    state.save(&module.dir).unwrap();

    // Switch to Wallet A: configure returns Wallet A's matching schedule immediately with 0 RPCs.
    let calls_before = rpc.calls().len();
    let open_a = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "accounts": [{ "id": d.payee, "private": false, "balance": "1000000" }]
            })
            .to_string(),
        ),
    );
    assert_eq!(open_a["ok"], true, "{open_a}");
    assert_eq!(
        rpc.calls().len(),
        calls_before,
        "wallet open cached_schedules must issue 0 RPCs"
    );
    let cached_a = open_a["cached_schedules"].as_array().unwrap();
    assert_eq!(cached_a.len(), 1, "{open_a}");
    assert_eq!(cached_a[0]["address_base58"], addr_a);
    assert_eq!(cached_a[0]["mine"]["beneficiary"], true);

    // Stop using Wallet A (close_wallet): returns ALL 4 read-only schedules with no wallet filter!
    module.set_chain_client(RpcClient::new(rpc.clone()));
    let closed = parse(module.close_wallet());
    assert_eq!(closed["ok"], true, "{closed}");
    assert_eq!(closed["wallet_open"], false);
    let cached_ro = closed["cached_schedules"].as_array().unwrap();
    assert_eq!(
        cached_ro.len(),
        4,
        "close_wallet must return all read-only schedules: {closed}"
    );
    let ro_addrs: std::collections::BTreeSet<&str> = cached_ro
        .iter()
        .filter_map(|r| r["address_base58"].as_str())
        .collect();
    assert!(ro_addrs.contains(addr_a.as_str()));
    assert!(ro_addrs.contains(addr_b1.as_str()));
    assert!(ro_addrs.contains(addr_b2.as_str()));
    assert!(ro_addrs.contains(addr_other.as_str()));

    // Subsequent list() in read-only mode also returns all 4 schedules with no leftover filter.
    rpc.push_ok("getAccountView", clock(1_796_268_400_000));
    let ro_list = parse(module.list());
    assert_eq!(ro_list["ok"], true, "{ro_list}");
    assert_eq!(
        ro_list["schedules"].as_array().unwrap().len(),
        4,
        "{ro_list}"
    );

    // Open Wallet B: configure immediately returns Wallet B's 2 schedules (0 RPCs, never empty!).
    let calls_before_b = rpc.calls().len();
    let open_b = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "accounts": [{ "id": d.new_payee, "private": false, "balance": "1000000" }]
            })
            .to_string(),
        ),
    );
    assert_eq!(open_b["ok"], true, "{open_b}");
    assert_eq!(rpc.calls().len(), calls_before_b);
    let cached_b = open_b["cached_schedules"].as_array().unwrap();
    assert_eq!(cached_b.len(), 2, "{open_b}");
    let b_addrs: std::collections::BTreeSet<&str> = cached_b
        .iter()
        .filter_map(|r| r["address_base58"].as_str())
        .collect();
    assert!(b_addrs.contains(addr_b1.as_str()));
    assert!(b_addrs.contains(addr_b2.as_str()));
}

#[test]
fn discover_keeps_following_tip_and_earlier_while_wallet_send_job_is_running() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    use_two_deployments(&mut module, &rpc, BLOCK_CREATE1, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);

    // Initial scan finishes at BLOCK_CREATE1.
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", empty_range(BLOCK_CREATE1, BLOCK_CREATE1));
    rpc.push_ok("getBlockRange", empty_range(BLOCK_CREATE1, BLOCK_CREATE1));
    let init = parse(module.discover(""));
    assert_eq!(init["done"], true, "{init}");

    // Simulate a running wallet-folder send job (e.g., 15-min pending claim).
    module.wallet_send_jobs.insert(
        "ws-1".to_string(),
        WalletSendJob {
            kind: "claim".into(),
            schedule_id: Some(0),
            action_key: "claim:0".into(),
            signer: Some(d.payee.clone()),
            definition: None,
            owner: None,
            account: None,
            token_label: None,
            started_ms: now_epoch_ms(),
            state: std::sync::Arc::new(std::sync::Mutex::new(WalletSendState::Running {
                step: None,
                steps: None,
                step_label: None,
                tx_hash: Some("ab".repeat(32)),
                signer: Some(d.payee.clone()),
                nonce: Some(1),
                submitted_at: Some(now_epoch_ms()),
                included_block: None,
                confirmations: None,
                reorged_from: None,
                needs_chain_refresh: false,
            })),
            refreshed_parent: false,
            detached: false,
            detached_delivered: false,
        },
    );
    assert!(module.wallet_job_running());

    // Chain advances 3 blocks while the claim is pending: discover advances BOTH own and earlier!
    start(&rpc, BLOCK_CREATE1 + 3);
    rpc.push_ok(
        "getBlockRange",
        empty_range(BLOCK_CREATE1 + 1, BLOCK_CREATE1 + 3),
    );
    rpc.push_ok(
        "getBlockRange",
        empty_range(BLOCK_CREATE1 + 1, BLOCK_CREATE1 + 3),
    );
    let while_pending = parse(module.discover(""));
    assert_eq!(while_pending["ok"], true, "{while_pending}");
    assert_eq!(while_pending["to_block"], BLOCK_CREATE1 + 3);
    assert_eq!(while_pending["earlier"][0]["to_block"], BLOCK_CREATE1 + 3);
}

#[test]
fn earlier_deployment_uses_range_reads_batching_span_recovery_and_chunk_share() {
    let _serial = lock();
    let d = derived();

    // Scripted RPC simulating:
    // - Own deployment: floor 1000, tip 2600 (1601 blocks of backlog).
    // - Earlier deployment: floor 1000, tip 2600, with 1 heavy block at 2595 that returns -32008
    //   when included in a range > 4 blocks (knocking span_cap down to 4), while all other blocks
    //   are light and fit up to RANGE=100 blocks, plus 5 pending accounts read in a single batch!
    struct EarlierFastRpc {
        tip: u64,
        heavy_block: u64,
        batch_calls: std::sync::atomic::AtomicUsize,
        ranges: std::sync::Mutex<Vec<(u64, u64)>>,
        view_s1: Value,
        s1_addr: String,
    }

    impl vesting_sdk::names::Transport for EarlierFastRpc {
        fn call(&self, method: &str, params: Value) -> Result<Value, vesting_sdk::names::RpcError> {
            match method {
                "getChannelId" => Ok(chain_id()),
                "getLastBlockId" => Ok(json!(self.tip)),
                "getBlockRange" => {
                    let from = params[0].as_u64().unwrap();
                    let to = params[1].as_u64().unwrap();
                    self.ranges.lock().unwrap().push((from, to));
                    let span = to.saturating_sub(from) + 1;
                    if from <= self.heavy_block && self.heavy_block <= to && span > 4 {
                        return Err(vesting_sdk::names::RpcError::Server {
                            code: -32008,
                            message: "Response is too big".into(),
                        });
                    }
                    Ok(empty_range(from, to))
                }
                "getAccountView" => Ok(self.view_s1.clone()),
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
            self.batch_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(params
                .iter()
                .map(|p| {
                    if p[0]["account_id"].as_str() == Some(self.s1_addr.as_str()) {
                        self.view_s1.clone()
                    } else {
                        Value::Null
                    }
                })
                .collect())
        }
    }

    let scripted = Arc::new(EarlierFastRpc {
        tip: 2_600,
        heavy_block: 2_595,
        batch_calls: std::sync::atomic::AtomicUsize::new(0),
        ranges: std::sync::Mutex::new(Vec::new()),
        view_s1: view_s1(),
        s1_addr: d.s1.clone(),
    });
    let rpc_dummy = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc_dummy, 1_000);
    let file = two_deployments_file(&module.dir, 1_000, 1_000);
    module.set_chain_client(RpcClient::new(scripted.clone()));
    module.set_earlier_chain_client(RpcClient::new(scripted.clone()));
    module.set_scan_client(RpcClient::new(scripted.clone()));
    assert_eq!(
        parse(module.configure(
            &json!({ "signer": "names", "network_file": file.display().to_string() }).to_string()
        ))["ok"],
        true
    );
    give(&mut module, &[d.payee.as_str()]);

    // Seed 5 pending accounts on the earlier deployment so batching is proven for earlier too.
    let earlier_file = discover::earlier_state_file(&id(PROGRAM));
    let mut earlier_state = discover::ScanState::fresh(CHAIN, &id(PROGRAM), 1_000);
    earlier_state.pending = vec![
        d.s1.clone(),
        names::base58(&[81u8; 32]),
        names::base58(&[82u8; 32]),
        names::base58(&[83u8; 32]),
        names::base58(&[84u8; 32]),
    ];
    earlier_state.save_to(&module.dir, &earlier_file).unwrap();

    // Call 1: both own and earlier have work; own has NOT finished yet, yet earlier STILL gets
    // its share of chunks (shrinking immediately past heavy_block via -32008).
    let first = parse(module.discover("2000"));
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["own_done"], false, "own still has backlog: {first}");
    assert!(
        first["earlier"][0]["to_block"].as_u64().is_some(),
        "earlier must advance on Call 1 even while own is not done: {first}"
    );

    // Keep calling discover until both deployments finish; verify earlier drains its 5 pending
    // accounts via JSON-RPC batching AND recovers from the single heavy block (span_cap <= 4)
    // back to large range reads (>= 50 blocks per request)!
    let mut finished = false;
    for _ in 0..40 {
        let res = parse(module.discover("2000"));
        assert_eq!(res["ok"], true, "{res}");
        if res["done"] == true {
            finished = true;
            break;
        }
    }
    assert!(
        finished,
        "earlier deployment must finish quickly via span recovery (did not finish in 40 chunks)"
    );
    assert!(
        scripted
            .batch_calls
            .load(std::sync::atomic::Ordering::SeqCst)
            >= 1,
        "earlier deployment must use JSON-RPC getAccountView batching"
    );
    let ranges = scripted.ranges.lock().unwrap().clone();
    // Verify earlier shrank for the heavy block (<= 4) AND later recovered to >= 50-block ranges.
    let saw_small = ranges.iter().any(|(a, b)| b - a + 1 <= 4);
    let saw_recovered = ranges
        .iter()
        .skip(ranges.len() / 2)
        .any(|(a, b)| b - a + 1 >= 50);
    assert!(saw_small, "expected shrink on heavy block: {ranges:?}");
    assert!(
        saw_recovered,
        "expected span_cap recovery back to large ranges (>= 50) after passing heavy block: {ranges:?}"
    );
}

#[test]
fn pending_send_reorg_included_then_gone_then_re_included_final_at_6_blocks() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Read a complete HTTP/1.1 request (headers + Content-Length body) before replying.
    fn read_http_request(stream: &mut std::net::TcpStream) -> String {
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
        let end = header_end.unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[end..]).to_string()
    }

    // Scripted chain phase controlled by the test so we can assert every intermediate state:
    // 0: included in block 16812, tip 16812 (0 deep -> not final)
    // 1: block 16812 un-done (getTransaction -> null)
    // 2: re-included in block 16827, tip 16832 (5 deep -> still not final)
    // 3: re-included in block 16827, tip 16833 (6 deep -> final!)
    // 4: shutdown
    let phase = Arc::new(AtomicUsize::new(0));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let rpc_url = format!("http://{addr}");
    let phase_srv = Arc::clone(&phase);
    let server = std::thread::spawn(move || loop {
        if phase_srv.load(Ordering::SeqCst) >= 4 {
            break;
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                let req_body = read_http_request(&mut stream);
                let parsed: Value = serde_json::from_str(&req_body).unwrap_or_default();
                let method = parsed["method"].as_str().unwrap_or("");
                let cur = phase_srv.load(Ordering::SeqCst);
                let result = match (method, cur) {
                    ("getTransaction", 0) => json!([{"Public": {}}, 16_812]),
                    ("getLastBlockId", 0) => json!(16_812),
                    ("getTransaction", 1) => Value::Null,
                    ("getLastBlockId", 1) => json!(16_812),
                    ("getTransaction", 2) => json!([{"Public": {}}, 16_827]),
                    ("getLastBlockId", 2) => json!(16_832),
                    ("getTransaction", 3) => json!([{"Public": {}}, 16_827]),
                    ("getLastBlockId", 3) => json!(16_833),
                    _ => Value::Null,
                };
                let body = json!({ "jsonrpc": "2.0", "id": 1, "result": result }).to_string();
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(reply.as_bytes());
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(_) => break,
        }
    });

    let (dir, _guard) = make_temp_dir("vest-reorg-finality");
    let tx_hash = "deadbeef0123456789deadbeef0123456789deadbeef0123456789deadbeef01";
    let signer = names::base58(&[0x44; 32]);
    let rec = pending_send::PendingSend {
        job_id: "ws-9".into(),
        kind: "claim".into(),
        tx_hash: tx_hash.into(),
        signer: signer.clone(),
        nonce: Some(1),
        submitted_at: 1_765_700_000_000,
        included_block: None,
        wallet_dir: "/tmp/reorg-wallet".into(),
        network_rpc: rpc_url.clone(),
        schedule_id: Some(0),
        action_key: pending_send::action_key_claim(0, None),
        ..Default::default()
    };
    pending_send::upsert(&dir, rec).unwrap();

    let mut module = Module::new(&dir);
    module.set_finality_poll_ms(15);
    let cfg = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "wallet_dir": "/tmp/reorg-wallet",
                "rpc": rpc_url,
                "now": 1_765_700_000_000u64,
                "accounts": [{ "id": signer, "private": false, "balance": "10000000" }],
            })
            .to_string(),
        ),
    );
    assert_eq!(cfg["ok"], true, "{cfg}");

    // Helper: poll wallet_send_status until predicate matches or timeout.
    let wait_for = |module: &mut Module, pred: &dyn Fn(&Value) -> bool| -> Value {
        let start = std::time::Instant::now();
        loop {
            let st = parse(module.wallet_send_status("ws-9"));
            if pred(&st) {
                return st;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(5),
                "timed out waiting for status; last={st}"
            );
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    };

    // 1. Included in block 16812 (0 blocks deep -> NOT final yet; pending record stays on disk).
    let st_inc = wait_for(&mut module, &|st| {
        st["state"] == "running" && st["included_block"].as_u64() == Some(16_812)
    });
    assert_eq!(st_inc["confirmations"], 0);
    assert_eq!(st_inc["finality_depth"], 6);
    let on_disk = pending_send::find_for_wallet(&dir, "/tmp/reorg-wallet");
    assert_eq!(on_disk.len(), 1, "pending record must stay until final");
    assert_eq!(on_disk[0].included_block, Some(16_812));

    // 2. Network un-does block 16812 -> back to waiting (never failed, never deleted from disk).
    phase.store(1, Ordering::SeqCst);
    let st_reorg = wait_for(&mut module, &|st| {
        st["state"] == "running" && st["included_block"].is_null() && st["reorged_from"] == 16_812
    });
    assert_eq!(st_reorg["tx_hash"], tx_hash);
    assert_eq!(st_reorg["refresh_needed"], true);
    let on_disk_reorg = pending_send::find_for_wallet(&dir, "/tmp/reorg-wallet");
    assert_eq!(on_disk_reorg.len(), 1);
    assert_eq!(on_disk_reorg[0].included_block, None);

    // 3. Re-included in block 16827, tip 16832 (5 blocks deep -> STILL not final).
    phase.store(2, Ordering::SeqCst);
    let st_reinc = wait_for(&mut module, &|st| {
        st["state"] == "running"
            && st["included_block"].as_u64() == Some(16_827)
            && st["confirmations"].as_u64() == Some(5)
    });
    assert!(st_reinc["reorged_from"].is_null());
    let on_disk_reinc = pending_send::find_for_wallet(&dir, "/tmp/reorg-wallet");
    assert_eq!(on_disk_reinc.len(), 1);
    assert_eq!(on_disk_reinc[0].included_block, Some(16_827));

    // 4. Tip reaches 16833 (6 blocks deep) -> NOW final, state == "done", record removed from disk.
    phase.store(3, Ordering::SeqCst);
    let st_done = wait_for(&mut module, &|st| st["state"] == "done");
    assert_eq!(st_done["result"]["tx"]["block"], 16_827);
    assert_eq!(st_done["tx_hash"], tx_hash);
    assert!(
        pending_send::find_for_wallet(&dir, "/tmp/reorg-wallet").is_empty(),
        "pending record must be removed once final"
    );

    phase.store(4, Ordering::SeqCst);
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn job_p_cold_restart_with_complete_disk_scan_serves_known_schedules_on_first_list() {
    let _serial = lock();
    let (dir, _guard) = make_temp_dir("vesting-job-p-cold-restart");
    let clock_view = |ts: u64| {
        let clock_prog = vesting_program::clock::clock_account_id().into_value();
        let bytes = borsh::to_vec(&(1u64, ts)).unwrap();
        json!({ "data": { "actor_states": { names::base58(&clock_prog): bytes } } })
    };
    let program = [0x91u8; 32];
    let prog_b58 = names::base58(&program);
    let creator = [0x11u8; 32];
    let payee = [0x22u8; 32];
    let s1 = [0x61u8; 32];
    let s2 = [0x62u8; 32];
    let sched1 = vesting_core::create(
        vesting_core::CreateParams::linear(creator, payee, [0; 32], 1_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;
    let sched2 = vesting_core::create(
        vesting_core::CreateParams::linear(creator, [0x33u8; 32], [0; 32], 2_000, 0, 1_000),
        0,
    )
    .unwrap()
    .0;

    let net_file = dir.join("net.json");
    std::fs::write(
        &net_file,
        json!({
            "format": "names-network/2", "lez": "0.4", "name": "Local",
            "rpc": "http://127.0.0.1:9", "chain_id": "",
            "programs": { "vesting": { "id": prog_b58, "floor_block": 1 } }
        })
        .to_string(),
    )
    .unwrap();
    // Persist settings.json pointing to net_file in Names mode (no signer yet on restart).
    std::fs::write(
        dir.join("settings.json"),
        json!({
            "signer": "names",
            "network_file": net_file.display().to_string(),
        })
        .to_string(),
    )
    .unwrap();

    // Persist a complete ScanState on disk (at tip 500, 2 known schedules, 0 pending).
    let mut state = discover::ScanState::fresh("", &program, 1);
    state.tip = 500;
    state.last_block = Some(500);
    state.tip_scanned = Some(500);
    state.schedules.insert(
        names::base58(&s1),
        discover::Known {
            schedule: hex::encode(borsh::to_vec(&sched1).unwrap()),
            native: true,
            token_program: None,
            block: 100,
            ..Default::default()
        },
    );
    state.schedules.insert(
        names::base58(&s2),
        discover::Known {
            schedule: hex::encode(borsh::to_vec(&sched2).unwrap()),
            native: true,
            token_program: None,
            block: 200,
            ..Default::default()
        },
    );
    state.save(&dir).unwrap();

    // Cold restart: Module::new(&dir) starts with connected == false until first list().
    let rpc = Arc::new(MockRpc::new());
    let mut module = Module::new(&dir);
    module.set_chain_client(RpcClient::new(rpc.clone()));
    let initial_settings = parse(module.settings());
    assert_eq!(initial_settings["connected"], false, "{initial_settings}");

    // First list() on cold start (no signer): opens chain and returns both disk-known schedules at once.
    rpc.push_ok("getAccountView", clock_view(500));
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    let rows = listed["schedules"].as_array().unwrap();
    assert_eq!(
        rows.len(),
        2,
        "first cold-start list must return disk-known schedules: {listed}"
    );
    assert_eq!(parse(module.settings())["connected"], true);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn job_p_names_wallet_tx_status_6_block_finality_and_reorg() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn read_http_request(stream: &mut std::net::TcpStream) -> String {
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
        let end = header_end.unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[end..]).to_string()
    }

    // 0: not yet in a block
    // 1: included in block 16812, tip 16812 (0 deep -> not final)
    // 2: block 16812 un-done (getTransaction -> null -> back to pending)
    // 3: re-included in block 16827, tip 16832 (5 deep -> still not final)
    // 4: re-included in block 16827, tip 16833 (6 deep -> final!)
    // 5: shutdown
    let phase = Arc::new(AtomicUsize::new(0));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let rpc_url = format!("http://{addr}");
    let phase_srv = Arc::clone(&phase);
    let server = std::thread::spawn(move || loop {
        if phase_srv.load(Ordering::SeqCst) >= 5 {
            break;
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                let req_body = read_http_request(&mut stream);
                let parsed: Value = serde_json::from_str(&req_body).unwrap_or_default();
                let method = parsed["method"].as_str().unwrap_or("");
                let cur = phase_srv.load(Ordering::SeqCst);
                let result = match (method, cur) {
                    ("getTransaction", 0) => Value::Null,
                    ("getTransaction", 1) => json!([{"Public": {}}, 16_812]),
                    ("getLastBlockId", 1) => json!(16_812),
                    ("getTransaction", 2) => Value::Null,
                    ("getLastBlockId", 2) => json!(16_812),
                    ("getTransaction", 3) => json!([{"Public": {}}, 16_827]),
                    ("getLastBlockId", 3) => json!(16_832),
                    ("getTransaction", 4) => json!([{"Public": {}}, 16_827]),
                    ("getLastBlockId", 4) => json!(16_833),
                    _ => Value::Null,
                };
                let body = json!({ "jsonrpc": "2.0", "id": 1, "result": result }).to_string();
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(reply.as_bytes());
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(_) => break,
        }
    });

    let (dir, _guard) = make_temp_dir("vest-job-p-names-finality");
    let mut module = Module::new(&dir);
    let cfg = parse(
        module.configure(
            &json!({
                "signer": "names",
                "rpc": rpc_url,
            })
            .to_string(),
        ),
    );
    assert_eq!(cfg["ok"], true, "{cfg}");

    let tx_hash = "c6d0f1aabbccddeeff00112233445566778899aabbccddeeff00112233443e3a";
    let key = format!("tx:{tx_hash}");

    // 0: pending (not yet included in any block).
    let st0 = parse(module.wallet_send_status(&key));
    assert_eq!(st0["ok"], true, "{st0}");
    assert_eq!(st0["state"], "pending");
    assert!(st0["included_block"].is_null());
    assert_eq!(st0["confirmations"], 0);
    assert_eq!(st0["finality_depth"], 6);
    assert_eq!(st0["final"], false);

    // 1: included in block 16812, 0 deep -> NOT final yet.
    phase.store(1, Ordering::SeqCst);
    let st1 = parse(module.wallet_send_status(&key));
    assert_eq!(st1["ok"], true, "{st1}");
    assert_eq!(st1["state"], "included");
    assert_eq!(st1["included_block"], 16_812);
    assert_eq!(st1["confirmations"], 0);
    assert_eq!(st1["final"], false);

    // 2: block 16812 un-done -> back to pending.
    phase.store(2, Ordering::SeqCst);
    let st2 = parse(module.wallet_send_status(&key));
    assert_eq!(st2["ok"], true, "{st2}");
    assert_eq!(st2["state"], "pending");
    assert!(st2["included_block"].is_null());
    assert_eq!(st2["final"], false);

    // 3: re-included in block 16827, tip 16832 (5 deep) -> STILL not final.
    phase.store(3, Ordering::SeqCst);
    let st3 = parse(module.wallet_send_status(&key));
    assert_eq!(st3["ok"], true, "{st3}");
    assert_eq!(st3["state"], "included");
    assert_eq!(st3["included_block"], 16_827);
    assert_eq!(st3["confirmations"], 5);
    assert_eq!(st3["final"], false);

    // 4: tip reaches 16833 (6 deep) -> NOW final!
    phase.store(4, Ordering::SeqCst);
    let st4 = parse(module.wallet_send_status(&key));
    assert_eq!(st4["ok"], true, "{st4}");
    assert_eq!(st4["state"], "final");
    assert_eq!(st4["included_block"], 16_827);
    assert_eq!(st4["confirmations"], 6);
    assert_eq!(st4["final"], true);

    phase.store(5, Ordering::SeqCst);
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn job_q_no_false_new_banner_on_signer_open_wallet_switch_or_restart_but_real_new_announces() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);

    // 1. Read-only scan discovers S1 onto disk (no signer open).
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    let ro = parse(module.discover(""));
    assert_eq!(ro["ok"], true, "{ro}");
    assert_eq!(ro["known"], 1);
    assert_eq!(ro["new"], json!([]));

    // 2. Open signer with schedules already on disk: imports silently, NO "New:" banner.
    give(&mut module, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getAccountView", view_s1()); // import into id map
    let opened = parse(module.discover(""));
    assert_eq!(opened["ok"], true, "{opened}");
    assert_eq!(opened["incoming"], 1);
    assert_eq!(
        opened["new"],
        json!([]),
        "opening a signer with schedules already on disk must not flash New: {opened}"
    );

    // 3. Switch to another wallet (or read-only), scan, then restart & reopen original signer:
    //    state.announced must NOT be wiped and restart must produce zero "New:" rows.
    give(&mut module, &[d.new_payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    let other_wallet = parse(module.discover(""));
    assert_eq!(other_wallet["ok"], true, "{other_wallet}");
    assert_eq!(other_wallet["new"], json!([]));

    let dir = module.dir.clone();
    let mut restarted = Module::new(&dir);
    restarted.set_chain_client(RpcClient::new(rpc.clone()));
    restarted.set_scan_client(RpcClient::new(rpc.clone()));
    restarted.set_scan_pacing(Duration::ZERO, Duration::from_secs(60));
    give(&mut restarted, &[d.payee.as_str()]);
    start(&rpc, BLOCK_CREATE1);
    let after_restart = parse(restarted.discover(""));
    assert_eq!(after_restart["ok"], true, "{after_restart}");
    assert_eq!(after_restart["incoming"], 1);
    assert_eq!(
        after_restart["new"],
        json!([]),
        "restarting with a complete scan on disk must not flash New: {after_restart}"
    );

    // 4. A brand-new schedule (S2) lands in a new block after load -> "New:" has exactly 1!
    start(&rpc, BLOCK_CREATE2);
    rpc.push_ok(
        "getBlockRange",
        range_with(
            BLOCK_CREATE1 + 1,
            BLOCK_CREATE2,
            BLOCK_CREATE2,
            block_2784(),
        ),
    );
    rpc.push_ok("getAccountView", view_s2_before_transfer());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s2_before_transfer()); // import
    let fresh = parse(restarted.discover(""));
    assert_eq!(fresh["ok"], true, "{fresh}");
    assert_eq!(fresh["incoming"], 2);
    assert_eq!(
        fresh["new"].as_array().unwrap().len(),
        1,
        "schedule created after load must announce in new: {fresh}"
    );
    assert_eq!(fresh["new"][0]["address_base58"], d.s2);
}

#[test]
fn job_q_new_schedules_land_immediately_during_pending_wallet_send() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    let net_file = module.settings.network_file.clone();

    // Open in wallet-folder mode with payee's account (so `!self.names_mode()`).
    let cfg = parse(
        module.configure(
            &json!({
                "signer": "wallet",
                "network_file": net_file,
                "now": 1_765_700_000_000u64,
                "accounts": [{ "id": d.payee, "private": false, "balance": "10000000" }],
            })
            .to_string(),
        ),
    );
    assert_eq!(cfg["ok"], true, "{cfg}");
    assert!(!module.names_mode());

    // Simulate a wallet-folder claim currently running in the background (waiting for finality).
    module.wallet_send_jobs.insert(
        "ws-running".into(),
        WalletSendJob {
            kind: "claim".into(),
            schedule_id: Some(0),
            action_key: pending_send::action_key_claim(0, None),
            signer: Some(d.payee.clone()),
            definition: None,
            owner: None,
            account: None,
            token_label: None,
            started_ms: now_epoch_ms(),
            state: Arc::new(std::sync::Mutex::new(WalletSendState::Running {
                step: None,
                steps: None,
                step_label: None,
                tx_hash: Some("aa".repeat(32)),
                signer: Some(d.payee.clone()),
                nonce: Some(1),
                submitted_at: Some(now_epoch_ms()),
                included_block: Some(BLOCK_CREATE1),
                confirmations: Some(1),
                reorged_from: None,
                needs_chain_refresh: false,
            })),
            refreshed_parent: false,
            detached: false,
            detached_delivered: false,
        },
    );
    assert!(module.wallet_job_running());

    // Two new schedules (S1 in block 2776, S2 in block 2784) arrive while the claim is pending.
    let mut range_blocks = Vec::new();
    for id_blk in BLOCK_CREATE1..=BLOCK_CREATE2 {
        if id_blk == BLOCK_CREATE1 {
            range_blocks.push(block_2776()[0].clone());
        } else if id_blk == BLOCK_CREATE2 {
            range_blocks.push(block_2784()[0].clone());
        } else {
            range_blocks.push(empty_block(id_blk));
        }
    }
    start(&rpc, BLOCK_CREATE2);
    rpc.push_ok("getBlockRange", Value::Array(range_blocks));
    // Touch order in blocks 2776 and 2784: s1, creator, s2 (creator already touched).
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s2_before_transfer());

    let res = parse(module.discover(""));
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(
        res["pending"], 0,
        "new schedules must not wait in 'still loading' during a pending wallet send: {res}"
    );
    assert_eq!(res["done"], true, "{res}");
    assert_eq!(res["changed"], true, "{res}");
    assert_eq!(res["incoming"], 2, "{res}");
    let found_addrs: Vec<&str> = res["found"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(found_addrs.contains(&d.s1.as_str()), "{res}");
    assert!(found_addrs.contains(&d.s2.as_str()), "{res}");
    assert_eq!(res["new"].as_array().unwrap().len(), 2, "{res}");

    // Both schedules are already registered in the local id map with zero extra RPCs.
    let backend = module.client.as_ref().unwrap().backend();
    assert!(backend.schedule_id(&id(&d.s1)).is_some());
    assert!(backend.schedule_id(&id(&d.s2)).is_some());
}

#[test]
fn job_r_pending_names_request_persists_across_restart_without_reconnecting() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    let dir = module.dir.clone();
    assert!(module.client.is_some());

    let saved_req = json!({
        "kind": "claim",
        "request": "req-restart-42",
        "state": "pending",
        "id": "0",
        "amountDisplay": "3 Names"
    })
    .to_string();

    // Metadata-only configure must NOT tear down self.client or make any RPCs.
    let before_calls = rpc.calls().len();
    let res = parse(module.configure(&json!({ "pending_names_request": saved_req }).to_string()));
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["settings"]["pending_names_request"], saved_req);
    assert!(module.client.is_some());
    assert_eq!(
        rpc.calls().len(),
        before_calls,
        "saving pending_names_request must not reconnect or make RPC calls"
    );

    // Restart: new Module reading the same data dir sees pending_names_request immediately.
    let mut restarted = Module::new(&dir);
    let after_restart = parse(restarted.settings());
    assert_eq!(after_restart["ok"], true, "{after_restart}");
    assert_eq!(
        after_restart["settings"]["pending_names_request"],
        saved_req
    );

    // Clearing pending_names_request persists empty string across another restart.
    let cleared = parse(restarted.configure(&json!({ "pending_names_request": "" }).to_string()));
    assert_eq!(cleared["ok"], true, "{cleared}");
    assert_eq!(cleared["settings"]["pending_names_request"], "");
    let mut third = Module::new(&dir);
    let third_settings = parse(third.settings());
    assert_eq!(third_settings["settings"]["pending_names_request"], "");
}

#[test]
fn job_r_untracked_claim_on_known_schedule_updates_numbers_from_chain() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);

    // Real schedule S1 state BEFORE the partial claim in block 2777 (claimed = 0) vs AFTER (claimed > 0).
    let after_state = decode_view_state(view_s1(), &id(&d.s1));
    let after_claimed = after_state.schedule.as_ref().unwrap().claimed;
    assert!(
        after_claimed > 0,
        "fixture view_s1 must reflect block 2777 claim (claimed={after_claimed})"
    );
    let mut before_state = after_state.clone();
    before_state.schedule.as_mut().unwrap().claimed = 0;
    let view_s1_before_claim =
        json!({ "data": { "actor_states": { PROGRAM: borsh::to_vec(&before_state).unwrap() } } });

    // 1. Scan block 2776 (S1 created, claimed = 0).
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1_before_claim.clone());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1_before_claim.clone()); // import into local id map
    let scan1 = parse(module.discover(""));
    assert_eq!(scan1["ok"], true, "{scan1}");
    assert_eq!(scan1["done"], true, "{scan1}");
    assert_eq!(scan1["incoming"], 1, "{scan1}");

    // 2. An untracked claim by the shared account lands in block 2777 (Vest was NOT tracking it).
    //    Next discover() scans block 2777, sees S1 touched, re-reads S1, updates ScanState,
    //    and reports changed: true.
    start(&rpc, BLOCK_CREATE1 + 1);
    rpc.push_ok("getBlockRange", block_2777());
    // Block 2777 touches S1 and payee (in actor order); push real after-claim view for S1 and payee.
    let b2777 = discover::decode_blocks(&block_2777()).unwrap().remove(0);
    for (acct, _) in discover::vest_accounts(&b2777, &id(PROGRAM)) {
        if names::base58(&acct) == d.s1 {
            rpc.push_ok("getAccountView", view_s1());
        } else {
            rpc.push_ok("getAccountView", view_payee());
        }
    }
    let scan2 = parse(module.discover(""));
    assert_eq!(scan2["ok"], true, "{scan2}");
    assert_eq!(scan2["done"], true, "{scan2}");
    assert_eq!(
        scan2["changed"], true,
        "untracked claim landing in block 2777 must set changed=true: {scan2}"
    );

    // Saved ScanState now holds the updated claimed amount.
    let saved = discover::ScanState::load(&module.dir).expect("ScanState saved");
    let updated_sched = saved
        .schedules
        .get(&d.s1)
        .and_then(discover::Known::decoded)
        .expect("S1 decoded from ScanState");
    assert_eq!(updated_sched.claimed, after_claimed);

    // 3. Verify large-wallet list_from_scan_state (> LIST_LIVE_THRESHOLD) serves the updated
    //    claimed/claimable/locked numbers straight from ScanState with 0 extra RPCs.
    let mut entries = vec![(0u64, id(&d.s1))];
    for i in 1..=(discover::LIST_LIVE_THRESHOLD as u64 + 1) {
        let mut fake = [0u8; 32];
        fake[0] = i as u8;
        fake[1] = 0xAA;
        entries.push((i, fake));
    }
    let dep = module.network.clone().unwrap();
    let (valid, _hidden, _partial, _removed) = module
        .list_from_scan_state(&dep, discover::STATE_FILE, &entries)
        .expect("list_from_scan_state active above threshold");
    let row_s1 = valid
        .iter()
        .find(|(sid, _, _, _)| *sid == 0)
        .expect("S1 present in large-wallet list");
    assert_eq!(row_s1.1.claimed, after_claimed);

    // 4. Verify small-wallet list() also returns the updated claimed amount live from chain.
    rpc.push_ok("getAccountView", clock(1_765_700_000_000));
    rpc.push_ok("getAccountView", view_s1());
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    let rows = listed["schedules"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{listed}");
    assert_eq!(rows[0]["claimed"], after_claimed.to_string(), "{listed}");
}

#[test]
fn job_t_pre_claim_summary_fast_mode_skips_fee_simulation() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    give(&mut module, &[d.payee.as_str()]);

    // Scan block 2776 so schedule 0 (S1) is imported.
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s1());
    let scan = parse(module.discover(""));
    assert_eq!(scan["ok"], true, "{scan}");
    assert_eq!(scan["done"], true, "{scan}");

    // Fast mode (`simulate: false`): only schedule view + clock view, ZERO `getFeeState` / dry-run.
    let before_calls = rpc.calls().len();
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", clock(1_800_000_000_000));
    let fast = parse(module.pre_claim_summary(0, r#"{"target":"","simulate":false}"#));
    assert_eq!(fast["ok"], true, "{fast}");
    let fast_sum = &fast["summary"];
    assert_eq!(fast_sum["fee_simulated"], false, "{fast}");
    assert_eq!(fast_sum["fee_pending"], true, "{fast}");
    assert_eq!(fast_sum["fee_covered"], Value::Null, "{fast}");
    assert_eq!(fast_sum["destination"], format!("Public/{}", d.payee));
    let fast_claimable: u128 = fast_sum["claimable"].as_str().unwrap().parse().unwrap();
    assert!(fast_claimable > 0, "{fast}");
    let fast_methods: Vec<String> = rpc
        .calls()
        .into_iter()
        .skip(before_calls)
        .map(|c| c.method)
        .collect();
    assert!(
        !fast_methods.iter().any(|m| m == "getFeeState"),
        "fast mode must skip fee simulation: {fast_methods:?}"
    );
    assert_eq!(
        fast_methods.len(),
        2,
        "only schedule + clock reads: {fast_methods:?}"
    );

    // Default mode (`""`): runs full fee simulation (`getFeeState`) and returns `fee_simulated: true`.
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", clock(1_800_000_000_000));
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok(
        "getFeeState",
        json!({ "fee_state": { "base_fee_exec": 8, "base_fee_stor": 8 } }),
    );
    rpc.push_ok("getAccountView", view_payee());
    let full = parse(module.pre_claim_summary(0, ""));
    assert_eq!(full["ok"], true, "{full}");
    let full_sum = &full["summary"];
    assert_eq!(full_sum["fee_simulated"], true, "{full}");
    assert_eq!(full_sum["fee_pending"], false, "{full}");
    assert_eq!(full_sum["claimable"], fast_sum["claimable"]);
    assert_eq!(full_sum["destination"], fast_sum["destination"]);
}

#[test]
fn job_t_item8_readonly_import_existing_keeps_label_and_repairs_wrong_id0() {
    let _serial = lock();
    let d = derived();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    // Read-only mode: no signer accounts given (`mine.is_empty()`).

    // Scan block 2776 so S1 is in the read-only scan list.
    start(&rpc, BLOCK_CREATE1);
    rpc.push_ok("getBlockRange", block_2776());
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    let scan = parse(module.discover(""));
    assert_eq!(scan["ok"], true, "{scan}");
    assert_eq!(scan["done"], true, "{scan}");

    // 1. Calling import_schedule on S1 (already in read-only list) must NOT assign numeric id 0
    //    or mutate the Names id map, and must report already_in_list: true + read_only: true.
    let imp = parse(module.import_schedule(&d.s1));
    assert_eq!(imp["ok"], true, "{imp}");
    assert_eq!(imp["already_in_list"], true, "{imp}");
    assert_eq!(imp["read_only"], true, "{imp}");
    assert_eq!(imp["id"], json!(d.s1), "{imp}");
    assert_eq!(imp["schedule"]["id"], json!(d.s1), "{imp}");
    assert_eq!(imp["schedule"]["read_only"], true, "{imp}");
    assert!(
        module.client().unwrap().backend().schedule_id(&id(&d.s1)).is_none(),
        "read-only import of an already-scanned schedule must never write numeric id 0 into the id map"
    );

    // 2. Simulate an already-stored wrong entry from before this fix (S1 stored at numeric id 0
    //    in the Names id map on disk), then reload and call list() in read-only mode.
    rpc.push_ok("getAccountView", view_s1());
    let _ = module
        .client()
        .unwrap()
        .backend_mut()
        .import_account_with_state(id(&d.s1))
        .unwrap();
    assert_eq!(
        module.client().unwrap().backend().schedule_id(&id(&d.s1)),
        Some(0)
    );
    // Reloading list() in read-only mode must repair the wrong id-0 entry on disk and emit S1
    // cleanly as an unnumbered read-only row (`id = base58`, `read_only = true`, never `id = 0`).
    rpc.push_ok("getAccountView", clock(1_800_000_000_000));
    let listed = parse(module.list());
    assert_eq!(listed["ok"], true, "{listed}");
    let rows = listed["schedules"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{listed}");
    assert_eq!(rows[0]["id"], json!(d.s1), "{listed}");
    assert_eq!(rows[0]["read_only"], true, "{listed}");
    assert!(
        module
            .client()
            .unwrap()
            .backend()
            .schedule_id(&id(&d.s1))
            .is_none(),
        "wrong numeric id 0 entry for scanned schedule must be repaired on load"
    );
}

#[test]
fn job_t_item13_scan_module_temp_dir_removed_on_drop() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let dir = {
        let module = scan_module(&rpc, BLOCK_CREATE1);
        let d = module.dir.clone();
        assert!(d.exists(), "temp dir must exist while scan_module is alive");
        d
    };
    assert!(
        !dir.exists(),
        "vesting-discover-* temp dir must be removed when Module drops: {}",
        dir.display()
    );
}

#[test]
fn job_z_item1_tx_finality_poll_works_without_signer_tracks_tip_handles_reorg_and_tip_error() {
    let _serial = lock();
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    // No signer connected (`mine.is_empty()`): tx finality polling must still work.
    let hash = "7f6e5d0123456789abcdef0123456789abcdef0123456789abcdef012345abcd";
    let key = format!("tx:{hash}");

    // 1. Restored at 1 of 6 (block 17670, tip 17671).
    rpc.push_ok("getTransaction", json!([{ "mock": true }, 17670]));
    rpc.push_ok("getLastBlockId", json!(17671));
    let r1 = parse(module.wallet_send_status(&key));
    assert_eq!(r1["ok"], true, "{r1}");
    assert_eq!(r1["state"], "included", "{r1}");
    assert_eq!(r1["included_block"], 17670, "{r1}");
    assert_eq!(r1["tip"], 17671, "{r1}");
    assert_eq!(r1["confirmations"], 1, "{r1}");
    assert_eq!(r1["final"], false, "{r1}");

    // 2. Tip advances to 17672 -> 2 of 6.
    rpc.push_ok("getTransaction", json!([{ "mock": true }, 17670]));
    rpc.push_ok("getLastBlockId", json!(17672));
    let r2 = parse(module.wallet_send_status(&key));
    assert_eq!(r2["state"], "included", "{r2}");
    assert_eq!(r2["confirmations"], 2, "{r2}");
    assert_eq!(r2["final"], false, "{r2}");

    // 3. Transient getLastBlockId failure must return "unknown" (never bogus 0 of 6).
    rpc.push_ok("getTransaction", json!([{ "mock": true }, 17670]));
    rpc.push_ok("getLastBlockId", Value::Null);
    let r_err = parse(module.wallet_send_status(&key));
    assert_eq!(r_err["ok"], true, "{r_err}");
    assert_eq!(r_err["state"], "unknown", "{r_err}");
    assert_eq!(r_err["final"], false, "{r_err}");

    // 4. Un-done block: getTransaction returns null -> back to "pending" (waiting).
    rpc.push_ok("getTransaction", Value::Null);
    let r_reorg = parse(module.wallet_send_status(&key));
    assert_eq!(r_reorg["ok"], true, "{r_reorg}");
    assert_eq!(r_reorg["state"], "pending", "{r_reorg}");
    assert!(r_reorg["included_block"].is_null(), "{r_reorg}");
    assert_eq!(r_reorg["confirmations"], 0, "{r_reorg}");
    assert_eq!(r_reorg["final"], false, "{r_reorg}");

    // 5. Re-included at 17675 and tip reaches 17681 (6 deep) -> "final" and unlocked!
    rpc.push_ok("getTransaction", json!([{ "mock": true }, 17675]));
    rpc.push_ok("getLastBlockId", json!(17681));
    let r_final = parse(module.wallet_send_status(&key));
    assert_eq!(r_final["ok"], true, "{r_final}");
    assert_eq!(r_final["state"], "final", "{r_final}");
    assert_eq!(r_final["included_block"], 17675, "{r_final}");
    assert_eq!(r_final["confirmations"], 6, "{r_final}");
    assert_eq!(r_final["final"], true, "{r_final}");
}

#[test]
fn job_z_item2_fresh_scan_and_old_cache_backfill_populate_chain_id_across_modes() {
    let _serial = lock();
    let d = derived();
    let s1_state = decode_view_state(view_s1(), &id(&d.s1));
    let s2_state = decode_view_state(view_s2(), &id(&d.s2));
    let expected_s1_cid = discover::chain_id_from_nonce(&s1_state.nonce);
    let expected_s2_cid = discover::chain_id_from_nonce(&s2_state.nonce);
    assert!(
        expected_s1_cid.is_some() && expected_s2_cid.is_some(),
        "real testnet fixtures must carry structured nonces: s1={expected_s1_cid:?}, s2={expected_s2_cid:?}"
    );

    // Part A: Fresh scan -> every row has its chain_id in read-only mode AND Names Wallet mode.
    let rpc = Arc::new(MockRpc::new());
    let mut module = scan_module(&rpc, BLOCK_CREATE1);
    start(&rpc, BLOCK_CREATE2);
    // Block range 2776..=2784 containing S1 (2776) and S2 (2784).
    let b1 = block_2776().as_array().unwrap()[0].clone();
    let b2 = block_2784().as_array().unwrap()[0].clone();
    let range = Value::Array(
        (BLOCK_CREATE1..=BLOCK_CREATE2)
            .map(|h| {
                if h == BLOCK_CREATE1 {
                    b1.clone()
                } else if h == BLOCK_CREATE2 {
                    b2.clone()
                } else {
                    empty_block(h)
                }
            })
            .collect(),
    );
    rpc.push_ok("getBlockRange", range);
    // Accounts touched across 2776 and 2784: s1, creator, s2 (creator deduplicated).
    rpc.push_ok("getAccountView", view_s1());
    rpc.push_ok("getAccountView", view_creator());
    rpc.push_ok("getAccountView", view_s2());
    let scan = parse(module.discover(""));
    assert_eq!(scan["ok"], true, "{scan}");
    assert_eq!(scan["done"], true, "{scan}");

    // Read-only mode (no signer): every row carries its exact chain_id.
    rpc.push_ok("getAccountView", clock(1_800_000_000_000));
    let ro_list = parse(module.list());
    assert_eq!(ro_list["ok"], true, "{ro_list}");
    let ro_rows = ro_list["schedules"].as_array().unwrap();
    assert_eq!(ro_rows.len(), 2, "{ro_list}");
    let ro_s1 = ro_rows
        .iter()
        .find(|r| r["address_base58"] == d.s1)
        .unwrap();
    let ro_s2 = ro_rows
        .iter()
        .find(|r| r["address_base58"] == d.s2)
        .unwrap();
    assert_eq!(ro_s1["chain_id"].as_u64(), expected_s1_cid, "{ro_s1}");
    assert_eq!(ro_s2["chain_id"].as_u64(), expected_s2_cid, "{ro_s2}");

    // Names Wallet mode (connected with payee account): identical chain_id even with different local id!
    give(&mut module, &[&d.payee]);
    rpc.push_ok("getAccountView", clock(1_800_000_000_000));
    rpc.push_ok("getAccountView", view_s1());
    let names_list = parse(module.list());
    assert_eq!(names_list["ok"], true, "{names_list}");
    let names_rows = names_list["schedules"].as_array().unwrap();
    let names_s1 = names_rows
        .iter()
        .find(|r| r["address_base58"] == d.s1)
        .unwrap();
    assert_eq!(names_s1["chain_id"].as_u64(), expected_s1_cid, "{names_s1}");

    // Cached wallet-open helper (same code path used by wallet-folder open/switch): identical chain_id!
    let (cached_rows, _, _) = module
        .cached_schedules_from_scan(&[id(&d.payee)])
        .expect("cached schedules from scan");
    let cached_s1 = cached_rows
        .iter()
        .find(|r| r["address_base58"] == d.s1)
        .unwrap();
    assert_eq!(
        cached_s1["chain_id"].as_u64(),
        expected_s1_cid,
        "{cached_s1}"
    );

    // Part B: Pre-0.11.1 cache on disk (chain_id: None, chain_id_checked: false, no nonce):
    // discover() lazily backfills newest-first (block 2784 before block 2776), marks changed=true,
    // and persists chain_id + nonce so subsequent list() shows numbers on every row.
    let rpc2 = Arc::new(MockRpc::new());
    let mut module2 = scan_module(&rpc2, BLOCK_CREATE1);
    let mut old_state = discover::ScanState::fresh(CHAIN, &id(PROGRAM), BLOCK_CREATE1);
    old_state.last_block = Some(BLOCK_CREATE2);
    old_state.tip_scanned = Some(BLOCK_CREATE2);
    old_state.tip = BLOCK_CREATE2;
    let mut old_k1 = discover::known_of(&s1_state, BLOCK_CREATE1).unwrap();
    old_k1.chain_id = None;
    old_k1.nonce = None;
    old_k1.chain_id_checked = false;
    let mut old_k2 = discover::known_of(&s2_state, BLOCK_CREATE2).unwrap();
    old_k2.chain_id = None;
    old_k2.nonce = None;
    old_k2.chain_id_checked = false;
    old_state.schedules.insert(d.s1.clone(), old_k1);
    old_state.schedules.insert(d.s2.clone(), old_k2);
    old_state.save(&module2.dir).unwrap();

    start(&rpc2, BLOCK_CREATE2);
    // Backfill reads newest-first: S2 (block 2784) then S1 (block 2776).
    rpc2.push_ok("getAccountView", view_s2());
    rpc2.push_ok("getAccountView", view_s1());
    let bf = parse(module2.discover(""));
    assert_eq!(bf["ok"], true, "{bf}");
    assert_eq!(bf["done"], true, "{bf}");
    assert_eq!(bf["changed"], true, "{bf}");
    let backfill_order = viewed(&rpc2);
    assert_eq!(
        backfill_order,
        vec![d.s2.clone(), d.s1.clone()],
        "backfill must read newest schedules first (block 2784 before block 2776)"
    );

    rpc2.push_ok("getAccountView", clock(1_800_000_000_000));
    let after_bf = parse(module2.list());
    assert_eq!(after_bf["ok"], true, "{after_bf}");
    let after_rows = after_bf["schedules"].as_array().unwrap();
    assert_eq!(after_rows.len(), 2, "{after_bf}");
    let bf_s1 = after_rows
        .iter()
        .find(|r| r["address_base58"] == d.s1)
        .unwrap();
    let bf_s2 = after_rows
        .iter()
        .find(|r| r["address_base58"] == d.s2)
        .unwrap();
    assert_eq!(bf_s1["chain_id"].as_u64(), expected_s1_cid, "{bf_s1}");
    assert_eq!(bf_s2["chain_id"].as_u64(), expected_s2_cid, "{bf_s2}");

    // Part C: Cache entry with cached nonce bytes but chain_id=None, chain_id_checked=false
    // decodes chain_id locally with ZERO RPCs.
    let mut cached_nonce_k1 = discover::known_of(&s1_state, BLOCK_CREATE1).unwrap();
    cached_nonce_k1.chain_id = None;
    cached_nonce_k1.chain_id_checked = false;
    assert_eq!(cached_nonce_k1.effective_chain_id(), expected_s1_cid);
}
