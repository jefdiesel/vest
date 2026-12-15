//! V-06 sequencer test: atomicity of `ClaimAsOf` and `Cancel` when a hand-built transaction omits
//! the recipient's escrow actor (`(to, native)` / `(to, T)` on claim; `(creator, native)` /
//! `(creator, T)` on cancel).
//!
//! Runs against a real in-process LEZ v0.4.1 standalone sequencer (`RISC0_DEV_MODE=1`) using the
//! same `wallet`, `lee_core`, `lee`, `token_core`, and `vesting_program` crates the Vest SDK uses
//! (`sdk/src/lez.rs`), copying its transaction-building pattern and dropping the recipient actor
//! mention.

use std::{
    net::{SocketAddr, TcpListener},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use borsh::BorshDeserialize;
use lee::{privacy_preserving_transaction::circuit::ProgramCatalog, program::Program};
use lee_core::{
    account::{AccountId, Actor},
    native_token::{self, NATIVE_TOKEN_PROGRAM_ID},
    program::Publication,
};
use sequencer_service_rpc::SequencerClient;
use token_core::{Message as TokenMessage, TokenState};
use vesting_core::ScheduleKind;
use vesting_program::{
    clock, config_address, schedule_address, Asset, Instruction, NewSchedule, ScheduleState,
};
use wallet::{
    config::{SequencerConnectionData, WalletConfigOverrides},
    program_facades::program_loader::ProgramLoader,
    AccountIdentity, AccountMention, AsyncDelivery, DryRunReport, ExecutionFailureKind, WalletCore,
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

async fn account_nonce(wallet: &WalletCore<SequencerClient>, account: AccountId) -> u128 {
    wallet
        .get_account_view(Actor::native_balance(account))
        .await
        .expect("get_account_view nonce")
        .map_or(0, |acc| acc.nonce.0)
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

/// Outcome of a submitted transaction on the real sequencer.
struct TxOutcome {
    hash: String,
    block: u64,
    reverted: bool,
    fee_paid: u128,
    nonce_before: u128,
    nonce_after: u128,
}

/// Dry-run a public transaction to capture the sequencer executor's exact revert reason (if any).
async fn simulate_revert_reason(
    wallet: &mut WalletCore<SequencerClient>,
    accounts: Vec<AccountMention>,
    message: Vec<u8>,
    catalog: &ProgramCatalog,
) -> Option<String> {
    wallet.set_dry_run(true);
    wallet.set_allow_revert(false);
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
    match res {
        Err(ExecutionFailureKind::DryRun(report)) => match *report {
            DryRunReport::Public { revert_reason, .. } => revert_reason,
            DryRunReport::Private { .. } => None,
        },
        Err(other) => panic!("unexpected dry-run error: {other}"),
        Ok(_) => panic!("dry-run unexpectedly submitted"),
    }
}

/// Submit a transaction to the real sequencer, wait for block inclusion, follow private storage
/// updates if any, and measure the signer's fee and nonce advance.
async fn send_and_confirm(
    wallet: &mut WalletCore<SequencerClient>,
    accounts: Vec<AccountMention>,
    message: Vec<u8>,
    catalog: &ProgramCatalog,
    async_delivery: AsyncDelivery,
    fee_payer_for_check: AccountId,
    allow_revert: bool,
    expected_non_fee_delta: i128,
) -> TxOutcome {
    let bal_before = native_balance(wallet, fee_payer_for_check).await;
    let nonce_before = account_nonce(wallet, fee_payer_for_check).await;

    wallet.set_dry_run(false);
    wallet.set_allow_revert(allow_revert);
    let (hash, _) = wallet
        .send_tx(accounts, 0, message, catalog, None, async_delivery)
        .await
        .expect("send_tx accepted by sequencer");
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
    let nonce_after = account_nonce(wallet, fee_payer_for_check).await;
    let expected_after = (bal_before as i128 + expected_non_fee_delta) as u128;
    let fee_paid = expected_after
        .checked_sub(bal_after)
        .expect("balance_after <= expected_after");

    TxOutcome {
        hash: hash.to_string(),
        block: block_id,
        reverted,
        fee_paid,
        nonce_before,
        nonce_after,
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

fn write_genesis_local_json(path: &PathBuf, funded_keys: &[(String, u128)]) {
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
#[ignore = "in-process LEZ v0.4.1 sequencer, about 6 minutes: RISC0_DEV_MODE=1 cargo test -p vesting-e2e --test v06 -- --ignored --nocapture"]
async fn v06_undeclared_recipient_actor_on_real_executor() {
    // SAFETY: set before sequencer / prover threads read RISC0_DEV_MODE.
    unsafe { std::env::set_var("RISC0_DEV_MODE", "1") };

    let work = PathBuf::from(std::env::var("E2E_V06_DIR").unwrap_or_else(|_| {
        std::env::temp_dir()
            .join(format!("vesting-v06-{}", std::process::id()))
            .display()
            .to_string()
    }));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create work dir");

    let port = free_port();
    let rpc_url = format!("http://127.0.0.1:{port}");

    // 1. Initialize a fresh wallet and generate our test accounts before genesis so we can fund
    //    creator, beneficiary, cancel_authority, and pub_other_tok directly in genesis.
    let wallet_dir = work.join("wallet");
    std::fs::create_dir_all(&wallet_dir).expect("create wallet dir");
    let config_path = wallet_dir.join("wallet_config.json");
    let storage_path = wallet_dir.join("storage.json");
    let overrides = WalletConfigOverrides {
        sequencer: Some(SequencerConnectionData {
            sequencer_addr: url::Url::parse(&rpc_url).unwrap(),
            basic_auth: None,
        }),
        seq_tx_poll_max_blocks: Some(40),
        seq_poll_max_retries: Some(120),
        ..WalletConfigOverrides::default()
    };
    let (mut wallet, _mnemonic) = WalletCore::new_init_storage(
        config_path.clone(),
        storage_path.clone(),
        Some(overrides),
        "",
    )
    .expect("init wallet");

    let creator = wallet.create_new_account_public(None).0;
    let bene = wallet.create_new_account_public(None).0;
    let cancel_auth = wallet.create_new_account_public(None).0;
    let pub_empty = wallet.create_new_account_public(None).0;
    let pub_other_tok = wallet.create_new_account_public(None).0;
    let priv_empty = wallet.create_new_account_private(None).0;
    let priv_other_tok = wallet.create_new_account_private(None).0;
    wallet.store_persistent_data().expect("store initial keys");

    let init_key_hex = |w: &WalletCore<SequencerClient>, id: AccountId| -> String {
        let secret = w
            .storage()
            .key_chain()
            .pub_account_secret(id)
            .expect("public secret");
        lee::signature::initial_key(secret).to_string()
    };

    let local_json = work.join("local.json");
    write_genesis_local_json(
        &local_json,
        &[
            (init_key_hex(&wallet, creator), 10_000_000_000_000),
            (init_key_hex(&wallet, bene), 1_000_000_000_000),
            (init_key_hex(&wallet, cancel_auth), 1_000_000_000_000),
            (init_key_hex(&wallet, pub_other_tok), 1_000_000_000_000),
        ],
    );

    // 2. Start the in-process LEZ v0.4.1 standalone sequencer.
    let seq_home = work.join("seq");
    vesting_e2e::setup_home(&seq_home, &local_json);
    let seq_cfg =
        sequencer_service::SequencerConfig::from_path(&seq_home.join("sequencer_config.json"))
            .expect("load sequencer config");
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let handle = sequencer_service::run(seq_cfg, addr)
        .await
        .expect("start standalone sequencer");

    // 3. Deploy Vest and the 0.4 Token Program (optional `TOKEN_ELF` env var overrides the
    //    built-in vendored `TOKEN_GUEST_ELF`).
    let (vesting_prog, vesting_elf) =
        deploy_program(&mut wallet, vesting_methods::VESTING_GUEST_ELF, creator).await;
    let token_elf_bytes: Vec<u8> = match std::env::var("TOKEN_ELF") {
        Ok(path) if !path.is_empty() => {
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("failed to read TOKEN_ELF={path}: {e}"));
            println!("TOKEN_ELF override: {path} ({} bytes)", bytes.len());
            bytes
        }
        _ => vesting_methods::TOKEN_GUEST_ELF.to_vec(),
    };
    let (token_prog, token_elf) = deploy_program(&mut wallet, &token_elf_bytes, creator).await;
    let token_image_hex: String = token_elf
        .id()
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .map(|b| format!("{b:02x}"))
        .collect();
    println!("deployed token program {token_prog} image_id={token_image_hex}");
    let clock_id = clock::clock_account_id();
    let clock_prog = ProgramLoader(&wallet)
        .program(clock_id)
        .await
        .expect("clock program query")
        .expect("clock program deployed");

    let catalog: ProgramCatalog = [
        (vesting_prog, vesting_elf),
        (token_prog, token_elf),
        (clock_id, clock_prog),
    ]
    .into_iter()
    .collect();

    // Fund the vesting program account so its header key can pay for InitConfig.
    let fund_prog = send_and_confirm(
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
        -50_000_000,
    )
    .await;
    assert!(!fund_prog.reverted, "fund vesting program");

    // Initialize write-once config PDA (C, V) pinning token_prog.
    let cfg_addr = config_address(&vesting_prog);
    let init_cfg = send_and_confirm(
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
        0,
    )
    .await;
    assert!(!init_cfg.reverted, "InitConfig");

    // 4. Create two token definitions under token_prog:
    //    - def_vest (D1): held by creator (1_000_000_000_000), used in vesting schedules.
    //    - def_other (D2): held by pub_other_tok (1_000_000_000_000), a DIFFERENT token.
    let def_vest = wallet.create_new_account_public(None).0;
    let def_other = wallet.create_new_account_public(None).0;
    wallet.store_persistent_data().expect("store defs");

    let new_d1 = send_and_confirm(
        &mut wallet,
        vec![sign(def_vest, token_prog), sign(creator, token_prog)],
        borsh::to_vec(&TokenMessage::NewDefinition {
            name: "VEST".to_string(),
            total_supply: 1_000_000_000_000,
            mint_authority: None,
            holding: creator,
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        creator,
        false,
        0,
    )
    .await;
    assert!(!new_d1.reverted, "NewDefinition D1");
    assert_eq!(
        token_holding_balance(&wallet, creator, token_prog, def_vest).await,
        1_000_000_000_000
    );

    let new_d2 = send_and_confirm(
        &mut wallet,
        vec![sign(def_other, token_prog), sign(pub_other_tok, token_prog)],
        borsh::to_vec(&TokenMessage::NewDefinition {
            name: "OTHER".to_string(),
            total_supply: 1_000_000_000_000,
            mint_authority: None,
            holding: pub_other_tok,
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        pub_other_tok,
        false,
        0,
    )
    .await;
    assert!(!new_d2.reverted, "NewDefinition D2");
    assert_eq!(
        token_holding_balance(&wallet, pub_other_tok, token_prog, def_other).await,
        1_000_000_000_000
    );

    // 5. Register on-chain RecoveryBindings for the two private destinations (priv_empty and
    //    priv_other_tok) by funding them via `wallet.async_destination(...)`, and initialize a
    //    holding of D2 (def_other) on priv_other_tok so it holds a DIFFERENT token.
    for priv_acct in [priv_empty, priv_other_tok] {
        let (_dest_mention, delivery) = wallet
            .async_destination(
                AccountIdentity::PrivateOwned(priv_acct)
                    .select_program_actor_state(NATIVE_TOKEN_PROGRAM_ID),
            )
            .expect("async_destination for private account");
        let fund = send_and_confirm(
            &mut wallet,
            vec![sign(creator, NATIVE_TOKEN_PROGRAM_ID)],
            borsh::to_vec(&native_token::Message::Transfer {
                to: priv_acct,
                amount: 500_000_000,
            })
            .unwrap(),
            &catalog,
            delivery,
            creator,
            false,
            -500_000_000,
        )
        .await;
        assert!(!fund.reverted, "fund & bind {priv_acct}");
    }

    // Receive priv_other_tok's pending native credit so it can pay its own in-proof fee, then
    // initialize a token holding for def_other (D2) on (priv_other_tok, T).
    let pending = wallet
        .owned_pending_messages()
        .await
        .expect("owned_pending_messages");
    let priv_other_credit = pending
        .into_iter()
        .find(|m| m.body.to == Actor::native_balance(priv_other_tok))
        .expect("priv_other_tok pending native credit");
    let (recv_hash, _) = wallet
        .receive_pending_message_with(
            priv_other_credit,
            vec![],
            &catalog,
            None,
            AsyncDelivery::default(),
        )
        .await
        .expect("receive_pending_message priv_other_tok");
    let (recv_tx, recv_block) = wallet.poll_transaction(recv_hash).await.unwrap();
    let b = wallet.get_block(recv_block).await.unwrap().unwrap();
    let pos = b
        .body
        .transactions
        .iter()
        .position(|t| t.hash() == recv_hash)
        .unwrap();
    assert!(!b.body.is_reverted(pos), "priv_other_tok receive credit");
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

    // Initialize holding of def_other (D2) on priv_other_tok.
    wallet.set_dry_run(false);
    wallet.set_allow_revert(false);
    let (init_h_hash, _) = wallet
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
        .expect("priv_other_tok InitializeHolding D2");
    let (init_h_tx, init_h_block) = wallet.poll_transaction(init_h_hash).await.unwrap();
    let b = wallet.get_block(init_h_block).await.unwrap().unwrap();
    let pos = b
        .body
        .transactions
        .iter()
        .position(|t| t.hash() == init_h_hash)
        .unwrap();
    assert!(!b.body.is_reverted(pos), "priv_other_tok init D2 holding");
    if let common::transaction::LeeTransaction::PrivacyPreserving(ptx) = &init_h_tx {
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

    // Verify recovery-binding status of every destination before testing V-06:
    // ordinary public accounts NEVER have a recovery binding; bound private accounts DO.
    assert!(wallet
        .get_recovery_binding(pub_empty)
        .await
        .unwrap()
        .is_none());
    assert!(wallet
        .get_recovery_binding(pub_other_tok)
        .await
        .unwrap()
        .is_none());
    assert!(wallet
        .get_recovery_binding(creator)
        .await
        .unwrap()
        .is_none());
    assert!(wallet
        .get_recovery_binding(priv_empty)
        .await
        .unwrap()
        .is_some());
    assert!(wallet
        .get_recovery_binding(priv_other_tok)
        .await
        .unwrap()
        .is_some());
    println!(
        "SETUP OK: vesting={vesting_prog} token={token_prog} D1={def_vest} D2={def_other} \
         bindings(pub_empty=false, pub_other_tok=false, creator=false, priv_empty=true, priv_other_tok=true)"
    );

    // 6. Create partially-vested schedules (linear from now-600s to now+600s, so ~50% vested and
    //    ~50% unvested) with a separate cancel_authority = cancel_auth:
    //    - s_native:  100_000_000 native LEZ
    //    - s_token_1: 100_000_000 D1
    //    - s_token_2: 100_000_000 D1 (dedicated for the bound-private-holds-D2 loss proof)
    let now = now_ms();
    let start = now - 600_000;
    let end = now + 600_000;
    let as_of = now - 60_000; // guaranteed <= block timestamp; effective_time clamps to last_time
    let total: u128 = 100_000_000;

    let nonce_nat = [0x11u8; 32];
    let nonce_tok1 = [0x22u8; 32];
    let nonce_tok2 = [0x33u8; 32];
    let s_native = schedule_address(&vesting_prog, &creator, &nonce_nat);
    let s_token_1 = schedule_address(&vesting_prog, &creator, &nonce_tok1);
    let s_token_2 = schedule_address(&vesting_prog, &creator, &nonce_tok2);

    // Create native schedule (SDK pattern).
    let create_nat = send_and_confirm(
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
                nonce: nonce_nat,
                beneficiary: bene,
                asset: Asset::Native,
                total,
                kind: ScheduleKind::Linear { start, end },
                cancelable: Some(true),
                transferable: Some(false),
                cancel_authority: Some(cancel_auth),
                milestone_authority: Some(creator),
                sponsor: None,
            }],
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        creator,
        false,
        -(total as i128),
    )
    .await;
    assert!(!create_nat.reverted, "create native schedule");
    assert_eq!(native_balance(&wallet, s_native).await, total);

    // Create both token schedules (SDK pattern, 2-item batch).
    let create_tok = send_and_confirm(
        &mut wallet,
        vec![
            sign(creator, vesting_prog),
            sign(creator, token_prog),
            nosign(cfg_addr, vesting_prog),
            nosign(def_vest, token_prog),
            nosign(s_token_1, vesting_prog),
            nosign(s_token_1, token_prog),
            nosign(s_token_2, vesting_prog),
            nosign(s_token_2, token_prog),
            nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock_id),
        ],
        borsh::to_vec(&Instruction::Create {
            schedules: vec![
                NewSchedule {
                    nonce: nonce_tok1,
                    beneficiary: bene,
                    asset: Asset::Token {
                        program: token_prog,
                        definition: def_vest,
                    },
                    total,
                    kind: ScheduleKind::Linear { start, end },
                    cancelable: Some(true),
                    transferable: Some(false),
                    cancel_authority: Some(cancel_auth),
                    milestone_authority: Some(creator),
                    sponsor: None,
                },
                NewSchedule {
                    nonce: nonce_tok2,
                    beneficiary: bene,
                    asset: Asset::Token {
                        program: token_prog,
                        definition: def_vest,
                    },
                    total,
                    kind: ScheduleKind::Linear { start, end },
                    cancelable: Some(true),
                    transferable: Some(false),
                    cancel_authority: Some(cancel_auth),
                    milestone_authority: Some(creator),
                    sponsor: None,
                },
            ],
        })
        .unwrap(),
        &catalog,
        AsyncDelivery::default(),
        creator,
        false,
        0,
    )
    .await;
    assert!(!create_tok.reverted, "create token schedules");
    assert_eq!(
        token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
        total
    );
    assert_eq!(
        token_holding_balance(&wallet, s_token_2, token_prog, def_vest).await,
        total
    );

    // =========================================================================
    // GROUP 1: Unbound ordinary public destinations (omitting recipient actor)
    // =========================================================================

    // Case 1a: Native ClaimAsOf omitting (pub_empty, native) — unbound public destination.
    {
        let accounts = vec![
            sign(bene, vesting_prog),
            nosign(s_native, vesting_prog),
            nosign(s_native, NATIVE_TOKEN_PROGRAM_ID),
            // Intentionally OMITTED: nosign(pub_empty, NATIVE_TOKEN_PROGRAM_ID)
        ];
        let msg = borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_native,
            to: pub_empty,
            to_private: false,
            as_of,
        })
        .unwrap();
        // Note: `lee::simulate_public_transaction` drops `PublicOutcome` without calling `settle()` /
        // `publish()`, so local wallet dry-run misses `UnboundAsyncDestination` and reports `None`.
        let sim_reason =
            simulate_revert_reason(&mut wallet, accounts.clone(), msg.clone(), &catalog).await;
        assert!(
            sim_reason.is_none(),
            "Case 1a: simulate_public_transaction skips publish(); got {sim_reason:?}"
        );
        let pubs_before = list_clear_publications(&wallet).await.len();
        let out = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            bene,
            true,
            0,
        )
        .await;
        assert!(out.reverted, "Case 1a must revert on chain");
        assert!(out.fee_paid > 0, "Case 1a sender pays fee");
        assert_eq!(out.nonce_after, out.nonce_before + 1);
        let st = schedule_state(&wallet, s_native, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, 0, "Case 1a schedule.claimed unchanged");
        assert_eq!(
            native_balance(&wallet, s_native).await,
            total,
            "Case 1a escrow unchanged"
        );
        assert_eq!(
            native_balance(&wallet, pub_empty).await,
            0,
            "Case 1a destination balance unchanged"
        );
        assert_eq!(
            list_clear_publications(&wallet).await.len(),
            pubs_before,
            "Case 1a published nothing"
        );
        println!(
            "CASE 1a [native ClaimAsOf -> unbound public pub_empty, omitted recipient]: \
             REVERTED in block {} tx {} | sim_revert={sim_reason:?} | claimed={} escrow={} dest={} fee={}",
            out.block,
            out.hash,
            st.claimed,
            native_balance(&wallet, s_native).await,
            native_balance(&wallet, pub_empty).await,
            out.fee_paid
        );
    }

    // Case 1b: Token ClaimAsOf omitting (pub_empty, T) — unbound public destination, no holding.
    {
        let accounts = vec![
            sign(bene, vesting_prog),
            nosign(s_token_1, vesting_prog),
            nosign(s_token_1, token_prog),
            nosign(cfg_addr, vesting_prog),
            // Intentionally OMITTED: nosign(pub_empty, token_prog)
        ];
        let msg = borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_token_1,
            to: pub_empty,
            to_private: false,
            as_of,
        })
        .unwrap();
        let sim_reason =
            simulate_revert_reason(&mut wallet, accounts.clone(), msg.clone(), &catalog).await;
        assert!(
            sim_reason.is_some(),
            "Case 1b: synchronous ReadState to omitted (pub_empty, T) now fails in simulation too"
        );
        let pubs_before = list_clear_publications(&wallet).await.len();
        let out = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            bene,
            true,
            0,
        )
        .await;
        assert!(out.reverted, "Case 1b must revert on chain");
        assert!(out.fee_paid > 0, "Case 1b sender pays fee");
        assert_eq!(out.nonce_after, out.nonce_before + 1);
        let st = schedule_state(&wallet, s_token_1, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, 0, "Case 1b schedule.claimed unchanged");
        assert_eq!(
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            total,
            "Case 1b escrow unchanged"
        );
        assert!(
            token_state(&wallet, pub_empty, token_prog).await.is_none(),
            "Case 1b destination still has no holding"
        );
        assert_eq!(
            list_clear_publications(&wallet).await.len(),
            pubs_before,
            "Case 1b published nothing"
        );
        println!(
            "CASE 1b [token ClaimAsOf -> unbound public pub_empty (no holding), omitted recipient]: \
             REVERTED in block {} tx {} | sim_revert={sim_reason:?} | claimed={} escrow={} dest=None fee={}",
            out.block,
            out.hash,
            st.claimed,
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            out.fee_paid
        );
    }

    // Case 1c: Token ClaimAsOf omitting (pub_other_tok, T) — unbound public dest holding D2.
    {
        let accounts = vec![
            sign(bene, vesting_prog),
            nosign(s_token_1, vesting_prog),
            nosign(s_token_1, token_prog),
            nosign(cfg_addr, vesting_prog),
            // Intentionally OMITTED: nosign(pub_other_tok, token_prog)
        ];
        let msg = borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_token_1,
            to: pub_other_tok,
            to_private: false,
            as_of,
        })
        .unwrap();
        let sim_reason =
            simulate_revert_reason(&mut wallet, accounts.clone(), msg.clone(), &catalog).await;
        assert!(
            sim_reason.is_some(),
            "Case 1c: synchronous ReadState to omitted (pub_other_tok, T) now fails in simulation too"
        );
        let pubs_before = list_clear_publications(&wallet).await.len();
        let out = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            bene,
            true,
            0,
        )
        .await;
        assert!(out.reverted, "Case 1c must revert on chain");
        assert!(out.fee_paid > 0, "Case 1c sender pays fee");
        assert_eq!(out.nonce_after, out.nonce_before + 1);
        let st = schedule_state(&wallet, s_token_1, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, 0, "Case 1c schedule.claimed unchanged");
        assert_eq!(
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            total,
            "Case 1c escrow unchanged"
        );
        assert_eq!(
            token_holding_balance(&wallet, pub_other_tok, token_prog, def_other).await,
            1_000_000_000_000,
            "Case 1c destination still holds D2 unchanged"
        );
        assert_eq!(
            list_clear_publications(&wallet).await.len(),
            pubs_before,
            "Case 1c published nothing"
        );
        println!(
            "CASE 1c [token ClaimAsOf -> unbound public pub_other_tok (holds D2), omitted recipient]: \
             REVERTED in block {} tx {} | sim_revert={sim_reason:?} | claimed={} escrow={} dest_D2=1000000000000 fee={}",
            out.block,
            out.hash,
            st.claimed,
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            out.fee_paid
        );
    }

    // Case 1d (Control): Token ClaimAsOf DECLARING (pub_other_tok, T) — SDK behavior on D2.
    {
        let accounts = vec![
            sign(bene, vesting_prog),
            nosign(s_token_1, vesting_prog),
            nosign(s_token_1, token_prog),
            nosign(cfg_addr, vesting_prog),
            nosign(pub_other_tok, token_prog),
        ];
        let msg = borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_token_1,
            to: pub_other_tok,
            to_private: false,
            as_of,
        })
        .unwrap();
        let reason = simulate_revert_reason(&mut wallet, accounts.clone(), msg.clone(), &catalog)
            .await
            .expect("Case 1d must revert in simulation");
        let out = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            bene,
            true,
            0,
        )
        .await;
        assert!(out.reverted, "Case 1d must revert on chain");
        assert!(out.fee_paid > 0);
        let st = schedule_state(&wallet, s_token_1, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, 0);
        assert_eq!(
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            total
        );
        println!(
            "CASE 1d [CONTROL: token ClaimAsOf -> public pub_other_tok (holds D2), DECLARED recipient]: \
             REVERTED in block {} tx {} | reason={reason:?} | claimed={} escrow={} fee={}",
            out.block, out.hash, st.claimed, total, out.fee_paid
        );
    }

    // Case 1e: Native Cancel by cancel_auth omitting (creator, native) — unbound public creator.
    {
        let creator_bal_before = native_balance(&wallet, creator).await;
        let accounts = vec![
            sign(cancel_auth, vesting_prog),
            nosign(s_native, vesting_prog),
            nosign(s_native, NATIVE_TOKEN_PROGRAM_ID),
            nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock_id),
            // Intentionally OMITTED: nosign(creator, NATIVE_TOKEN_PROGRAM_ID)
        ];
        let msg = borsh::to_vec(&Instruction::Cancel { schedule: s_native }).unwrap();
        let sim_reason =
            simulate_revert_reason(&mut wallet, accounts.clone(), msg.clone(), &catalog).await;
        assert!(
            sim_reason.is_none(),
            "Case 1e: simulate_public_transaction skips publish(); got {sim_reason:?}"
        );
        let pubs_before = list_clear_publications(&wallet).await.len();
        let out = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            cancel_auth,
            true,
            0,
        )
        .await;
        assert!(out.reverted, "Case 1e must revert on chain");
        assert!(out.fee_paid > 0, "Case 1e sender pays fee");
        assert_eq!(out.nonce_after, out.nonce_before + 1);
        let st = schedule_state(&wallet, s_native, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert!(st.cancelled.is_none(), "Case 1e schedule NOT cancelled");
        assert_eq!(
            native_balance(&wallet, s_native).await,
            total,
            "Case 1e escrow unchanged"
        );
        assert_eq!(
            native_balance(&wallet, creator).await,
            creator_bal_before,
            "Case 1e creator balance unchanged"
        );
        assert_eq!(list_clear_publications(&wallet).await.len(), pubs_before);
        println!(
            "CASE 1e [native Cancel -> unbound public creator, omitted recipient]: \
             REVERTED in block {} tx {} | sim_revert={sim_reason:?} | cancelled=None escrow={} creator_delta=0 fee={}",
            out.block,
            out.hash,
            native_balance(&wallet, s_native).await,
            out.fee_paid
        );
    }

    // Case 1f: Token Cancel by cancel_auth omitting (creator, T) — unbound public creator.
    {
        let creator_tok_before =
            token_holding_balance(&wallet, creator, token_prog, def_vest).await;
        let accounts = vec![
            sign(cancel_auth, vesting_prog),
            nosign(s_token_1, vesting_prog),
            nosign(s_token_1, token_prog),
            nosign(cfg_addr, vesting_prog),
            nosign(clock::CLOCK_PROGRAM_ACCOUNT_ID, clock_id),
            // Intentionally OMITTED: nosign(creator, token_prog)
        ];
        let msg = borsh::to_vec(&Instruction::Cancel {
            schedule: s_token_1,
        })
        .unwrap();
        let sim_reason =
            simulate_revert_reason(&mut wallet, accounts.clone(), msg.clone(), &catalog).await;
        assert!(
            sim_reason.is_none(),
            "Case 1f: simulate_public_transaction skips publish(); got {sim_reason:?}"
        );
        let pubs_before = list_clear_publications(&wallet).await.len();
        let out = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            cancel_auth,
            true,
            0,
        )
        .await;
        assert!(out.reverted, "Case 1f must revert on chain");
        assert!(out.fee_paid > 0, "Case 1f sender pays fee");
        assert_eq!(out.nonce_after, out.nonce_before + 1);
        let st = schedule_state(&wallet, s_token_1, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert!(st.cancelled.is_none(), "Case 1f schedule NOT cancelled");
        assert_eq!(
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            total,
            "Case 1f escrow unchanged"
        );
        assert_eq!(
            token_holding_balance(&wallet, creator, token_prog, def_vest).await,
            creator_tok_before,
            "Case 1f creator token balance unchanged"
        );
        assert_eq!(list_clear_publications(&wallet).await.len(), pubs_before);
        println!(
            "CASE 1f [token Cancel -> unbound public creator, omitted recipient]: \
             REVERTED in block {} tx {} | sim_revert={sim_reason:?} | cancelled=None escrow={} creator_tok_delta=0 fee={}",
            out.block,
            out.hash,
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            out.fee_paid
        );
    }

    // =========================================================================
    // GROUP 2: Bound private destinations (HAS RecoveryBinding on chain),
    //          public ClaimAsOf { to_private: false } omitting recipient actor
    // =========================================================================

    // Case 2a: Native ClaimAsOf omitting (priv_empty, native) — bound private destination.
    {
        let st_before = schedule_state(&wallet, s_native, vesting_prog)
            .await
            .schedule
            .unwrap();
        let expected_payout = st_before.claimable_at(as_of);
        assert!(expected_payout > 0, "Case 2a must have claimable amount");
        let accounts = vec![
            sign(bene, vesting_prog),
            nosign(s_native, vesting_prog),
            nosign(s_native, NATIVE_TOKEN_PROGRAM_ID),
            // Intentionally OMITTED: (priv_empty, NATIVE_TOKEN_PROGRAM_ID)
        ];
        let msg = borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_native,
            to: priv_empty,
            to_private: false,
            as_of,
        })
        .unwrap();
        let pubs_before = list_clear_publications(&wallet).await.len();
        let out = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            bene,
            false,
            0,
        )
        .await;
        assert!(
            !out.reverted,
            "Case 2a SUCCEEDS because priv_empty is bound"
        );
        assert!(out.fee_paid > 0);
        let st = schedule_state(&wallet, s_native, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, expected_payout);
        assert_eq!(
            native_balance(&wallet, s_native).await,
            total - expected_payout
        );
        assert_eq!(native_balance(&wallet, priv_empty).await, 0);
        let pubs_after = list_clear_publications(&wallet).await;
        assert_eq!(pubs_after.len(), pubs_before + 1);
        let (pos, body) = pubs_after.last().unwrap();
        assert_eq!(body.to, Actor::native_balance(priv_empty));
        assert_eq!(
            borsh::from_slice::<native_token::Message>(&body.message).unwrap(),
            native_token::Message::Credit(expected_payout)
        );
        println!(
            "CASE 2a [native ClaimAsOf -> bound private priv_empty, omitted recipient]: \
             APPLIED in block {} tx {} | claimed={} escrow={} pub_dest=0 published_pos={pos} \
             Credit({expected_payout}) fee={}",
            out.block,
            out.hash,
            st.claimed,
            native_balance(&wallet, s_native).await,
            out.fee_paid
        );
    }

    // Case 2b: Token ClaimAsOf omitting (priv_empty, T) — bound private dest, NO holding.
    // With the V-06 fix, Vest sends synchronous `ReadState` to `(priv_empty, T)` before mutating
    // `claimed` or debiting escrow, so omitting `(priv_empty, T)` now REVERTS cleanly.
    {
        let st_before = schedule_state(&wallet, s_token_1, vesting_prog)
            .await
            .schedule
            .unwrap();
        let expected_payout = st_before.claimable_at(as_of);
        assert!(expected_payout > 0, "Case 2b must have claimable amount");
        let accounts = vec![
            sign(bene, vesting_prog),
            nosign(s_token_1, vesting_prog),
            nosign(s_token_1, token_prog),
            nosign(cfg_addr, vesting_prog),
            // Intentionally OMITTED: (priv_empty, token_prog)
        ];
        let msg = borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_token_1,
            to: priv_empty,
            to_private: false,
            as_of,
        })
        .unwrap();
        let sim_reason =
            simulate_revert_reason(&mut wallet, accounts.clone(), msg.clone(), &catalog).await;
        assert!(
            sim_reason.is_some(),
            "Case 2b: synchronous ReadState to omitted (priv_empty, T) must fail in simulation"
        );
        let pubs_before = list_clear_publications(&wallet).await.len();
        let out = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            bene,
            true,
            0,
        )
        .await;
        assert!(
            out.reverted,
            "Case 2b must REVERT on chain because synchronous ReadState requires (priv_empty, T)"
        );
        assert!(out.fee_paid > 0);
        assert_eq!(out.nonce_after, out.nonce_before + 1);
        let st = schedule_state(&wallet, s_token_1, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, 0, "Case 2b schedule.claimed unchanged");
        assert_eq!(
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            total,
            "Case 2b escrow unchanged"
        );
        assert_eq!(
            list_clear_publications(&wallet).await.len(),
            pubs_before,
            "Case 2b published nothing"
        );
        println!(
            "CASE 2b [token ClaimAsOf -> bound private priv_empty (no holding), omitted recipient]: \
             REVERTED in block {} tx {} | sim_revert={sim_reason:?} | claimed={} escrow={} pubs_delta=0 fee={}",
            out.block,
            out.hash,
            st.claimed,
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            out.fee_paid
        );
    }

    // Case 2c: Token ClaimAsOf omitting (priv_other_tok, T) — bound private dest HOLDING D2!
    // With the V-06 fix, synchronous `ReadState` to `(priv_other_tok, T)` fails before `claimed`
    // changes or escrow is debited: the tx REVERTS with claimed=0, escrow=total, and 0 publications.
    {
        let st_before = schedule_state(&wallet, s_token_2, vesting_prog)
            .await
            .schedule
            .unwrap();
        let expected_payout = st_before.claimable_at(as_of);
        assert!(expected_payout > 0, "Case 2c must have claimable amount");
        let accounts = vec![
            sign(bene, vesting_prog),
            nosign(s_token_2, vesting_prog),
            nosign(s_token_2, token_prog),
            nosign(cfg_addr, vesting_prog),
            // Intentionally OMITTED: (priv_other_tok, token_prog)
        ];
        let msg = borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_token_2,
            to: priv_other_tok,
            to_private: false,
            as_of,
        })
        .unwrap();
        let sim_reason =
            simulate_revert_reason(&mut wallet, accounts.clone(), msg.clone(), &catalog).await;
        assert!(
            sim_reason.is_some(),
            "Case 2c: synchronous ReadState to omitted (priv_other_tok, T) must fail in simulation"
        );
        let pubs_before = list_clear_publications(&wallet).await.len();
        let out = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            bene,
            true,
            0,
        )
        .await;
        assert!(
            out.reverted,
            "Case 2c must REVERT on chain (V-06 case 2 closed)"
        );
        assert!(out.fee_paid > 0);
        assert_eq!(out.nonce_after, out.nonce_before + 1);
        let st = schedule_state(&wallet, s_token_2, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, 0, "Case 2c schedule.claimed unchanged");
        assert_eq!(
            token_holding_balance(&wallet, s_token_2, token_prog, def_vest).await,
            total,
            "Case 2c escrow unchanged"
        );
        assert_eq!(
            list_clear_publications(&wallet).await.len(),
            pubs_before,
            "Case 2c published nothing"
        );
        println!(
            "CASE 2c [token ClaimAsOf -> bound private priv_other_tok (holds D2), omitted recipient]: \
             REVERTED in block {} tx {} | sim_revert={sim_reason:?} | claimed={} escrow={} pubs_delta=0 fee={}",
            out.block,
            out.hash,
            st.claimed,
            token_holding_balance(&wallet, s_token_2, token_prog, def_vest).await,
            out.fee_paid
        );
    }

    // =========================================================================
    // GROUP 3 (Positive control): Ordinary public token ClaimAsOf with declared
    //          recipient holding D1 — verifies ReadState -> StateReply -> Transfer
    //          succeeds end-to-end against the deployed token ELF.
    // =========================================================================
    {
        let init_bene = send_and_confirm(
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
            0,
        )
        .await;
        assert!(!init_bene.reverted, "InitializeHolding D1 on bene");
        assert_eq!(
            token_holding_balance(&wallet, bene, token_prog, def_vest).await,
            0
        );

        let st_before = schedule_state(&wallet, s_token_1, vesting_prog)
            .await
            .schedule
            .unwrap();
        let expected_payout = st_before.claimable_at(as_of);
        assert!(expected_payout > 0, "Case 3 must have claimable amount");
        let accounts = vec![
            sign(bene, vesting_prog),
            nosign(s_token_1, vesting_prog),
            nosign(s_token_1, token_prog),
            nosign(cfg_addr, vesting_prog),
            nosign(bene, token_prog),
        ];
        let msg = borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s_token_1,
            to: bene,
            to_private: false,
            as_of,
        })
        .unwrap();
        let out = send_and_confirm(
            &mut wallet,
            accounts,
            msg,
            &catalog,
            AsyncDelivery::default(),
            bene,
            false,
            0,
        )
        .await;
        assert!(
            !out.reverted,
            "Case 3 ordinary public token claim must succeed"
        );
        assert!(out.fee_paid > 0);
        let st = schedule_state(&wallet, s_token_1, vesting_prog)
            .await
            .schedule
            .unwrap();
        assert_eq!(st.claimed, expected_payout, "Case 3 claimed updated");
        assert_eq!(
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            total - expected_payout,
            "Case 3 escrow debited"
        );
        assert_eq!(
            token_holding_balance(&wallet, bene, token_prog, def_vest).await,
            expected_payout,
            "Case 3 recipient credited"
        );
        println!(
            "CASE 3 [CONTROL: token ClaimAsOf -> public bene (holds D1), DECLARED recipient]: \
             APPLIED in block {} tx {} | claimed={} escrow={} dest_D1={} fee={}",
            out.block,
            out.hash,
            st.claimed,
            token_holding_balance(&wallet, s_token_1, token_prog, def_vest).await,
            token_holding_balance(&wallet, bene, token_prog, def_vest).await,
            out.fee_paid
        );
    }

    handle.shutdown().await;
}
