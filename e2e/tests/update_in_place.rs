//! In-place update rehearsal: deploys the OLD Vest program (`program-ag79c-657e2f3`) updatable
//! against Logos's real token ELF (`neon-job/fwx7ce.bin` via `TOKEN_ELF`), creates a representative
//! set of schedules and partial claims, updates the program IN PLACE (`ProgramLoader::update`) to
//! the NEW V-06-fixed guest (`vesting_methods::VESTING_GUEST_ELF`), and verifies that every old
//! schedule keeps working, V-06 Case 2c reverts, new schedules work, and the new 120-schedule batch
//! cap (V-14) rejects a 121-schedule batch with `vesting error 7`.

use std::{
    net::{SocketAddr, TcpListener},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use borsh::BorshDeserialize;
use lee::{privacy_preserving_transaction::circuit::ProgramCatalog, program::Program};
use lee_core::{
    account::{AccountId, Actor},
    native_token::{self, NATIVE_TOKEN_PROGRAM_ID},
    program::{Publication, PROGRAM_LOADER_ACCOUNT_ID},
};
use sequencer_service_rpc::SequencerClient;
use token_core::{Message as TokenMessage, TokenState};
use vesting_core::ScheduleKind;
use vesting_program::{
    clock, config_address, schedule_address, Asset, ConfigState, Instruction, NewSchedule,
    ScheduleState, Sponsor, CONFIG_STATE_TAG, CONFIG_VERSION,
};
use wallet::{
    config::{SequencerConnectionData, WalletConfigOverrides},
    program_facades::program_loader::ProgramLoader,
    AccountIdentity, AccountMention, AsyncDelivery, DryRunReport, ExecutionFailureKind, FeeParams,
    WalletCore,
};

const MAX_SEGMENT_DATA_LEN: usize = 96 * 1024;

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().unwrap().port()
}

fn nosign(account: AccountId, program: AccountId) -> AccountMention {
    AccountIdentity::PublicNoSign(account).select_program_actor_state(program)
}

