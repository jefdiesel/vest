//! Unit tests for launchpad allocation table parsing, validation, batch splitting and totals.

use std::collections::BTreeMap;
use std::path::Path;
use vesting_core::{
    AccountId, Amount, Event, Schedule, ScheduleKind, Timestamp, VestingError, MAX_BATCH,
};
use vesting_sdk::{
    parse_allocations, parse_allocations_csv, parse_allocations_json, parse_public_address,
    plan_allocations, AllocationConfig, AllocationError, Backend, BackendError, Client, FeePayer,
    ScheduleId, SponsorConfig, TableFormat, ESTIMATED_FEE_NATIVE_LINEAR,
    ESTIMATED_FEE_NATIVE_MILESTONE, ESTIMATED_FEE_TOKEN, ESTIMATED_FEE_TOKEN_SPONSORED,
    MEASURED_BATCH_LIMIT,
};

#[derive(Default)]
struct BatchMemoryBackend {
    now: Timestamp,
    next_id: ScheduleId,
    schedules: BTreeMap<ScheduleId, Schedule>,
    events: Vec<Event>,
    batch_sizes_sent: Vec<usize>,
}

impl Backend for BatchMemoryBackend {
    fn now(&self) -> Timestamp {
        self.now
    }

    fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
        self.schedules
            .get(&id)
            .cloned()
            .ok_or(BackendError::NotFound(id))
    }

    fn store(&mut self, id: ScheduleId, schedule: &Schedule) -> Result<(), BackendError> {
        self.schedules.insert(id, schedule.clone());
        Ok(())
    }

    fn next_id(&mut self) -> ScheduleId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn list(&self) -> Vec<(ScheduleId, Schedule)> {
        self.schedules
            .iter()
            .map(|(id, s)| (*id, s.clone()))
            .collect()
    }

    fn submit(&mut self, event: &Event) -> Result<(), BackendError> {
        self.events.push(event.clone());
        Ok(())
    }

    fn submit_batch(
        &mut self,
        items: &[(ScheduleId, Schedule, Event)],
    ) -> Result<(), BackendError> {
        self.batch_sizes_sent.push(items.len());
        for (id, state, event) in items {
            self.store(*id, state)?;
            self.submit(event)?;
        }
        Ok(())
    }
}

const CREATOR: AccountId = [0x01; 32];
const ALICE: AccountId = [0x02; 32];
const BOB: AccountId = [0x03; 32];
const CAROL: AccountId = [0x04; 32];
const DAO: AccountId = [0x05; 32];
const TOKEN: AccountId = [0xAA; 32];
const NATIVE: AccountId = [0x00; 32];

fn pub_b58(id: &AccountId) -> String {
    format!("Public/{}", bs58::encode(id).into_string())
}

fn priv_b58(id: &AccountId) -> String {
    format!("Private/{}", bs58::encode(id).into_string())
}

fn mock_resolve(raw: &str) -> Result<AccountId, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "alice" | "alice.lez" => Ok(ALICE),
        "bob" | "bob.lez" => Ok(BOB),
        "carol" | "carol.lez" => Ok(CAROL),
        "dao" | "dao.lez" => Ok(DAO),
        _ => parse_public_address(raw),
    }
}