fn sign(account: AccountId, program: AccountId) -> AccountMention {
    AccountIdentity::Public(account).select_program_actor_state(program)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn image_id_hex(program: &Program) -> String {
    program
        .id()
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .map(|b| format!("{b:02x}"))
        .collect()
}

async fn actor_state(
    wallet: &WalletCore<SequencerClient>,
    account: AccountId,
    program: AccountId,
) -> Vec<u8> {
    wallet
        .get_account_view(Actor::new(account, program))
        .await
        .expect("get_account_view")
        .map_or_else(Vec::new, |acc| acc.data.actor_state(program).to_vec())
}

async fn native_balance(wallet: &WalletCore<SequencerClient>, account: AccountId) -> u128 {
    let bytes = actor_state(wallet, account, NATIVE_TOKEN_PROGRAM_ID).await;
    if bytes.is_empty() {
        0
    } else {
        native_token::decode_balance(&bytes).expect("decode native balance")
    }
}

async fn token_state(
    wallet: &WalletCore<SequencerClient>,
    account: AccountId,
    token_program: AccountId,
) -> Option<TokenState> {
    let bytes = actor_state(wallet, account, token_program).await;
    TokenState::decode(&bytes)
}

async fn token_holding_balance(
    wallet: &WalletCore<SequencerClient>,
    account: AccountId,
    token_program: AccountId,
    expected_def: AccountId,
) -> u128 {
    match token_state(wallet, account, token_program).await {
        Some(TokenState::Holding(h)) => {
            assert_eq!(h.definition_id, expected_def, "holding definition mismatch");
            h.balance
        }
        other => panic!("expected token holding for {expected_def}, got {other:?}"),
    }
}

async fn schedule_state(
    wallet: &WalletCore<SequencerClient>,
    schedule: AccountId,
    program: AccountId,
) -> ScheduleState {
    let bytes = actor_state(wallet, schedule, program).await;
    assert!(!bytes.is_empty(), "schedule {schedule} state missing");
    ScheduleState::try_from_slice(&bytes).expect("decode ScheduleState")
}

async fn config_state(wallet: &WalletCore<SequencerClient>, program: AccountId) -> ConfigState {
    let bytes = actor_state(wallet, config_address(&program), program).await;
    assert!(!bytes.is_empty(), "config state missing");
    let cfg = ConfigState::try_from_slice(&bytes).expect("decode ConfigState");
    assert_eq!(cfg.tag, CONFIG_STATE_TAG);
    assert_eq!(cfg.version, CONFIG_VERSION);
    cfg
}

async fn list_clear_publications(
    wallet: &WalletCore<SequencerClient>,
) -> Vec<(u64, lee_core::program::MessageBody)> {
    let page = wallet
        .get_publications(0, 256)
        .await
        .expect("get_publications");
    page.publications
        .into_iter()
        .filter_map(|(pos, pub_)| match pub_ {
            Publication::Clear(body) => Some((pos, body)),
            Publication::Sealed(_) => None,
        })
        .collect()
}

struct TxOutcome {
    hash: String,
    block: u64,
    reverted: bool,
    fee_paid: u128,
}

async fn simulate_revert_reason(
    wallet: &mut WalletCore<SequencerClient>,
    accounts: Vec<AccountMention>,
    message: Vec<u8>,
    catalog: &ProgramCatalog,
    gas_limit: Option<u64>,
) -> Option<String> {
    wallet.set_dry_run(true);
    wallet.set_allow_revert(false);
    wallet.set_fee_params(FeeParams {
        gas_limit,
        ..FeeParams::default()
    });
    let res = wallet
        .send_tx(
            accounts,
            0,
            message,
            catalog,
            None,
            AsyncDelivery::default(),
        )
        .await;
    wallet.set_dry_run(false);
    wallet.set_fee_params(FeeParams::default());
    match res {
        Err(ExecutionFailureKind::DryRun(report)) => match *report {
            DryRunReport::Public { revert_reason, .. } => revert_reason,
            DryRunReport::Private { .. } => None,
        },
        Err(other) => panic!("unexpected dry-run error: {other}"),
        Ok(_) => panic!("dry-run unexpectedly submitted"),
    }
}

#[allow(clippy::too_many_arguments)]
async fn send_and_confirm(
    wallet: &mut WalletCore<SequencerClient>,
    accounts: Vec<AccountMention>,
    message: Vec<u8>,
    catalog: &ProgramCatalog,
    async_delivery: AsyncDelivery,
    fee_payer_for_check: AccountId,
    allow_revert: bool,
    gas_limit: Option<u64>,
    expected_non_fee_delta: i128,
) -> TxOutcome {
    let bal_before = native_balance(wallet, fee_payer_for_check).await;

    wallet.set_dry_run(false);
    wallet.set_allow_revert(allow_revert);
    wallet.set_fee_params(FeeParams {
        gas_limit,
        ..FeeParams::default()
    });
    let (hash, _) = wallet
        .send_tx(accounts, 0, message, catalog, None, async_delivery)
        .await
        .expect("send_tx accepted by sequencer");
    wallet.set_fee_params(FeeParams::default());
    let (tx, block_id) = wallet
        .poll_transaction(hash)
        .await
        .expect("poll_transaction included");
    let block = wallet
        .get_block(block_id)
        .await
        .expect("get_block")
        .expect("block present");
    let pos = block
        .body
        .transactions
        .iter()
        .position(|t| t.hash() == hash)
        .expect("tx present in block");
    let reverted = block.body.is_reverted(pos);

    if let common::transaction::LeeTransaction::PrivacyPreserving(ptx) = &tx {
        let mut index = wallet
            .storage_mut()
            .key_chain_mut()
            .build_latest_nullifier_index();
        wallet.storage_mut().key_chain_mut().follow_transaction(
            &ptx.message,
            reverted,
            false,
            &mut index,
        );
        wallet.store_persistent_data().expect("store wallet");
    }

    let bal_after = native_balance(wallet, fee_payer_for_check).await;
    let expected_after = (bal_before as i128 + expected_non_fee_delta) as u128;
    let fee_paid = expected_after
        .checked_sub(bal_after)
        .expect("balance_after <= expected_after");

    TxOutcome {
        hash: hash.to_string(),
        block: block_id,
        reverted,
        fee_paid,
    }
}

async fn deploy_program(
    wallet: &mut WalletCore<SequencerClient>,
    elf: &[u8],
    payer: AccountId,
) -> (AccountId, Program) {
    let program = Program::new(elf.to_vec().into()).expect("valid ELF");
    let user_elf_len = risc0_binfmt::ProgramBinary::decode(elf)
        .expect("RISC Zero binary")
        .user_elf
        .len();
    let header = wallet.create_new_account_public(None).0;
    let segments: Vec<AccountId> =
        std::iter::repeat_with(|| wallet.create_new_account_public(None).0)
            .take(user_elf_len.div_ceil(MAX_SEGMENT_DATA_LEN))
            .collect();
    wallet.store_persistent_data().expect("store wallet");
    ProgramLoader(wallet)
        .deploy(header, &segments, elf.to_vec(), false, Some(payer))
        .await
        .expect("program deploy");
    let deployed = ProgramLoader(wallet)
        .program(header)
        .await
        .expect("read deployed program")
        .expect("deployed program present");
    assert_eq!(deployed.id(), program.id());
    (header, deployed)
}

async fn update_program_in_place(
    wallet: &mut WalletCore<SequencerClient>,
    header: AccountId,
    new_elf: &[u8],
    payer: AccountId,
) -> Program {
    let expected = Program::new(new_elf.to_vec().into()).expect("valid new ELF");
    let user_elf_len = risc0_binfmt::ProgramBinary::decode(new_elf)
        .expect("RISC Zero binary")
        .user_elf
        .len();
    let segments: Vec<AccountId> =
        std::iter::repeat_with(|| wallet.create_new_account_public(None).0)
            .take(user_elf_len.div_ceil(MAX_SEGMENT_DATA_LEN))
            .collect();
    wallet.store_persistent_data().expect("store wallet");
    ProgramLoader(wallet)
        .update(header, &segments, new_elf.to_vec(), false, Some(payer))
        .await
        .expect("program update in place");
    let deployed = ProgramLoader(wallet)
        .program(header)
        .await
        .expect("read updated program")
        .expect("updated program present");
    assert_eq!(deployed.id(), expected.id());
    deployed
}

fn write_genesis_local_json(path: &Path, funded_keys: &[(String, u128)]) {
    let actions: Vec<serde_json::Value> = funded_keys
        .iter()
        .map(|(key_hex, balance)| {
            serde_json::json!({
                "supply_account": {
                    "recipient": {
                        "identified": {
                            "key": key_hex
                        }
                    },
                    "balance": *balance as u64
                }
            })
        })
        .collect();
    let doc = serde_json::json!({
        "home": ".",
        "max_num_tx_in_block": 20,
        "mempool_max_size": 1000,
        "block_create_timeout": "3s",
        "retry_pending_blocks_timeout": "5s",
        "bedrock_config": {
            "channel_id": "0101010101010101010101010101010101010101010101010101010101010101",
            "node_url": "http://localhost:18080"
        },
        "genesis": {
            "channel_params": {
                "minimum_sequencer_stake": 149,
                "posting_timeframe": 300,
                "posting_timeout": 25,
                "max_block_size": 1048576,
                "finality_depth": 35
            },
            "salt": "1111111111111111111111111111111111111111111111111111111111111111",
            "actions": actions
        },
        "gossip": {
            "listen_addr": "/ip4/0.0.0.0/udp/0/quic-v1",
            "bootstrap_peers": []
        }
    });
    std::fs::write(path, serde_json::to_vec_pretty(&doc).unwrap()).expect("write local.json");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "in-place update rehearsal; run with: RISC0_DEV_MODE=1 OLD_VESTING_ELF=<path-to-ag79c-elf> TOKEN_ELF=<path-to-fwx7ce.bin> cargo test -p vesting-e2e --features chain --test update_in_place -- --ignored --nocapture"]
async fn in_place_update_from_ag79c_to_v06_fix_preserves_all_schedules_and_closes_v06() {
    // SAFETY: set before sequencer / prover threads read RISC0_DEV_MODE.
    unsafe { std::env::set_var("RISC0_DEV_MODE", "1") };

    let Some(old_elf_path) = std::env::var("OLD_VESTING_ELF")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
    else {
        eprintln!(
            "skipped: set OLD_VESTING_ELF to the vesting guest ELF of tag program-ag79c-657e2f3 to run this rehearsal"
        );
        return;
    };
    let old_vesting_elf = std::fs::read(&old_elf_path).unwrap_or_else(|e| {
        panic!(
            "failed to read OLD_VESTING_ELF ({}): {e}; build tag program-ag79c-657e2f3 and pass OLD_VESTING_ELF=<path>",
            old_elf_path.display()
        )
    });
    let new_vesting_elf = vesting_methods::VESTING_GUEST_ELF;

    let token_elf_bytes: Vec<u8> = match std::env::var("TOKEN_ELF") {
        Ok(path) if !path.is_empty() => {
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("failed to read TOKEN_ELF={path}: {e}"));
            println!("TOKEN_ELF override: {path} ({} bytes)", bytes.len());
            bytes
        }
        _ => vesting_methods::TOKEN_GUEST_ELF.to_vec(),
    };

    let work = PathBuf::from(std::env::var("E2E_UPDATE_DIR").unwrap_or_else(|_| {
        std::env::temp_dir()
            .join(format!("vesting-update-in-place-{}", std::process::id()))
            .display()
            .to_string()
    }));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create work dir");

    let port = free_port();
    let rpc_url = format!("http://127.0.0.1:{port}");

    let wallet_dir = work.join("wallet");
    std::fs::create_dir_all(&wallet_dir).expect("create wallet dir");
    let (mut wallet, _) = WalletCore::new_init_storage(
        wallet_dir.join("wallet_config.json"),
        wallet_dir.join("storage.json"),
        Some(WalletConfigOverrides {
            sequencer: Some(SequencerConnectionData {
                sequencer_addr: url::Url::parse(&rpc_url).unwrap(),
                basic_auth: None,
            }),
            seq_tx_poll_max_blocks: Some(40),
            seq_poll_max_retries: Some(120),
            ..WalletConfigOverrides::default()
        }),
        "",
    )
    .expect("init wallet");

    let creator = wallet.create_new_account_public(None).0;
    let bene = wallet.create_new_account_public(None).0;
    let pub_other_tok = wallet.create_new_account_public(None).0;
    let priv_claim = wallet.create_new_account_private(None).0;
    let priv_other_tok = wallet.create_new_account_private(None).0;
    wallet.store_persistent_data().expect("store keys");

    let init_key_hex = |w: &WalletCore<SequencerClient>, id: AccountId| -> String {
        let secret = w.storage().key_chain().pub_account_secret(id).unwrap();
        lee::signature::initial_key(secret).to_string()
    };

    let local_json = work.join("local.json");
    write_genesis_local_json(
        &local_json,
        &[
            (init_key_hex(&wallet, creator), 10_000_000_000_000),
            (init_key_hex(&wallet, bene), 1_000_000_000_000),
            (init_key_hex(&wallet, pub_other_tok), 1_000_000_000_000),
        ],
    );

    let seq_home = work.join("seq");
    vesting_e2e::setup_home(&seq_home, &local_json);
    let seq_cfg =
        sequencer_service::SequencerConfig::from_path(&seq_home.join("sequencer_config.json"))
            .unwrap();
    let handle = sequencer_service::run(seq_cfg, SocketAddr::from(([127, 0, 0, 1], port)))
        .await
        .expect("start standalone sequencer");

    // -------------------------------------------------------------------------
    // STEP 2A: Deploy OLD vesting guest (updatable) + real token ELF + InitConfig
    // -------------------------------------------------------------------------
    let (vesting_prog, old_prog) = deploy_program(&mut wallet, &old_vesting_elf, creator).await;
    let old_img_hex = image_id_hex(&old_prog);
    let (token_prog, token_prog_bin) = deploy_program(&mut wallet, &token_elf_bytes, creator).await;
    let token_img_hex = image_id_hex(&token_prog_bin);
    let clock_id = clock::clock_account_id();
    let clock_prog = ProgramLoader(&wallet)
        .program(clock_id)
        .await
        .unwrap()
        .unwrap();

    // Verify loader header has immutable == false (byte 65 == 0) and image_id == old_img_hex.
    let hdr_before = actor_state(&wallet, vesting_prog, PROGRAM_LOADER_ACCOUNT_ID).await;
    assert_eq!(hdr_before.len(), 66);
    assert_eq!(hdr_before[0], 0, "LoaderEntry::Header tag");
    assert_eq!(hex::encode(&hdr_before[1..33]), old_img_hex);
    assert_eq!(hdr_before[65], 0, "OLD program must be updatable");

    let catalog: ProgramCatalog = [
        (vesting_prog, old_prog.clone()),
        (token_prog, token_prog_bin.clone()),
        (clock_id, clock_prog.clone()),
    ]
    .into_iter()
    .collect();

    // Fund vesting_prog so its header key can pay for InitConfig, then InitConfig.
    let r = send_and_confirm(
        &mut wallet,
        vec![
            sign(creator, NATIVE_TOKEN_PROGRAM_ID),
            nosign(vesting_prog, NATIVE_TOKEN_PROGRAM_ID),
        ],
        borsh::to_vec(&native_token::Message::Transfer {
            to: vesting_prog,
            amount: 50_000_000,
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        creator,
        false,
        None,
        -50_000_000,
    )
    .await;
    assert!(!r.reverted, "fund vesting_prog");

    let cfg_addr = config_address(&vesting_prog);
    let r = send_and_confirm(
        &mut wallet,
        vec![
            sign(vesting_prog, vesting_prog),
            nosign(cfg_addr, vesting_prog),
        ],
        borsh::to_vec(&Instruction::InitConfig {
            token_program: token_prog,
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        vesting_prog,
        false,
        None,
        0,
    )
    .await;
    assert!(!r.reverted, "InitConfig");
    assert_eq!(
        config_state(&wallet, vesting_prog).await.token_program,
        token_prog
    );
    println!(
        "STEP 2A [deploy OLD + FWX7CE + InitConfig]: vesting={vesting_prog} old_image={old_img_hex} immutable=false token={token_prog} token_image={token_img_hex}"
    );

    // Create tokens D1 (VEST, held by creator) and D2 (OTHER, held by pub_other_tok),
    // initialize D1 holding on bene, and prepare priv_other_tok (bound + holds D2).
    let def_vest = wallet.create_new_account_public(None).0;
    let def_other = wallet.create_new_account_public(None).0;
    wallet.store_persistent_data().unwrap();

    let r = send_and_confirm(
        &mut wallet,
        vec![sign(def_vest, token_prog), sign(creator, token_prog)],
        borsh::to_vec(&TokenMessage::NewDefinition {
            name: "VEST".into(),
            total_supply: 1_000_000_000_000,
            mint_authority: None,
            holding: creator,
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        creator,
        false,
        None,
        0,
    )
    .await;
    assert!(!r.reverted, "NewDefinition D1");

    let r = send_and_confirm(
        &mut wallet,
        vec![sign(def_other, token_prog), sign(pub_other_tok, token_prog)],
        borsh::to_vec(&TokenMessage::NewDefinition {
            name: "OTHER".into(),
            total_supply: 1_000_000_000_000,
            mint_authority: None,
            holding: pub_other_tok,
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        pub_other_tok,
        false,
        None,
        0,
    )
    .await;
    assert!(!r.reverted, "NewDefinition D2");

    let r = send_and_confirm(
        &mut wallet,
        vec![sign(bene, token_prog), nosign(def_vest, token_prog)],
        borsh::to_vec(&TokenMessage::InitializeHolding {
            definition: def_vest,
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        bene,
        false,
        None,
        0,
    )
    .await;
    assert!(!r.reverted, "InitializeHolding D1 on bene");

    // Fund and bind priv_other_tok, receive its native credit, and initialize D2 holding on it
    // (for V-06 Case 2c after the update).
    let (_dest_m, delivery) = wallet
        .async_destination(
            AccountIdentity::PrivateOwned(priv_other_tok)
                .select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID),
        )
        .expect("async_destination priv_other_tok");
    let r = send_and_confirm(
        &mut wallet,
        vec![sign(creator, NATIVE_TOKEN_PROGRAM_ID)],
        borsh::to_vec(&native_token::Message::Transfer {
            to: priv_other_tok,
            amount: 500_000_000,
        })
        .unwrap(),
        &catalog,
        delivery,
        creator,
        false,
        None,
        -500_000_000,
    )
    .await;
    assert!(!r.reverted, "bind & fund priv_other_tok");
    assert!(wallet
        .get_recovery_binding(priv_other_tok)
        .await
        .unwrap()
        .is_some());

    let pending = wallet.owned_pending_messages().await.unwrap();
    let credit = pending
        .into_iter()
        .find(|m| m.body.to == Actor::native_balance(priv_other_tok))
        .expect("priv_other_tok pending credit");
    let (recv_hash, _) = wallet
        .receive_pending_message_with(credit, vec![], &catalog, None, AsyncDelivery::default())
        .await
        .expect("receive priv_other_tok credit");
    let (recv_tx, recv_blk) = wallet.poll_transaction(recv_hash).await.unwrap();
    let b = wallet.get_block(recv_blk).await.unwrap().unwrap();
    let pos = b
        .body
        .transactions
        .iter()
        .position(|t| t.hash() == recv_hash)
        .unwrap();
    assert!(!b.body.is_reverted(pos));
    if let common::transaction::LeeTransaction::PrivacyPreserving(ptx) = &recv_tx {
        let mut idx = wallet
            .storage_mut()
            .key_chain_mut()
            .build_latest_nullifier_index();
        wallet.storage_mut().key_chain_mut().follow_transaction(
            &ptx.message,
            false,
            false,
            &mut idx,
        );
        wallet.store_persistent_data().unwrap();
    }

    wallet.set_dry_run(false);
    wallet.set_allow_revert(false);
    let (ih_hash, _) = wallet
        .send_tx_with_pre_check(
            vec![
                AccountIdentity::PrivateOwned(priv_other_tok)
                    .select_program_actor_state(token_prog),
                nosign(def_other, token_prog),
            ],
            0,
            borsh::to_vec(&TokenMessage::InitializeHolding {
                definition: def_other,
            })
            .unwrap(),
            &catalog,
            None,
            AsyncDelivery::default(),
            Some(priv_other_tok),
            |_| Ok(()),
        )
        .await
        .expect("priv_other_tok init D2");
    let (ih_tx, ih_blk) = wallet.poll_transaction(ih_hash).await.unwrap();
    let b = wallet.get_block(ih_blk).await.unwrap().unwrap();
    let pos = b
        .body
        .transactions
        .iter()
        .position(|t| t.hash() == ih_hash)
        .unwrap();
    assert!(!b.body.is_reverted(pos));
    if let common::transaction::LeeTransaction::PrivacyPreserving(ptx) = &ih_tx {
        let mut idx = wallet
            .storage_mut()
            .key_chain_mut()
            .build_latest_nullifier_index();
        wallet.storage_mut().key_chain_mut().follow_transaction(
            &ptx.message,
            false,
            false,
            &mut idx,
        );
        wallet.store_persistent_data().unwrap();
    }

    // -------------------------------------------------------------------------
    // STEP 2B: Create 5 schedules with the OLD program + pre-update partial claims
    // -------------------------------------------------------------------------
    let now = now_ms();
    let start = now - 600_000;
    let end = now + 600_000;
    let as_of_pre = now - 300_000; // guaranteed <= block time; clamps to create-time last_time (~50% vested)
    let total: u128 = 100_000_000;
    let float_deposit: u128 = 20_000_000;
    let float_per_claim: u128 = 5_000_000;

    let n_nat = [0x01u8; 32];
    let n_tok_float = [0x02u8; 32];
    let n_tok_plain = [0x03u8; 32];
    let n_milestone = [0x04u8; 32];
    let n_tok_cancel = [0x05u8; 32];
    let s_native = schedule_address(&vesting_prog, &creator, &n_nat);
    let s_tok_float = schedule_address(&vesting_prog, &creator, &n_tok_float);
    let s_tok_plain = schedule_address(&vesting_prog, &creator, &n_tok_plain);
    let s_milestone = schedule_address(&vesting_prog, &creator, &n_milestone);
    let s_tok_cancel = schedule_address(&vesting_prog, &creator, &n_tok_cancel);

    // 1. Native linear schedule
    let r = send_and_confirm(
        &mut wallet,
        vec![
            sign(creator, vesting_prog),
            sign(creator, NATIVE_TOKEN_PROGRAM_ID),
            nosign(s_native, vesting_prog),
            nosign(s_native, NATIVE_TOKEN_PROGRAM_ID),
            nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock_id),
        ],
        borsh::to_vec(&Instruction::Create {
            schedules: vec![NewSchedule {
                nonce: n_nat,
                beneficiary: bene,
                asset: Asset::Native,
                total,
                kind: ScheduleKind::Linear { start, end },
                cancelable: Some(true),
                transferable: Some(false),
                cancel_authority: None,
                milestone_authority: None,
                sponsor: None,
            }],
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        creator,
        false,
        None,
        -(total as i128),
    )
    .await;
    assert!(!r.reverted, "create old native schedule");
    assert_eq!(native_balance(&wallet, s_native).await, total);

    // 2. Token linear schedule WITH fee float + 3. without float + 4. milestone (token) + 5. cancellable token
    let r = send_and_confirm(
        &mut wallet,
        vec![
            sign(creator, vesting_prog),
            sign(creator, token_prog),
            sign(creator, NATIVE_TOKEN_PROGRAM_ID),
            nosign(cfg_addr, vesting_prog),
            nosign(def_vest, token_prog),
            nosign(s_tok_float, vesting_prog),
            nosign(s_tok_float, token_prog),
            nosign(s_tok_float, NATIVE_TOKEN_PROGRAM_ID),
            nosign(s_tok_plain, vesting_prog),
            nosign(s_tok_plain, token_prog),
            nosign(s_milestone, vesting_prog),
            nosign(s_milestone, token_prog),
            nosign(s_tok_cancel, vesting_prog),
            nosign(s_tok_cancel, token_prog),
            nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock_id),
        ],
        borsh::to_vec(&Instruction::Create {
            schedules: vec![
                NewSchedule {
                    nonce: n_tok_float,
                    beneficiary: bene,
                    asset: Asset::Token {
                        program: token_prog,
                        definition: def_vest,
                    },
                    total,
                    kind: ScheduleKind::Linear { start, end },
                    cancelable: Some(true),
                    transferable: Some(false),
                    cancel_authority: None,
                    milestone_authority: None,
                    sponsor: Some(Sponsor {
                        deposit: float_deposit,
                        per_claim: float_per_claim,
                    }),
                },
                NewSchedule {
                    nonce: n_tok_plain,
                    beneficiary: bene,
                    asset: Asset::Token {
                        program: token_prog,
                        definition: def_vest,
                    },
                    total,
                    kind: ScheduleKind::Linear { start, end },
                    cancelable: Some(true),
                    transferable: Some(false),
                    cancel_authority: None,
                    milestone_authority: None,
                    sponsor: None,
                },
                NewSchedule {
                    nonce: n_milestone,
                    beneficiary: bene,
                    asset: Asset::Token {
                        program: token_prog,
                        definition: def_vest,
                    },
                    total,
                    kind: ScheduleKind::Milestone {
                        tranches: vec![30_000_000, 70_000_000],
                    },
                    cancelable: Some(true),
                    transferable: Some(false),
                    cancel_authority: None,
                    milestone_authority: None,
                    sponsor: None,
                },
                NewSchedule {
                    nonce: n_tok_cancel,
                    beneficiary: bene,
                    asset: Asset::Token {
                        program: token_prog,
                        definition: def_vest,
                    },
                    total,
                    kind: ScheduleKind::Linear { start, end },
                    cancelable: Some(true),
                    transferable: Some(false),
                    cancel_authority: None,
                    milestone_authority: None,
                    sponsor: None,
                },
            ],
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        creator,
        false,
        None,
        -(float_deposit as i128),
    )
    .await;
    assert!(!r.reverted, "create 4 old token schedules");
    assert_eq!(
        token_holding_balance(&wallet, s_tok_float, token_prog, def_vest).await,
        total
    );
    assert_eq!(native_balance(&wallet, s_tok_float).await, float_deposit);
    assert_eq!(
        token_holding_balance(&wallet, s_tok_plain, token_prog, def_vest).await,
        total
    );
    assert_eq!(
        token_holding_balance(&wallet, s_milestone, token_prog, def_vest).await,
        total
    );
    assert_eq!(
        token_holding_balance(&wallet, s_tok_cancel, token_prog, def_vest).await,
        total
    );
    println!(
        "STEP 2B [create 5 OLD schedules]: s_native=100000000 s_tok_float=(100000000 D1, 20000000 float) s_tok_plain=100000000 s_milestone=100000000([30M,70M]) s_tok_cancel=100000000"
    );

    // Pre-update partial claim on s_native (with OLD program)
    let nat_pre_expected = schedule_state(&wallet, s_native, vesting_prog)
        .await
        .schedule
        .unwrap()
        .claimable_at(as_of_pre);
    assert!(nat_pre_expected > 0);
    let r = send_and_confirm(
        &mut wallet,
        vec![
            sign(bene, vesting_prog),
            nosign(s_native, vesting_prog),
            nosign(s_native, NATIVE_TOKEN_PROGRAM_ID),
            nosign(bene, NATIVE_TOKEN_PROGRAM_ID),
        ],
        borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_native,
            to: bene,
            to_private: false,
            as_of: as_of_pre,
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        bene,
        false,
        None,
        nat_pre_expected as i128,
    )
    .await;
    assert!(!r.reverted, "pre-update native claim");
    let nat_claimed_pre = schedule_state(&wallet, s_native, vesting_prog)
        .await
        .schedule
        .unwrap()
        .claimed;
    assert_eq!(nat_claimed_pre, nat_pre_expected);
    assert_eq!(
        native_balance(&wallet, s_native).await,
        total - nat_claimed_pre
    );
    println!(
        "STEP 2C [pre-update native ClaimAsOf on OLD]: block {} tx {} | claimed={} escrow={} fee={}",
        r.block,
        r.hash,
        nat_claimed_pre,
        native_balance(&wallet, s_native).await,
        r.fee_paid
    );

    // Pre-update partial public token claim on s_tok_plain (with OLD program)
    let tok_pre_expected = schedule_state(&wallet, s_tok_plain, vesting_prog)
        .await
        .schedule
        .unwrap()
        .claimable_at(as_of_pre);
    assert!(tok_pre_expected > 0);
    let r = send_and_confirm(
        &mut wallet,
        vec![
            sign(bene, vesting_prog),
            nosign(s_tok_plain, vesting_prog),
            nosign(s_tok_plain, token_prog),
            nosign(cfg_addr, vesting_prog),
            nosign(bene, token_prog),
        ],
        borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_tok_plain,
            to: bene,
            to_private: false,
            as_of: as_of_pre,
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        bene,
        false,
        None,
        0,
    )
    .await;
    assert!(!r.reverted, "pre-update public token claim");
    let tok_claimed_pre = schedule_state(&wallet, s_tok_plain, vesting_prog)
        .await
        .schedule
        .unwrap()
        .claimed;
    assert_eq!(tok_claimed_pre, tok_pre_expected);
    assert_eq!(
        token_holding_balance(&wallet, s_tok_plain, token_prog, def_vest).await,
        total - tok_claimed_pre
    );
    let mut bene_d1 = token_holding_balance(&wallet, bene, token_prog, def_vest).await;
    assert_eq!(bene_d1, tok_claimed_pre);
    println!(
        "STEP 2D [pre-update token ClaimAsOf on OLD]: block {} tx {} | claimed={} escrow={} bene_D1={} fee={}",
        r.block,
        r.hash,
        tok_claimed_pre,
        token_holding_balance(&wallet, s_tok_plain, token_prog, def_vest).await,
        bene_d1,
        r.fee_paid
    );

    // -------------------------------------------------------------------------
    // STEP 3: IN-PLACE UPDATE of vesting_prog from OLD to NEW (v06-fix)
    // -------------------------------------------------------------------------
    let new_prog =
        update_program_in_place(&mut wallet, vesting_prog, new_vesting_elf, creator).await;
    let new_img_hex = image_id_hex(&new_prog);
    assert_ne!(
        new_img_hex, old_img_hex,
        "updated image id must differ from old image id"
    );

    let hdr_after = actor_state(&wallet, vesting_prog, PROGRAM_LOADER_ACCOUNT_ID).await;
    assert_eq!(hdr_after.len(), 66);
    assert_eq!(hdr_after[0], 0);
    assert_eq!(
        hex::encode(&hdr_after[1..33]),
        new_img_hex,
        "loader header must now hold the new image id"
    );
    assert_eq!(
        config_state(&wallet, vesting_prog).await.token_program,
        token_prog,
        "(C, V) config intact across in-place update"
    );
    // Rebuild catalog entry for the SAME vesting_prog id with the NEW program binary.
    let catalog: ProgramCatalog = [
        (vesting_prog, new_prog),
        (token_prog, token_prog_bin),
        (clock_id, clock_prog),
    ]
    .into_iter()
    .collect();
    println!(
        "STEP 3 [IN-PLACE UPDATE]: program={vesting_prog} (unchanged) old_image={old_img_hex} -> new_image={new_img_hex} config_token={token_prog} intact=true"
    );

    // -------------------------------------------------------------------------
    // STEP 4: Exercise every operation with NEW code on OLD schedules + new + 121-batch
    // -------------------------------------------------------------------------
    // Step 3 (4 segments + header update) advances wall-clock time well past Step 2's `last_time`.
    // Setting `as_of_post = now_ms() - 10_000` is strictly after Step 2's `last_time` (positive
    // delta on already-partially-claimed schedules) yet strictly before the previous block's clock
    // timestamp (so both `ClaimAsOf(as_of_post)` and a subsequent clock `Claim` advance `claimed`).
    let as_of_post = now_ms() - 10_000;

    // 4a. Public token ClaimAsOf on OLD s_tok_plain (which already had claimed > 0)
    {
        let st_before = schedule_state(&wallet, s_tok_plain, vesting_prog)
            .await
            .schedule
            .unwrap();
        let delta = st_before.claimable_at(as_of_post);
        assert!(delta > 0, "4a delta > 0");
        let r = send_and_confirm(
            &mut wallet,
            vec![
                sign(bene, vesting_prog),
                nosign(s_tok_plain, vesting_prog),
                nosign(s_tok_plain, token_prog),
                nosign(cfg_addr, vesting_prog),
                nosign(bene, token_prog),
            ],
            borsh::to_vec(&Instruction::ClaimAsOf {
                schedule: s_tok_plain,
                to: bene,
                to_private: false,
                as_of: as_of_post,
            })
            .unwrap(),
            &catalog,
            AsyncDelivery::default(),
            bene,
            false,
            None,
            0,
        )
        .await;
        assert!(!r.reverted, "4a post-update public token ClaimAsOf");
        let st = schedule_state(&wallet, s_tok_plain, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, tok_claimed_pre + delta);
        assert_eq!(
            token_holding_balance(&wallet, s_tok_plain, token_prog, def_vest).await,
            total - st.claimed
        );
        bene_d1 += delta;
        assert_eq!(
            token_holding_balance(&wallet, bene, token_prog, def_vest).await,
            bene_d1
        );
        println!(
            "STEP 4a [OLD s_tok_plain public ClaimAsOf]: block {} tx {} | delta={delta} claimed={} escrow={} bene_D1={} fee={}",
            r.block,
            r.hash,
            st.claimed,
            token_holding_balance(&wallet, s_tok_plain, token_prog, def_vest).await,
            bene_d1,
            r.fee_paid
        );
    }

    // 4b. Public token clock Claim (Instruction::Claim) on OLD s_tok_plain
    {
        let claimed_before = schedule_state(&wallet, s_tok_plain, vesting_prog)
            .await
            .schedule
            .unwrap()
            .claimed;
        let r = send_and_confirm(
            &mut wallet,
            vec![
                sign(bene, vesting_prog),
                nosign(s_tok_plain, vesting_prog),
                nosign(s_tok_plain, token_prog),
                nosign(cfg_addr, vesting_prog),
                nosign(bene, token_prog),
                nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock_id),
            ],
            borsh::to_vec(&Instruction::Claim {
                schedule: s_tok_plain,
                to: bene,
                to_private: false,
                granularity: 1,
            })
            .unwrap(),
            &catalog,
            AsyncDelivery::default(),
            bene,
            false,
            None,
            0,
        )
        .await;
        assert!(!r.reverted, "4b post-update public token clock Claim");
        let st = schedule_state(&wallet, s_tok_plain, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert!(
            st.claimed > claimed_before,
            "4b clock claim must advance claimed"
        );
        let delta = st.claimed - claimed_before;
        assert_eq!(
            token_holding_balance(&wallet, s_tok_plain, token_prog, def_vest).await,
            total - st.claimed
        );
        bene_d1 += delta;
        assert_eq!(
            token_holding_balance(&wallet, bene, token_prog, def_vest).await,
            bene_d1
        );
        println!(
            "STEP 4b [OLD s_tok_plain public clock Claim]: block {} tx {} | delta={delta} claimed={} escrow={} bene_D1={} fee={}",
            r.block,
            r.hash,
            st.claimed,
            token_holding_balance(&wallet, s_tok_plain, token_prog, def_vest).await,
            bene_d1,
            r.fee_paid
        );
    }

    // 4c. Private token ClaimAsOf (to_private: true) on OLD s_tok_float (with fee float!)
    {
        let st_before = schedule_state(&wallet, s_tok_float, vesting_prog)
            .await
            .schedule
            .unwrap();
        let expected_payout = st_before.claimable_at(as_of_post);
        assert!(expected_payout > 0, "4c expected_payout > 0");

        let opening = [0x5Au8; 32];
        let alias = priv_claim.blinded(&opening);
        let priv_id = AccountIdentity::PrivateOwned(priv_claim);
        let mut tok_mention = priv_id.clone().select_program_actor_state(token_prog);
        tok_mention.address_openings.insert(opening);
        let mut nat_mention = priv_id.select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID);
        nat_mention.address_openings.insert(opening);

        let r = send_and_confirm(
            &mut wallet,
            vec![
                sign(bene, vesting_prog),
                nosign(s_tok_float, vesting_prog),
                nosign(s_tok_float, token_prog),
                nosign(cfg_addr, vesting_prog),
                tok_mention,
                nosign(def_vest, token_prog),
                nat_mention,
                nosign(s_tok_float, NATIVE_TOKEN_PROGRAM_ID),
                sign(bene, NATIVE_TOKEN_PROGRAM_ID),
            ],
            borsh::to_vec(&Instruction::ClaimAsOf {
                schedule: s_tok_float,
                to: alias,
                to_private: true,
                as_of: as_of_post,
            })
            .unwrap(),
            &catalog,
            AsyncDelivery::default(),
            bene,
            false,
            None,
            0,
        )
        .await;
        assert!(!r.reverted, "4c post-update private token ClaimAsOf");
        let full_st = schedule_state(&wallet, s_tok_float, vesting_prog).await;
        let st = full_st.schedule.unwrap();
        assert_eq!(st.claimed, expected_payout);
        assert_eq!(full_st.float, float_deposit - float_per_claim);
        assert_eq!(
            token_holding_balance(&wallet, s_tok_float, token_prog, def_vest).await,
            total - expected_payout
        );
        assert_eq!(
            native_balance(&wallet, s_tok_float).await,
            float_deposit - float_per_claim
        );
        let priv_acc = wallet
            .get_account_private(priv_claim)
            .expect("priv_claim private state updated");
        let priv_nat = priv_acc.data.native_balance().unwrap();
        let priv_d1 = match TokenState::decode(priv_acc.data.actor_state(token_prog)) {
            Some(TokenState::Holding(h)) => {
                assert_eq!(h.definition_id, def_vest);
                h.balance
            }
            other => panic!("expected priv_claim D1 holding, got {other:?}"),
        };
        assert_eq!(priv_d1, expected_payout);
        assert_eq!(priv_nat, float_per_claim);
        println!(
            "STEP 4c [OLD s_tok_float private token ClaimAsOf]: block {} tx {} | claimed={} escrow={} float={} priv_D1={priv_d1} priv_native={priv_nat} fee={}",
            r.block,
            r.hash,
            st.claimed,
            token_holding_balance(&wallet, s_tok_float, token_prog, def_vest).await,
            full_st.float,
            r.fee_paid
        );
    }

    // 4d. Native ClaimAsOf on OLD s_native (which already had claimed > 0)
    {
        let st_before = schedule_state(&wallet, s_native, vesting_prog)
            .await
            .schedule
            .unwrap();
        let delta = st_before.claimable_at(as_of_post);
        assert!(delta > 0, "4d delta > 0");
        let r = send_and_confirm(
            &mut wallet,
            vec![
                sign(bene, vesting_prog),
                nosign(s_native, vesting_prog),
                nosign(s_native, NATIVE_TOKEN_PROGRAM_ID),
                nosign(bene, NATIVE_TOKEN_PROGRAM_ID),
            ],
            borsh::to_vec(&Instruction::ClaimAsOf {
                schedule: s_native,
                to: bene,
                to_private: false,
                as_of: as_of_post,
            })
            .unwrap(),
            &catalog,
            AsyncDelivery::default(),
            bene,
            false,
            None,
            delta as i128,
        )
        .await;
        assert!(!r.reverted, "4d post-update native ClaimAsOf");
        let st = schedule_state(&wallet, s_native, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, nat_claimed_pre + delta);
        assert_eq!(native_balance(&wallet, s_native).await, total - st.claimed);
        println!(
            "STEP 4d [OLD s_native public ClaimAsOf]: block {} tx {} | delta={delta} claimed={} escrow={} fee={}",
            r.block,
            r.hash,
            st.claimed,
            native_balance(&wallet, s_native).await,
            r.fee_paid
        );
    }

    // 4e. Milestone signal + claim on OLD s_milestone (tranche 0 = 30_000_000 D1)
    {
        let r_sig = send_and_confirm(
            &mut wallet,
            vec![
                sign(creator, vesting_prog),
                nosign(s_milestone, vesting_prog),
                nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock_id),
            ],
            borsh::to_vec(&Instruction::SignalMilestone {
                schedule: s_milestone,
                index: 0,
            })
            .unwrap(),
            &catalog,
            AsyncDelivery::default(),
            creator,
            false,
            None,
            0,
        )
        .await;
        assert!(!r_sig.reverted, "4e SignalMilestone 0");

        let r_clm = send_and_confirm(
            &mut wallet,
            vec![
                sign(bene, vesting_prog),
                nosign(s_milestone, vesting_prog),
                nosign(s_milestone, token_prog),
                nosign(cfg_addr, vesting_prog),
                nosign(bene, token_prog),
            ],
            borsh::to_vec(&Instruction::ClaimAsOf {
                schedule: s_milestone,
                to: bene,
                to_private: false,
                as_of: as_of_post,
            })
            .unwrap(),
            &catalog,
            AsyncDelivery::default(),
            bene,
            false,
            None,
            0,
        )
        .await;
        assert!(!r_clm.reverted, "4e milestone claim");
        let st = schedule_state(&wallet, s_milestone, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, 30_000_000);
        assert_eq!(
            token_holding_balance(&wallet, s_milestone, token_prog, def_vest).await,
            70_000_000
        );
        bene_d1 += 30_000_000;
        assert_eq!(
            token_holding_balance(&wallet, bene, token_prog, def_vest).await,
            bene_d1
        );
        println!(
            "STEP 4e [OLD s_milestone signal 0 + claim]: sig_block={} claim_block={} | claimed={} escrow={} bene_D1={} fee={}",
            r_sig.block,
            r_clm.block,
            st.claimed,
            token_holding_balance(&wallet, s_milestone, token_prog, def_vest).await,
            bene_d1,
            r_clm.fee_paid
        );
    }

    // 4f. Cancel OLD token schedule s_tok_cancel (refund lands on creator)
    let cancel_vested_escrow: u128;
    {
        let creator_d1_before = token_holding_balance(&wallet, creator, token_prog, def_vest).await;
        let r = send_and_confirm(
            &mut wallet,
            vec![
                sign(creator, vesting_prog),
                nosign(s_tok_cancel, vesting_prog),
                nosign(s_tok_cancel, token_prog),
                nosign(cfg_addr, vesting_prog),
                nosign(creator, token_prog),
                nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock_id),
            ],
            borsh::to_vec(&Instruction::Cancel {
                schedule: s_tok_cancel,
            })
            .unwrap(),
            &catalog,
            AsyncDelivery::default(),
            creator,
            false,
            None,
            0,
        )
        .await;
        assert!(!r.reverted, "4f cancel OLD token schedule");
        let st = schedule_state(&wallet, s_tok_cancel, vesting_prog)
            .await
            .schedule
            .unwrap();
        let rec = st.cancelled.expect("cancelled record present");
        let refund = total - rec.vested_at_cancel;
        assert!(refund > 0 && rec.vested_at_cancel > 0);
        cancel_vested_escrow = rec.vested_at_cancel;
        assert_eq!(st.claimed, 0);
        assert_eq!(
            token_holding_balance(&wallet, s_tok_cancel, token_prog, def_vest).await,
            cancel_vested_escrow
        );
        let creator_d1_after = token_holding_balance(&wallet, creator, token_prog, def_vest).await;
        assert_eq!(creator_d1_after, creator_d1_before + refund);
        println!(
            "STEP 4f [OLD s_tok_cancel Cancel]: block {} tx {} | vested_at_cancel={} refund={refund} escrow={} creator_D1_delta=+{refund} fee={}",
            r.block,
            r.hash,
            rec.vested_at_cancel,
            cancel_vested_escrow,
            r.fee_paid
        );
    }

    // 4g. V-06 Case 2c on OLD s_tok_cancel (which has vested_at_cancel > 0 claimable):
    //     hand-built ClaimAsOf { to_private: false } targeting bound priv_other_tok (holds D2)
    //     while omitting (priv_other_tok, token_prog) — MUST REVERT with claimed=0 & escrow unchanged.
    {
        let accounts = vec![
            sign(bene, vesting_prog),
            nosign(s_tok_cancel, vesting_prog),
            nosign(s_tok_cancel, token_prog),
            nosign(cfg_addr, vesting_prog),
            // Intentionally OMITTED: (priv_other_tok, token_prog)
        ];
        let msg = borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_tok_cancel,
            to: priv_other_tok,
            to_private: false,
            as_of: as_of_post,
        })
        .unwrap();
        let sim_reason =
            simulate_revert_reason(&mut wallet, accounts.clone(), msg.clone(), &catalog, None)
                .await;
        assert!(
            sim_reason.is_some(),
            "4g V-06 case 2c must fail synchronously in simulation"
        );
        let pubs_before = list_clear_publications(&wallet).await.len();
        let r = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            bene,
            true,
            None,
            0,
        )
        .await;
        assert!(r.reverted, "4g V-06 case 2c must REVERT on chain");
        let st = schedule_state(&wallet, s_tok_cancel, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, 0, "4g claimed unchanged");
        assert_eq!(
            token_holding_balance(&wallet, s_tok_cancel, token_prog, def_vest).await,
            cancel_vested_escrow,
            "4g escrow unchanged"
        );
        assert_eq!(
            list_clear_publications(&wallet).await.len(),
            pubs_before,
            "4g 0 new publications"
        );
        println!(
            "STEP 4g [V-06 case 2c on OLD s_tok_cancel]: REVERTED in block {} tx {} | sim_revert={sim_reason:?} | claimed=0 escrow={cancel_vested_escrow} pubs_delta=0 fee={}",
            r.block, r.hash, r.fee_paid
        );
    }

    // 4h. Create ONE NEW token schedule AFTER the update and claim from it
    {
        let n_new_tok = [0x06u8; 32];
        let s_new_tok = schedule_address(&vesting_prog, &creator, &n_new_tok);
        let new_total: u128 = 50_000_000;
        let creator_d1_before = token_holding_balance(&wallet, creator, token_prog, def_vest).await;
        let r_cr = send_and_confirm(
            &mut wallet,
            vec![
                sign(creator, vesting_prog),
                sign(creator, token_prog),
                nosign(cfg_addr, vesting_prog),
                nosign(def_vest, token_prog),
                nosign(s_new_tok, vesting_prog),
                nosign(s_new_tok, token_prog),
                nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock_id),
            ],
            borsh::to_vec(&Instruction::Create {
                schedules: vec![NewSchedule {
                    nonce: n_new_tok,
                    beneficiary: bene,
                    asset: Asset::Token {
                        program: token_prog,
                        definition: def_vest,
                    },
                    total: new_total,
                    kind: ScheduleKind::Linear { start, end },
                    cancelable: Some(true),
                    transferable: Some(false),
                    cancel_authority: None,
                    milestone_authority: None,
                    sponsor: None,
                }],
            })
            .unwrap(),
            &catalog,
            AsyncDelivery::default(),
            creator,
            false,
            None,
            0,
        )
        .await;
        assert!(!r_cr.reverted, "4h create NEW token schedule");
        assert_eq!(
            token_holding_balance(&wallet, s_new_tok, token_prog, def_vest).await,
            new_total
        );
        assert_eq!(
            token_holding_balance(&wallet, creator, token_prog, def_vest).await,
            creator_d1_before - new_total
        );

        let expected_payout = schedule_state(&wallet, s_new_tok, vesting_prog)
            .await
            .schedule
            .unwrap()
            .claimable_at(as_of_post);
        assert!(expected_payout > 0);
        let r_clm = send_and_confirm(
            &mut wallet,
            vec![
                sign(bene, vesting_prog),
                nosign(s_new_tok, vesting_prog),
                nosign(s_new_tok, token_prog),
                nosign(cfg_addr, vesting_prog),
                nosign(bene, token_prog),
            ],
            borsh::to_vec(&Instruction::ClaimAsOf {
                schedule: s_new_tok,
                to: bene,
                to_private: false,
                as_of: as_of_post,
            })
            .unwrap(),
            &catalog,
            AsyncDelivery::default(),
            bene,
            false,
            None,
            0,
        )
        .await;
        assert!(!r_clm.reverted, "4h claim from NEW token schedule");
        let st = schedule_state(&wallet, s_new_tok, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, expected_payout);
        assert_eq!(
            token_holding_balance(&wallet, s_new_tok, token_prog, def_vest).await,
            new_total - expected_payout
        );
        bene_d1 += expected_payout;
        assert_eq!(
            token_holding_balance(&wallet, bene, token_prog, def_vest).await,
            bene_d1
        );
        println!(
            "STEP 4h [NEW s_new_tok Create + ClaimAsOf]: create_block={} claim_block={} | claimed={} escrow={} bene_D1={} fee={}",
            r_cr.block,
            r_clm.block,
            st.claimed,
            token_holding_balance(&wallet, s_new_tok, token_prog, def_vest).await,
            bene_d1,
            r_clm.fee_paid
        );
    }

    // 4i. 121-schedule batch Create AFTER update (V-14: MAX_BATCH changed 140 -> 120):
    //     must be refused with `vesting error 7` (both simulation and on-chain revert).
    {
        let n = 121usize;
        let mut accounts = vec![
            sign(creator, vesting_prog),
            sign(creator, NATIVE_TOKEN_PROGRAM_ID),
            nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock_id),
        ];
        let mut schedules = Vec::with_capacity(n);
        let mut first_sched = AccountId::default();
        for i in 0..n {
            let mut nonce = [0u8; 32];
            nonce[0] = 0x99;
            nonce[1..3].copy_from_slice(&(i as u16).to_le_bytes());
            let s = schedule_address(&vesting_prog, &creator, &nonce);
            if i == 0 {
                first_sched = s;
            }
            accounts.push(nosign(s, vesting_prog));
            accounts.push(nosign(s, NATIVE_TOKEN_PROGRAM_ID));
            schedules.push(NewSchedule {
                nonce,
                beneficiary: bene,
                asset: Asset::Native,
                total: 1_000,
                kind: ScheduleKind::Linear { start: 1, end: 2 },
                cancelable: None,
                transferable: None,
                cancel_authority: None,
                milestone_authority: None,
                sponsor: None,
            });
        }
        let msg = borsh::to_vec(&Instruction::Create { schedules }).unwrap();
        let reason = simulate_revert_reason(
            &mut wallet,
            accounts.clone(),
            msg.clone(),
            &catalog,
            Some(10_000_000),
        )
        .await
        .expect("4i 121-schedule batch must revert in simulation");
        assert!(
            reason.contains("vesting error 7"),
            "4i expected `vesting error 7`, got: {reason}"
        );
        let r = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            creator,
            true,
            Some(10_000_000),
            0,
        )
        .await;
        assert!(r.reverted, "4i 121-schedule batch must REVERT on chain");
        assert!(
            actor_state(&wallet, first_sched, vesting_prog)
                .await
                .is_empty(),
            "4i no schedule created"
        );
        assert_eq!(
            native_balance(&wallet, first_sched).await,
            0,
            "4i no escrow funded"
        );
        println!(
            "STEP 4i [121-schedule Create after update]: REVERTED in block {} tx {} | reason={reason:?} | first_escrow=0 fee={}",
            r.block, r.hash, r.fee_paid
        );
    }

    handle.shutdown().await;
    let _ = std::fs::remove_dir_all(&work);
}