#[test]
fn good_json_table_flat_and_nested_kinds_with_lns_and_public_addresses() {
    let json = format!(
        r#"{{
            "allocations": [
                {{
                    "recipient": "{bob_pub}",
                    "amount": "1000000",
                    "kind": "linear",
                    "start": 1000,
                    "end": 11000,
                    "cancelable": false
                }},
                {{
                    "recipient": "alice.lez",
                    "amount": 2500000,
                    "kind": "cliff",
                    "start": 1000,
                    "cliff": 6000,
                    "end": 21000,
                    "transferable": true,
                    "cancel_authority": "dao.lez"
                }},
                {{
                    "beneficiary": "{carol_hex}",
                    "total": "500000",
                    "kind": {{"type": "milestone", "tranches": ["200000", 300000]}},
                    "milestone_authority": "{dao_pub}"
                }}
            ]
        }}"#,
        bob_pub = pub_b58(&BOB),
        carol_hex = hex::encode(CAROL),
        dao_pub = pub_b58(&DAO),
    );

    assert_eq!(TableFormat::detect(&json), TableFormat::Json);
    let rows = parse_allocations_json(&json).unwrap();
    assert_eq!(rows.len(), 3);

    let mut config = AllocationConfig::new(CREATOR, TOKEN);
    config.sponsor = SponsorConfig {
        deposit: 12_000_000,
        per_claim: 6_000_000,
    };
    let plan = plan_allocations(&rows, &config, mock_resolve).unwrap();

    assert_eq!(plan.summary.total_rows, 3);
    assert_eq!(plan.summary.batch_count, 1);
    assert_eq!(plan.summary.total_escrow, 4_000_000);
    assert_eq!(plan.summary.total_sponsor_float, 36_000_000);
    assert!(!plan.summary.is_native);
    assert!(!plan.summary.needs_raised_gas_limit);

    let params = &plan.batches[0].params;
    assert_eq!(params[0].beneficiary, BOB);
    assert_eq!(params[0].cancelable, Some(false));
    assert_eq!(
        params[0].kind,
        ScheduleKind::Linear {
            start: 1000,
            end: 11000
        }
    );
    assert_eq!(params[1].beneficiary, ALICE);
    assert_eq!(params[1].transferable, Some(true));
    assert_eq!(params[1].cancel_authority, Some(DAO));
    assert_eq!(
        params[1].kind,
        ScheduleKind::CliffLinear {
            start: 1000,
            cliff: 6000,
            end: 21000
        }
    );
    assert_eq!(params[2].beneficiary, CAROL);
    assert_eq!(params[2].milestone_authority, Some(DAO));
    assert_eq!(
        params[2].kind,
        ScheduleKind::Milestone {
            tranches: vec![200_000, 300_000]
        }
    );

    let mut client = Client::new(BatchMemoryBackend {
        now: 1000,
        ..Default::default()
    });
    let allocated = plan.execute(&mut client).unwrap();
    assert_eq!(allocated.len(), 3);
    assert_eq!(allocated[0].row, 1);
    assert_eq!(allocated[0].schedule_id, 0);
    assert_eq!(allocated[1].row, 2);
    assert_eq!(allocated[1].schedule_id, 1);
    assert_eq!(allocated[2].row, 3);
    assert_eq!(allocated[2].schedule_id, 2);
    assert_eq!(client.backend().batch_sizes_sent, vec![3]);
    assert_eq!(client.list().len(), 3);
    assert!(!client.show(0).unwrap().cancelable);
    assert!(client.show(1).unwrap().transferable);
    assert_eq!(client.show(1).unwrap().cancel_authority, DAO);
    assert_eq!(client.show(2).unwrap().milestone_authority, DAO);
}

#[test]
fn good_csv_table_parses_all_kinds_quotes_and_defaults() {
    let csv = format!(
        "# Team and investor vesting table\r\n\
         recipient,amount,kind,start,cliff,end,tranches,cancelable,transferable,cancel_authority,milestone_authority\r\n\
         {bob_pub},1000000,linear,1000,,11000,,false,false,,\r\n\
         \r\n\
         alice.lez,2000000,cliff-linear,1000,5000,21000,,,true,dao.lez,\r\n\
         {carol_pub},500000,milestone,,,,\"200000,300000\",,, ,{dao_pub}\r\n\
         {alice_hex},100000,milestone,,,,40000;60000,,,,\r\n",
        bob_pub = pub_b58(&BOB),
        carol_pub = pub_b58(&CAROL),
        dao_pub = pub_b58(&DAO),
        alice_hex = hex::encode(ALICE),
    );

    assert_eq!(
        TableFormat::from_path(Path::new("team.csv")),
        Some(TableFormat::Csv)
    );
    assert_eq!(
        TableFormat::from_path(Path::new("team.JSON")),
        Some(TableFormat::Json)
    );
    assert_eq!(TableFormat::detect(&csv), TableFormat::Csv);

    let rows = parse_allocations(&csv, TableFormat::Csv).unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].row, 1);
    assert_eq!(rows[1].row, 2);
    assert_eq!(rows[2].row, 3);
    assert_eq!(rows[3].row, 4);

    let config = AllocationConfig::new(CREATOR, TOKEN);
    let plan = plan_allocations(&rows, &config, mock_resolve).unwrap();
    assert_eq!(plan.summary.total_rows, 4);
    assert_eq!(plan.summary.total_escrow, 3_600_000);
    assert_eq!(plan.summary.total_sponsor_float, 0);
    assert_eq!(
        plan.batches[0].params[2].kind,
        ScheduleKind::Milestone {
            tranches: vec![200_000, 300_000]
        }
    );
    assert_eq!(
        plan.batches[0].params[3].kind,
        ScheduleKind::Milestone {
            tranches: vec![40_000, 60_000]
        }
    );
    assert_eq!(plan.batches[0].params[3].cancelable, None);
    assert_eq!(plan.batches[0].params[3].transferable, None);
}

#[test]
fn each_bad_row_is_refused_with_its_row_number_by_core_and_role_checks() {
    let too_many_tranches: Vec<u128> = vec![10; 33];
    let too_many_str = too_many_tranches
        .iter()
        .map(u128::to_string)
        .collect::<Vec<_>>()
        .join(";");

    let csv = format!(
        "recipient,amount,kind,start,cliff,end,tranches,cancel_authority,milestone_authority\n\
         alice.lez,1000,linear,0,,1000,,,\n\
         alice.lez,0,linear,0,,1000,,,\n\
         alice.lez,1000,linear,1000,,1000,,,\n\
         alice.lez,1000,cliff,0,1000,1000,,,\n\
         alice.lez,1000,milestone,,,,\"\",,\n\
         alice.lez,1000,milestone,,,,1000;0,,\n\
         alice.lez,1000,milestone,,,,400;500,,\n\
         alice.lez,330,milestone,,,,{too_many},,\n\
         {priv_bob},1000,linear,0,,1000,,,\n\
         unknown.lez,1000,linear,0,,1000,,,\n\
         alice.lez,1000,milestone,,,,1000,,{priv_dao}\n",
        too_many = too_many_str,
        priv_bob = priv_b58(&BOB),
        priv_dao = priv_b58(&DAO),
    );

    let rows = parse_allocations_csv(&csv).unwrap();
    assert_eq!(rows.len(), 11);

    let config = AllocationConfig::new(CREATOR, TOKEN);
    let err = plan_allocations(&rows, &config, mock_resolve).unwrap_err();
    let rendered = err.to_string();
    let AllocationError::InvalidRows(row_errors) = err else {
        panic!("expected InvalidRows, got {err:?}");
    };

    let bad_row_nums: Vec<usize> = row_errors.iter().map(|e| e.row).collect();
    assert_eq!(bad_row_nums, vec![2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);

    assert_eq!(row_errors[0].core_error, Some(VestingError::ZeroTotal));
    assert_eq!(row_errors[1].core_error, Some(VestingError::InvalidTimes));
    assert_eq!(row_errors[2].core_error, Some(VestingError::InvalidTimes));
    assert_eq!(row_errors[3].core_error, Some(VestingError::EmptyTranches));
    assert_eq!(
        row_errors[4].core_error,
        Some(VestingError::ZeroTranche { index: 1 })
    );
    assert_eq!(
        row_errors[5].core_error,
        Some(VestingError::TrancheSumMismatch {
            expected: 1000,
            got: 900,
        })
    );
    assert_eq!(
        row_errors[6].core_error,
        Some(VestingError::TooManyTranches)
    );
    assert!(row_errors[7].message.contains("private account"));
    assert!(row_errors[8].message.contains("unknown.lez"));
    assert!(row_errors[9].message.contains("private account"));

    assert!(rendered.contains("row 2:"));
    assert!(rendered.contains("(code 1)"));
    assert!(rendered.contains("row 7:"));
    assert!(rendered.contains("(code 6)"));
    assert!(rendered.contains("row 9:"));
    assert!(rendered.contains("row 11:"));
}

#[test]
fn parse_errors_in_csv_and_json_report_each_bad_row_number() {
    let bad_csv = "\
recipient,amount,kind,start,cliff,end,tranches,cancelable
alice.lez,1000,linear,0,,1000,,true
alice.lez,notanumber,linear,0,,1000,,
alice.lez,1000,weekly,0,,1000,,
alice.lez,1000,cliff,0,,1000,,
alice.lez,1000,milestone,,,,\"400;600,
alice.lez,1000,linear,0,,1000,,maybe
";
    let err = parse_allocations_csv(bad_csv).unwrap_err();
    let AllocationError::InvalidRows(csv_errs) = err else {
        panic!("expected InvalidRows, got {err:?}");
    };
    let nums: Vec<usize> = csv_errs.iter().map(|e| e.row).collect();
    assert_eq!(nums, vec![2, 3, 4, 5, 6]);

    let bad_json = r#"[
        {"recipient": "alice.lez", "amount": "1000", "kind": "linear", "start": 0, "end": 1000},
        42,
        {"recipient": "alice.lez", "amount": -5, "kind": "linear", "start": 0, "end": 1000},
        {"recipient": "alice.lez", "amount": "1000", "kind": "linear", "start": 0}
    ]"#;
    let err = parse_allocations_json(bad_json).unwrap_err();
    let AllocationError::InvalidRows(json_errs) = err else {
        panic!("expected InvalidRows, got {err:?}");
    };
    let nums: Vec<usize> = json_errs.iter().map(|e| e.row).collect();
    assert_eq!(nums, vec![2, 3, 4]);
}

#[test]
fn splitting_at_the_measured_limit_preserves_order_and_executes_batches() {
    let make_csv = |count: usize| -> String {
        let mut out = String::from("recipient,amount,kind,start,end\n");
        for i in 1..=count {
            out.push_str(&format!("{},{},linear,0,10000\n", pub_b58(&ALICE), i * 100));
        }
        out
    };

    let config = AllocationConfig::new(CREATOR, TOKEN);
    assert_eq!(config.batch_size, MEASURED_BATCH_LIMIT);
    assert_eq!(MEASURED_BATCH_LIMIT, 64);

    // Exactly 64 rows fits in one batch.
    let rows_64 = parse_allocations_csv(&make_csv(64)).unwrap();
    let plan_64 = plan_allocations(&rows_64, &config, parse_public_address).unwrap();
    assert_eq!(plan_64.summary.batch_count, 1);
    assert_eq!(plan_64.batches[0].params.len(), 64);
    assert!(plan_64.summary.needs_raised_gas_limit);

    // 65 rows splits into 64 + 1.
    let rows_65 = parse_allocations_csv(&make_csv(65)).unwrap();
    let plan_65 = plan_allocations(&rows_65, &config, parse_public_address).unwrap();
    assert_eq!(plan_65.summary.batch_count, 2);
    assert_eq!(plan_65.batches[0].params.len(), 64);
    assert_eq!(plan_65.batches[1].params.len(), 1);
    assert_eq!(plan_65.batches[1].rows, vec![65]);

    // 130 rows splits into 64 + 64 + 2 and executes in 3 sequential batches.
    let rows_130 = parse_allocations_csv(&make_csv(130)).unwrap();
    let plan_130 = plan_allocations(&rows_130, &config, parse_public_address).unwrap();
    assert_eq!(plan_130.summary.batch_count, 3);
    assert_eq!(
        plan_130
            .batch_params()
            .iter()
            .map(Vec::len)
            .collect::<Vec<_>>(),
        vec![64, 64, 2]
    );
    let expected_escrow: Amount = (1..=130u128).map(|i| i * 100).sum();
    assert_eq!(plan_130.summary.total_escrow, expected_escrow);

    let mut client = Client::new(BatchMemoryBackend::default());
    let allocated = plan_130.execute(&mut client).unwrap();
    assert_eq!(allocated.len(), 130);
    assert_eq!(client.backend().batch_sizes_sent, vec![64, 64, 2]);
    assert_eq!(allocated[0].row, 1);
    assert_eq!(allocated[0].batch_index, 0);
    assert_eq!(allocated[0].schedule_id, 0);
    assert_eq!(allocated[64].row, 65);
    assert_eq!(allocated[64].batch_index, 1);
    assert_eq!(allocated[64].schedule_id, 64);
    assert_eq!(allocated[129].row, 130);
    assert_eq!(allocated[129].batch_index, 2);
    assert_eq!(allocated[129].schedule_id, 129);
}

#[test]
fn totals_escrow_sponsor_float_fees_and_config_validation() {
    let csv = format!(
        "recipient,amount,kind,start,end,tranches\n\
         {a},1000,linear,0,1000,\n\
         {b},2500,milestone,,,1000;1500\n\
         {c},500,linear,100,2000,\n",
        a = pub_b58(&ALICE),
        b = pub_b58(&BOB),
        c = pub_b58(&CAROL),
    );
    let rows = parse_allocations_csv(&csv).unwrap();

    // Token unsponsored: fee = 3 * ESTIMATED_FEE_TOKEN, sponsor float = 0.
    let token_cfg = AllocationConfig::new(CREATOR, TOKEN);
    let plan = plan_allocations(&rows, &token_cfg, parse_public_address).unwrap();
    assert_eq!(plan.summary.total_escrow, 4_000);
    assert_eq!(plan.summary.total_sponsor_float, 0);
    let expected_fee = 3 * ESTIMATED_FEE_TOKEN;
    let total_fee = &plan.summary.total_estimated_fee;
    assert_eq!(total_fee.fee, expected_fee);
    assert_eq!(total_fee.reserve, expected_fee + expected_fee / 4);
    assert_eq!(total_fee.payer, FeePayer::Caller);
    assert_eq!(total_fee.needed(), total_fee.reserve);

    // Token sponsored split across 2 batches (batch_size = 2).
    let sponsored_cfg = AllocationConfig {
        creator: CREATOR,
        token: TOKEN,
        sponsor: SponsorConfig {
            deposit: 12_000_000,
            per_claim: 6_000_000,
        },
        batch_size: 2,
    };
    let plan = plan_allocations(&rows, &sponsored_cfg, parse_public_address).unwrap();
    assert_eq!(plan.summary.batch_count, 2);
    assert_eq!(plan.summary.total_escrow, 4_000);
    assert_eq!(plan.summary.total_sponsor_float, 36_000_000);
    assert_eq!(plan.batches[0].escrow, 3_500);
    assert_eq!(plan.batches[0].sponsor_float, 24_000_000);
    assert_eq!(plan.batches[1].escrow, 500);
    assert_eq!(plan.batches[1].sponsor_float, 12_000_000);
    assert_eq!(plan.summary.batch_fees.len(), 2);
    assert_eq!(
        plan.summary.batch_fees[0].fee,
        2 * ESTIMATED_FEE_TOKEN_SPONSORED
    );
    assert_eq!(
        plan.summary.batch_fees[1].fee,
        ESTIMATED_FEE_TOKEN_SPONSORED
    );
    assert_eq!(
        plan.summary.total_estimated_fee.fee,
        3 * ESTIMATED_FEE_TOKEN_SPONSORED
    );

    // Native LEZ: 2 linear + 1 milestone.
    let native_cfg = AllocationConfig::new(CREATOR, NATIVE);
    let plan = plan_allocations(&rows, &native_cfg, parse_public_address).unwrap();
    assert!(plan.summary.is_native);
    assert_eq!(
        plan.summary.total_estimated_fee.fee,
        2 * ESTIMATED_FEE_NATIVE_LINEAR + ESTIMATED_FEE_NATIVE_MILESTONE
    );

    // Invalid configs refused up front.
    let mut bad_native_sponsor = AllocationConfig::new(CREATOR, NATIVE);
    bad_native_sponsor.sponsor = SponsorConfig {
        deposit: 10,
        per_claim: 5,
    };
    assert!(matches!(
        plan_allocations(&rows, &bad_native_sponsor, parse_public_address),
        Err(AllocationError::InvalidConfig(_))
    ));

    let mut bad_batch_zero = AllocationConfig::new(CREATOR, TOKEN);
    bad_batch_zero.batch_size = 0;
    assert!(matches!(
        plan_allocations(&rows, &bad_batch_zero, parse_public_address),
        Err(AllocationError::InvalidConfig(_))
    ));

    let mut bad_batch_huge = AllocationConfig::new(CREATOR, TOKEN);
    bad_batch_huge.batch_size = MAX_BATCH + 1;
    assert!(matches!(
        plan_allocations(&rows, &bad_batch_huge, parse_public_address),
        Err(AllocationError::InvalidConfig(_))
    ));

    let mut bad_sponsor_ratio = AllocationConfig::new(CREATOR, TOKEN);
    bad_sponsor_ratio.sponsor = SponsorConfig {
        deposit: 5,
        per_claim: 10,
    };
    assert!(matches!(
        plan_allocations(&rows, &bad_sponsor_ratio, parse_public_address),
        Err(AllocationError::InvalidConfig(_))
    ));

    // Empty tables refused.
    assert_eq!(
        parse_allocations_json("[]"),
        Err(AllocationError::EmptyTable)
    );
    assert_eq!(
        parse_allocations_csv("recipient,amount,kind\n"),
        Err(AllocationError::EmptyTable)
    );
}
