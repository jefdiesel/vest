//! Launchpad allocation tables (RFP-017 milestone 5): parse JSON or CSV allocation tables,
//! resolve recipients and authorities, validate every row with `vesting-core`, split into
//! batches that fit the measured LEZ per-transaction limit, and summarize escrow, sponsor float
//! and estimated creation fees.
//!
//! CSV parsing is implemented directly here (no `csv` crate is in the workspace's `Cargo.lock`);
//! it handles comma-separated rows with optional double-quoted fields and `""` escapes.

use crate::backend::{Backend, FeeEstimate, FeePayer, ScheduleId};
use crate::client::Client;
use crate::error::SdkError;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use vesting_core::{
    create, AccountId, Amount, CreateParams, ScheduleKind, Timestamp, TokenId, VestingError,
    MAX_BATCH,
};

/// Measured per-transaction batch limit on the official LEZ v0.4.1 testnet (`docs/COSTS.md`,
/// `docs/live/testnet-041-20261206.md`): 64 token schedules take 9,684,299 cycles against the
/// 10,000,000-cycle public transaction cap; 64 native schedules take 4,721,478 cycles.
///
/// The program's hard cap is `vesting_core::MAX_BATCH` (140).
pub const MEASURED_BATCH_LIMIT: usize = 64;

/// Measured single-schedule creation fees on the official LEZ v0.4.1 testnet at base fee 8
/// (`docs/COSTS.md`, `docs/live/testnet-041-20261206.md`), in native LEZ smallest units.
pub const ESTIMATED_FEE_NATIVE_LINEAR: Amount = 709_104;
pub const ESTIMATED_FEE_NATIVE_MILESTONE: Amount = 720_864;
pub const ESTIMATED_FEE_TOKEN: Amount = 1_324_600;
pub const ESTIMATED_FEE_TOKEN_SPONSORED: Amount = 1_380_376;

/// Approximate schedule counts that fit within the LEZ wallet's 2,000,000 default gas limit
/// (`docs/COSTS.md`). Larger batches need `--gas-limit 10000000`.
const DEFAULT_GAS_THRESHOLD_NATIVE: usize = 29;
const DEFAULT_GAS_THRESHOLD_TOKEN: usize = 14;

/// Input file format for an allocation table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableFormat {
    Json,
    Csv,
}

impl TableFormat {
    /// Infer format from a file extension (`.json` or `.csv`), if recognized.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "json" => Some(Self::Json),
            "csv" => Some(Self::Csv),
            _ => None,
        }
    }

    /// Detect format from content: leading `[` or `{` selects JSON, otherwise CSV.
    pub fn detect(input: &str) -> Self {
        let trimmed = input.strip_prefix('\u{feff}').unwrap_or(input).trim_start();
        if trimmed.starts_with('[') || trimmed.starts_with('{') {
            Self::Json
        } else {
            Self::Csv
        }
    }
}

/// Fee sponsorship applied to each token schedule in an allocation batch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SponsorConfig {
    /// Native LEZ deposited into each schedule's `(S, native)` float at creation.
    pub deposit: Amount,
    /// Native LEZ drawn to the destination alias on each private token claim.
    pub per_claim: Amount,
}

/// Configuration for validating and planning an allocation table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocationConfig {
    pub creator: AccountId,
    /// `[0u8; 32]` for native LEZ, or the 0.4 token definition account id.
    pub token: TokenId,
    /// Per-schedule fee sponsorship (token schedules only; must be zero for native LEZ).
    pub sponsor: SponsorConfig,
    /// Maximum schedules per transaction. Defaults to [`MEASURED_BATCH_LIMIT`] (64) and cannot
    /// exceed `vesting_core::MAX_BATCH` (140).
    pub batch_size: usize,
}

impl AllocationConfig {
    /// Build a config with default batch size ([`MEASURED_BATCH_LIMIT`]) and no fee sponsor.
    pub fn new(creator: AccountId, token: TokenId) -> Self {
        Self {
            creator,
            token,
            sponsor: SponsorConfig::default(),
            batch_size: MEASURED_BATCH_LIMIT,
        }
    }
}

/// One parsed row from a JSON or CSV allocation table, before account resolution and
/// `vesting-core` validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocationRow {
    /// 1-based data row number in the input table.
    pub row: usize,
    /// Raw recipient text (`Public/…`, base58, 64-hex, or LNS name).
    pub recipient: String,
    pub amount: Amount,
    pub kind: ScheduleKind,
    pub cancelable: Option<bool>,
    pub transferable: Option<bool>,
    pub cancel_authority: Option<String>,
    pub milestone_authority: Option<String>,
}

/// A single invalid row in an allocation table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowError {
    /// 1-based data row number in the input table.
    pub row: usize,
    pub message: String,
    /// Underlying `vesting-core` validation error, when the refusal came from core rules.
    pub core_error: Option<VestingError>,
}

impl fmt::Display for RowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.core_error {
            Some(err) => write!(
                f,
                "row {}: {} (code {})",
                self.row,
                err.message(),
                err.code()
            ),
            None => write!(f, "row {}: {}", self.row, self.message),
        }
    }
}

impl std::error::Error for RowError {}

/// Errors returned while parsing or planning an allocation table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllocationError {
    EmptyTable,
    Parse(String),
    InvalidConfig(String),
    InvalidRows(Vec<RowError>),
    Overflow(String),
}

impl fmt::Display for AllocationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AllocationError::EmptyTable => {
                write!(f, "allocation table contains no rows")
            }
            AllocationError::Parse(message) => {
                write!(f, "could not parse allocation table: {}", message)
            }
            AllocationError::InvalidConfig(message) => {
                write!(f, "invalid allocation configuration: {}", message)
            }
            AllocationError::InvalidRows(rows) => {
                writeln!(f, "allocation table has {} invalid row(s):", rows.len())?;
                for (i, err) in rows.iter().enumerate() {
                    if i + 1 == rows.len() {
                        write!(f, "  {}", err)?;
                    } else {
                        writeln!(f, "  {}", err)?;
                    }
                }
                Ok(())
            }
            AllocationError::Overflow(message) => {
                write!(f, "allocation total overflow: {}", message)
            }
        }
    }
}

impl std::error::Error for AllocationError {}

/// One on-chain batch of validated `CreateParams`, bounded by `config.batch_size`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocationBatch {
    /// 0-based batch index.
    pub batch_index: usize,
    /// 1-based input row numbers corresponding 1-to-1 with `params`.
    pub rows: Vec<usize>,
    /// Original recipient text for each schedule in this batch.
    pub recipients: Vec<String>,
    /// Validated `CreateParams` ready for `Client::create_batch`.
    pub params: Vec<CreateParams>,
    /// Total tokens escrowed by this batch.
    pub escrow: Amount,
    /// Total native LEZ sponsor float deposited by this batch (`sponsor.deposit * params.len()`).
    pub sponsor_float: Amount,
    /// Conservative creation fee estimate for this batch, paid by the creator.
    pub estimated_fee: FeeEstimate,
}

/// Totals and fee estimates across all batches of an allocation plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocationSummary {
    pub total_rows: usize,
    pub batch_count: usize,
    pub batch_size: usize,
    pub is_native: bool,
    pub total_escrow: Amount,
    pub sponsor: SponsorConfig,
    pub total_sponsor_float: Amount,
    /// Sum of estimated creation fees across all batches (paid by `FeePayer::Caller`).
    pub total_estimated_fee: FeeEstimate,
    /// Per-batch estimated creation fees in batch order.
    pub batch_fees: Vec<FeeEstimate>,
    /// True when at least one batch exceeds the LEZ wallet's 2,000,000 default gas limit
    /// (~29 native or ~14 token schedules) and requires `--gas-limit 10000000`.
    pub needs_raised_gas_limit: bool,
}

/// A validated, batch-split allocation plan ready to inspect or execute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocationPlan {
    pub batches: Vec<AllocationBatch>,
    pub summary: AllocationSummary,
}

/// Result of creating one row's vesting schedule via [`AllocationPlan::execute`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocatedRow {
    pub row: usize,
    pub batch_index: usize,
    pub recipient: String,
    pub beneficiary: AccountId,
    pub amount: Amount,
    pub schedule_id: ScheduleId,
}

impl AllocationPlan {
    /// Extract the per-batch `CreateParams` vectors in execution order.
    pub fn batch_params(&self) -> Vec<Vec<CreateParams>> {
        self.batches
            .iter()
            .map(|batch| batch.params.clone())
            .collect()
    }

    /// Submit every batch in order through `client`, returning one [`AllocatedRow`] per input row.
    pub fn execute<B: Backend>(
        &self,
        client: &mut Client<B>,
    ) -> Result<Vec<AllocatedRow>, SdkError> {
        let mut results = Vec::with_capacity(self.summary.total_rows);
        for batch in &self.batches {
            let created = client.create_batch(batch.params.clone())?;
            for (((schedule_id, state, _), &row), recipient) in created
                .into_iter()
                .zip(batch.rows.iter())
                .zip(batch.recipients.iter())
            {
                results.push(AllocatedRow {
                    row,
                    batch_index: batch.batch_index,
                    recipient: recipient.clone(),
                    beneficiary: state.beneficiary,
                    amount: state.total,
                    schedule_id,
                });
            }
        }
        Ok(results)
    }
}

/// Parse a public LEZ address (`64 hex`, raw `base58`, or `Public/<base58>`).
///
/// Refuses `Private/…` addresses (schedule roles must be public) and rejects unresolved LNS names.
/// Callers with LNS enabled should pass an LNS resolver closure to [`plan_allocations`] instead.
pub fn parse_public_address(text: &str) -> Result<AccountId, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("account address cannot be empty".to_string());
    }
    if trimmed.starts_with("Private/") {
        return Err(
            "a private account cannot hold a schedule role (clock-reading operations must be public); use a public address"
                .to_string(),
        );
    }
    let bare = trimmed.strip_prefix("Public/").unwrap_or(trimmed);
    if bare.len() == 64 {
        if let Ok(bytes) = hex::decode(bare) {
            if let Ok(account) = bytes.try_into() {
                return Ok(account);
            }
        }
    }
    if (32..=44).contains(&bare.len()) {
        if let Ok(bytes) = bs58::decode(bare).into_vec() {
            if let Ok(account) = bytes.try_into() {
                return Ok(account);
            }
        }
    }
    Err(format!(
        "'{}' is not a valid public address (expected 64-hex, base58, or Public/<base58>; LNS names require an LNS resolver)",
        trimmed
    ))
}

/// Parse an allocation table in the given [`TableFormat`].
pub fn parse_allocations(
    input: &str,
    format: TableFormat,
) -> Result<Vec<AllocationRow>, AllocationError> {
    match format {
        TableFormat::Json => parse_allocations_json(input),
        TableFormat::Csv => parse_allocations_csv(input),
    }
}

/// Parse a JSON allocation table.
///
/// Accepts either a top-level JSON array of row objects or an object containing an
/// `"allocations"` (or `"rows"` / `"schedules"`) array.
///
/// Each row accepts:
/// - `recipient` (alias `beneficiary`): `Public/…`, base58, 64-hex, or LNS name
/// - `amount` (alias `total`): integer or decimal string
/// - `kind`: either a string (`"linear"`, `"cliff"`, `"cliff-linear"`, `"milestone"`) with
///   top-level `start`/`cliff`/`end`/`tranches`, or an object (`{"type": "linear", ...}`)
/// - optional `cancelable`, `transferable`, `cancel_authority`, `milestone_authority`
pub fn parse_allocations_json(input: &str) -> Result<Vec<AllocationRow>, AllocationError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let root: Value = serde_json::from_str(input)
        .map_err(|error| AllocationError::Parse(format!("invalid JSON: {}", error)))?;
    let items = match root {
        Value::Array(items) => items,
        Value::Object(mut map) => {
            let found = map
                .remove("allocations")
                .or_else(|| map.remove("rows"))
                .or_else(|| map.remove("schedules"));
            match found {
                Some(Value::Array(items)) => items,
                _ => {
                    return Err(AllocationError::Parse(
                        "expected a JSON array or an object with an 'allocations' array"
                            .to_string(),
                    ));
                }
            }
        }
        _ => {
            return Err(AllocationError::Parse(
                "expected a JSON array or an object with an 'allocations' array".to_string(),
            ));
        }
    };
    if items.is_empty() {
        return Err(AllocationError::EmptyTable);
    }

    let mut rows = Vec::with_capacity(items.len());
    let mut errors = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        let row_num = index + 1;
        match parse_json_row(row_num, &item) {
            Ok(row) => rows.push(row),
            Err(message) => errors.push(RowError {
                row: row_num,
                message,
                core_error: None,
            }),
        }
    }
    if !errors.is_empty() {
        return Err(AllocationError::InvalidRows(errors));
    }
    Ok(rows)
}

fn parse_json_row(row_num: usize, value: &Value) -> Result<AllocationRow, String> {
    let map = value
        .as_object()
        .ok_or_else(|| "expected a JSON object".to_string())?;
    let recipient = json_required_string(map, "recipient", Some("beneficiary"))?;
    let amount = json_required_amount(map, "amount", Some("total"))?;
    let kind = parse_json_kind(map)?;
    let cancelable = json_optional_bool(map, "cancelable")?;
    let transferable = json_optional_bool(map, "transferable")?;
    let cancel_authority = json_optional_string(map, "cancel_authority")?;
    let milestone_authority = json_optional_string(map, "milestone_authority")?;
    Ok(AllocationRow {
        row: row_num,
        recipient,
        amount,
        kind,
        cancelable,
        transferable,
        cancel_authority,
        milestone_authority,
    })
}

fn json_required_string(
    map: &Map<String, Value>,
    primary: &str,
    alias: Option<&str>,
) -> Result<String, String> {
    let value = map
        .get(primary)
        .or_else(|| alias.and_then(|key| map.get(key)))
        .ok_or_else(|| format!("missing required field '{}'", primary))?;
    let text = value
        .as_str()
        .ok_or_else(|| format!("'{}' must be a string", primary))?
        .trim();
    if text.is_empty() {
        return Err(format!("'{}' cannot be empty", primary));
    }
    Ok(text.to_string())
}

fn json_optional_string(map: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        Some(_) => Err(format!("'{}' must be a string", key)),
    }
}

fn json_optional_bool(map: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("'{}' must be a boolean", key)),
    }
}

fn json_value_to_amount(value: &Value, field: &str) -> Result<Amount, String> {
    match value {
        Value::String(text) => parse_amount_str(text, field),
        Value::Number(num) => num
            .as_u64()
            .map(u128::from)
            .ok_or_else(|| format!("{}: expected a non-negative integer or string", field)),
        _ => Err(format!(
            "{}: expected a non-negative integer or string",
            field
        )),
    }
}

fn json_required_amount(
    map: &Map<String, Value>,
    primary: &str,
    alias: Option<&str>,
) -> Result<Amount, String> {
    let value = map
        .get(primary)
        .or_else(|| alias.and_then(|key| map.get(key)))
        .ok_or_else(|| format!("missing required field '{}'", primary))?;
    json_value_to_amount(value, primary)
}

fn json_required_u64(map: &Map<String, Value>, key: &str) -> Result<Timestamp, String> {
    let value = map
        .get(key)
        .ok_or_else(|| format!("missing required field '{}'", key))?;
    match value {
        Value::Number(num) => num
            .as_u64()
            .ok_or_else(|| format!("'{}' must be a non-negative integer timestamp", key)),
        Value::String(text) => parse_timestamp_str(text, key),
        _ => Err(format!(
            "'{}' must be a non-negative integer timestamp",
            key
        )),
    }
}

fn json_has_non_null(map: &Map<String, Value>, key: &str) -> bool {
    matches!(map.get(key), Some(value) if !value.is_null())
}

fn parse_json_tranches(value: &Value) -> Result<Vec<Amount>, String> {
    match value {
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, item)| json_value_to_amount(item, &format!("tranches[{}]", i)))
            .collect(),
        Value::String(text) => parse_tranches_str(text),
        _ => Err("'tranches' must be an array of amounts or a delimited string".to_string()),
    }
}

fn parse_json_kind(map: &Map<String, Value>) -> Result<ScheduleKind, String> {
    let kind_val = map
        .get("kind")
        .ok_or_else(|| "missing required field 'kind'".to_string())?;
    match kind_val {
        Value::String(kind_str) => parse_kind_from_map(kind_str, map, false),
        Value::Object(kind_map) => {
            let kind_str = kind_map
                .get("type")
                .and_then(Value::as_str)
                .ok_or_else(|| "kind object is missing string field 'type'".to_string())?;
            parse_kind_from_map(kind_str, kind_map, true)
        }
        _ => Err("'kind' must be a string or an object".to_string()),
    }
}

fn parse_kind_from_map(
    raw_kind: &str,
    map: &Map<String, Value>,
    nested: bool,
) -> Result<ScheduleKind, String> {
    match normalize_kind_name(raw_kind) {
        Some(KindName::Linear) => {
            if json_has_non_null(map, "cliff") {
                return Err("'cliff' is not valid for a linear schedule".to_string());
            }
            if json_has_non_null(map, "tranches") {
                return Err("'tranches' is not valid for a linear schedule".to_string());
            }
            let start = json_required_u64(map, "start")?;
            let end = json_required_u64(map, "end")?;
            Ok(ScheduleKind::Linear { start, end })
        }
        Some(KindName::CliffLinear) => {
            if json_has_non_null(map, "tranches") {
                return Err("'tranches' is not valid for a cliff-linear schedule".to_string());
            }
            let start = json_required_u64(map, "start")?;
            let cliff = json_required_u64(map, "cliff")?;
            let end = json_required_u64(map, "end")?;
            Ok(ScheduleKind::CliffLinear { start, cliff, end })
        }
        Some(KindName::Milestone) => {
            if json_has_non_null(map, "start")
                || json_has_non_null(map, "cliff")
                || json_has_non_null(map, "end")
            {
                return Err(
                    "'start', 'cliff' and 'end' are not valid for a milestone schedule".to_string(),
                );
            }
            let tranches_val = map.get("tranches").ok_or_else(|| {
                if nested {
                    "milestone kind object is missing 'tranches'".to_string()
                } else {
                    "missing required field 'tranches' for milestone schedule".to_string()
                }
            })?;
            let tranches = parse_json_tranches(tranches_val)?;
            Ok(ScheduleKind::Milestone { tranches })
        }
        None => Err(format!(
            "unknown schedule kind '{}' (expected linear, cliff/cliff-linear, or milestone)",
            raw_kind.trim()
        )),
    }
}

/// Parse a CSV allocation table (hand-written parser; no external `csv` crate).
///
/// The first non-blank, non-`#` line is the header. Required columns: `recipient` (or
/// `beneficiary`), `amount` (or `total`), and `kind`. Optional columns: `start`, `cliff`, `end`,
/// `tranches` (separated by `;`, `|`, or `,` inside quotes), `cancelable`, `transferable`,
/// `cancel_authority`, `milestone_authority`.
pub fn parse_allocations_csv(input: &str) -> Result<Vec<AllocationRow>, AllocationError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut lines = input
        .lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .filter(|line| {
            let trimmed = line.trim();
            !trimmed.is_empty() && !trimmed.starts_with('#')
        });

    let Some(header_line) = lines.next() else {
        return Err(AllocationError::EmptyTable);
    };
    let raw_headers = split_csv_line(header_line)
        .map_err(|error| AllocationError::Parse(format!("CSV header: {}", error)))?;
    let mut columns: HashMap<String, usize> = HashMap::new();
    for (index, raw) in raw_headers.iter().enumerate() {
        let key = raw.trim().to_ascii_lowercase().replace('-', "_");
        if key.is_empty() {
            return Err(AllocationError::Parse(format!(
                "CSV header column {} is empty",
                index + 1
            )));
        }
        if columns.insert(key.clone(), index).is_some() {
            return Err(AllocationError::Parse(format!(
                "duplicate CSV header column '{}'",
                key
            )));
        }
    }

    let recipient_col = match (columns.get("recipient"), columns.get("beneficiary")) {
        (Some(_), Some(_)) => {
            return Err(AllocationError::Parse(
                "CSV header has both 'recipient' and 'beneficiary'; use only one".to_string(),
            ));
        }
        (Some(&i), None) | (None, Some(&i)) => i,
        (None, None) => {
            return Err(AllocationError::Parse(
                "CSV header is missing required column 'recipient'".to_string(),
            ));
        }
    };
    let amount_col = match (columns.get("amount"), columns.get("total")) {
        (Some(_), Some(_)) => {
            return Err(AllocationError::Parse(
                "CSV header has both 'amount' and 'total'; use only one".to_string(),
            ));
        }
        (Some(&i), None) | (None, Some(&i)) => i,
        (None, None) => {
            return Err(AllocationError::Parse(
                "CSV header is missing required column 'amount'".to_string(),
            ));
        }
    };
    let Some(&kind_col) = columns.get("kind") else {
        return Err(AllocationError::Parse(
            "CSV header is missing required column 'kind'".to_string(),
        ));
    };

    let col_count = raw_headers.len();
    let start_col = columns.get("start").copied();
    let cliff_col = columns.get("cliff").copied();
    let end_col = columns.get("end").copied();
    let tranches_col = columns.get("tranches").copied();
    let cancelable_col = columns.get("cancelable").copied();
    let transferable_col = columns.get("transferable").copied();
    let cancel_auth_col = columns.get("cancel_authority").copied();
    let milestone_auth_col = columns.get("milestone_authority").copied();

    let mut rows = Vec::new();
    let mut errors = Vec::new();
    for (idx, line) in lines.enumerate() {
        let row_num = idx + 1;
        let fields = match split_csv_line(line) {
            Ok(fields) => fields,
            Err(message) => {
                errors.push(RowError {
                    row: row_num,
                    message,
                    core_error: None,
                });
                continue;
            }
        };
        if fields.len() > col_count {
            errors.push(RowError {
                row: row_num,
                message: format!(
                    "expected at most {} columns, got {}",
                    col_count,
                    fields.len()
                ),
                core_error: None,
            });
            continue;
        }
        let cell = |col: Option<usize>| -> &str {
            col.and_then(|i| fields.get(i))
                .map(String::as_str)
                .unwrap_or("")
                .trim()
        };
        let row_result = (|| -> Result<AllocationRow, String> {
            let recipient = cell(Some(recipient_col));
            if recipient.is_empty() {
                return Err("'recipient' cannot be empty".to_string());
            }
            let amount_text = cell(Some(amount_col));
            if amount_text.is_empty() {
                return Err("'amount' cannot be empty".to_string());
            }
            let amount = parse_amount_str(amount_text, "amount")?;
            let kind_text = cell(Some(kind_col));
            let start_text = cell(start_col);
            let cliff_text = cell(cliff_col);
            let end_text = cell(end_col);
            let tranches_text = cell(tranches_col);

            let kind = match normalize_kind_name(kind_text) {
                Some(KindName::Linear) => {
                    if !cliff_text.is_empty() {
                        return Err("'cliff' is not valid for a linear schedule".to_string());
                    }
                    if !tranches_text.is_empty() {
                        return Err("'tranches' is not valid for a linear schedule".to_string());
                    }
                    if start_text.is_empty() {
                        return Err("missing 'start' for linear schedule".to_string());
                    }
                    if end_text.is_empty() {
                        return Err("missing 'end' for linear schedule".to_string());
                    }
                    ScheduleKind::Linear {
                        start: parse_timestamp_str(start_text, "start")?,
                        end: parse_timestamp_str(end_text, "end")?,
                    }
                }
                Some(KindName::CliffLinear) => {
                    if !tranches_text.is_empty() {
                        return Err(
                            "'tranches' is not valid for a cliff-linear schedule".to_string()
                        );
                    }
                    if start_text.is_empty() {
                        return Err("missing 'start' for cliff-linear schedule".to_string());
                    }
                    if cliff_text.is_empty() {
                        return Err("missing 'cliff' for cliff-linear schedule".to_string());
                    }
                    if end_text.is_empty() {
                        return Err("missing 'end' for cliff-linear schedule".to_string());
                    }
                    ScheduleKind::CliffLinear {
                        start: parse_timestamp_str(start_text, "start")?,
                        cliff: parse_timestamp_str(cliff_text, "cliff")?,
                        end: parse_timestamp_str(end_text, "end")?,
                    }
                }
                Some(KindName::Milestone) => {
                    if !start_text.is_empty() || !cliff_text.is_empty() || !end_text.is_empty() {
                        return Err(
                            "'start', 'cliff' and 'end' are not valid for a milestone schedule"
                                .to_string(),
                        );
                    }
                    ScheduleKind::Milestone {
                        tranches: parse_tranches_str(tranches_text)?,
                    }
                }
                None => {
                    return Err(format!(
                        "unknown schedule kind '{}' (expected linear, cliff/cliff-linear, or milestone)",
                        kind_text
                    ));
                }
            };

            let cancelable = parse_optional_bool_str(cell(cancelable_col), "cancelable")?;
            let transferable = parse_optional_bool_str(cell(transferable_col), "transferable")?;
            let cancel_authority = non_empty_opt(cell(cancel_auth_col));
            let milestone_authority = non_empty_opt(cell(milestone_auth_col));
            Ok(AllocationRow {
                row: row_num,
                recipient: recipient.to_string(),
                amount,
                kind,
                cancelable,
                transferable,
                cancel_authority,
                milestone_authority,
            })
        })();

        match row_result {
            Ok(row) => rows.push(row),
            Err(message) => errors.push(RowError {
                row: row_num,
                message,
                core_error: None,
            }),
        }
    }

    if !errors.is_empty() {
        return Err(AllocationError::InvalidRows(errors));
    }
    if rows.is_empty() {
        return Err(AllocationError::EmptyTable);
    }
    Ok(rows)
}

/// Resolve all account references in `rows`, validate every schedule with `vesting-core`, split
/// into batches of at most `config.batch_size`, and compute escrow, sponsor float and fee totals.
///
/// `resolve` resolves a non-private account string (`Public/…`, base58, 64-hex, or LNS name) to
/// a 32-byte `AccountId`. Pass [`parse_public_address`] when no LNS resolver is needed.
pub fn plan_allocations<F>(
    rows: &[AllocationRow],
    config: &AllocationConfig,
    mut resolve: F,
) -> Result<AllocationPlan, AllocationError>
where
    F: FnMut(&str) -> Result<AccountId, String>,
{
    validate_config(config)?;
    if rows.is_empty() {
        return Err(AllocationError::EmptyTable);
    }

    let mut validated: Vec<(usize, String, CreateParams)> = Vec::with_capacity(rows.len());
    let mut errors: Vec<RowError> = Vec::new();
    let mut total_escrow: Amount = 0;

    for row in rows {
        let beneficiary = match resolve_public_role(&row.recipient, "recipient", &mut resolve) {
            Ok(account) => account,
            Err(message) => {
                errors.push(RowError {
                    row: row.row,
                    message,
                    core_error: None,
                });
                continue;
            }
        };
        let cancel_authority = match &row.cancel_authority {
            Some(raw) => match resolve_public_role(raw, "cancel_authority", &mut resolve) {
                Ok(account) => Some(account),
                Err(message) => {
                    errors.push(RowError {
                        row: row.row,
                        message,
                        core_error: None,
                    });
                    continue;
                }
            },
            None => None,
        };
        let milestone_authority = match &row.milestone_authority {
            Some(raw) => match resolve_public_role(raw, "milestone_authority", &mut resolve) {
                Ok(account) => Some(account),
                Err(message) => {
                    errors.push(RowError {
                        row: row.row,
                        message,
                        core_error: None,
                    });
                    continue;
                }
            },
            None => None,
        };

        let params = CreateParams {
            creator: config.creator,
            beneficiary,
            token: config.token,
            total: row.amount,
            kind: row.kind.clone(),
            cancelable: row.cancelable,
            transferable: row.transferable,
            cancel_authority,
            milestone_authority,
        };

        // Run `vesting-core`'s own creation validator on every row before splitting into batches.
        if let Err(core_err) = create(params.clone(), 0) {
            errors.push(RowError {
                row: row.row,
                message: core_err.message(),
                core_error: Some(core_err),
            });
            continue;
        }

        total_escrow = total_escrow.checked_add(params.total).ok_or_else(|| {
            AllocationError::Overflow("total escrow exceeds u128::MAX".to_string())
        })?;
        validated.push((row.row, row.recipient.clone(), params));
    }

    if !errors.is_empty() {
        return Err(AllocationError::InvalidRows(errors));
    }

    let is_native = config.token == [0u8; 32];
    let sponsored = config.sponsor.deposit > 0;
    let total_sponsor_float = config
        .sponsor
        .deposit
        .checked_mul(validated.len() as u128)
        .ok_or_else(|| {
            AllocationError::Overflow("total sponsor float exceeds u128::MAX".to_string())
        })?;

    let mut batches = Vec::with_capacity(validated.len().div_ceil(config.batch_size));
    let mut batch_fees = Vec::with_capacity(validated.len().div_ceil(config.batch_size));
    let mut total_fee: Amount = 0;
    let mut total_reserve: Amount = 0;

    for (batch_index, chunk) in validated.chunks(config.batch_size).enumerate() {
        let mut batch_rows = Vec::with_capacity(chunk.len());
        let mut batch_recipients = Vec::with_capacity(chunk.len());
        let mut batch_params = Vec::with_capacity(chunk.len());
        let mut batch_escrow: Amount = 0;
        let mut fee: Amount = 0;

        for (row_num, recipient, params) in chunk {
            batch_rows.push(*row_num);
            batch_recipients.push(recipient.clone());
            batch_escrow = batch_escrow
                .checked_add(params.total)
                .ok_or_else(|| AllocationError::Overflow("batch escrow overflow".to_string()))?;
            let per_schedule = estimated_schedule_fee(is_native, sponsored, &params.kind);
            fee = fee
                .checked_add(per_schedule)
                .ok_or_else(|| AllocationError::Overflow("batch fee overflow".to_string()))?;
            batch_params.push(params.clone());
        }

        // Declared gas includes 25% headroom over metered cycles (`docs/COSTS.md`).
        let reserve = fee.saturating_add(fee / 4);
        let estimated_fee = FeeEstimate {
            fee,
            reserve,
            payer: FeePayer::Caller,
            available: None,
            revert_reason: None,
        };
        let sponsor_float = config
            .sponsor
            .deposit
            .checked_mul(chunk.len() as u128)
            .ok_or_else(|| AllocationError::Overflow("batch sponsor float overflow".to_string()))?;

        total_fee = total_fee
            .checked_add(estimated_fee.fee)
            .ok_or_else(|| AllocationError::Overflow("total fee overflow".to_string()))?;
        total_reserve = total_reserve
            .checked_add(estimated_fee.reserve)
            .ok_or_else(|| AllocationError::Overflow("total reserve overflow".to_string()))?;
        batch_fees.push(estimated_fee.clone());

        batches.push(AllocationBatch {
            batch_index,
            rows: batch_rows,
            recipients: batch_recipients,
            params: batch_params,
            escrow: batch_escrow,
            sponsor_float,
            estimated_fee,
        });
    }

    let default_gas_threshold = if is_native {
        DEFAULT_GAS_THRESHOLD_NATIVE
    } else {
        DEFAULT_GAS_THRESHOLD_TOKEN
    };
    let needs_raised_gas_limit = batches
        .iter()
        .any(|batch| batch.params.len() > default_gas_threshold);

    let summary = AllocationSummary {
        total_rows: validated.len(),
        batch_count: batches.len(),
        batch_size: config.batch_size,
        is_native,
        total_escrow,
        sponsor: config.sponsor,
        total_sponsor_float,
        total_estimated_fee: FeeEstimate {
            fee: total_fee,
            reserve: total_reserve,
            payer: FeePayer::Caller,
            available: None,
            revert_reason: None,
        },
        batch_fees,
        needs_raised_gas_limit,
    };

    Ok(AllocationPlan { batches, summary })
}

fn validate_config(config: &AllocationConfig) -> Result<(), AllocationError> {
    if config.batch_size == 0 {
        return Err(AllocationError::InvalidConfig(
            "batch_size must be at least 1".to_string(),
        ));
    }
    if config.batch_size > MAX_BATCH {
        return Err(AllocationError::InvalidConfig(format!(
            "batch_size {} exceeds the program maximum {}",
            config.batch_size, MAX_BATCH
        )));
    }
    let is_native = config.token == [0u8; 32];
    let has_sponsor = config.sponsor.deposit > 0 || config.sponsor.per_claim > 0;
    if is_native && has_sponsor {
        return Err(AllocationError::InvalidConfig(
            "a fee sponsor is for token schedules, not native LEZ".to_string(),
        ));
    }
    if config.sponsor.per_claim > 0 && config.sponsor.deposit == 0 {
        return Err(AllocationError::InvalidConfig(
            "sponsor_per_claim requires a positive sponsor_deposit".to_string(),
        ));
    }
    if config.sponsor.deposit > 0 && config.sponsor.per_claim == 0 {
        return Err(AllocationError::InvalidConfig(
            "sponsor_deposit requires a positive sponsor_per_claim".to_string(),
        ));
    }
    if config.sponsor.per_claim > config.sponsor.deposit {
        return Err(AllocationError::InvalidConfig(
            "sponsor_per_claim cannot exceed sponsor_deposit".to_string(),
        ));
    }
    Ok(())
}

fn resolve_public_role<F>(raw: &str, field: &str, resolve: &mut F) -> Result<AccountId, String>
where
    F: FnMut(&str) -> Result<AccountId, String>,
{
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{}: account cannot be empty", field));
    }
    if trimmed.starts_with("Private/") {
        return Err(format!(
            "{}: a private account cannot hold a schedule role (clock-reading operations must be public); use a public address",
            field
        ));
    }
    resolve(trimmed).map_err(|error| format!("{}: {}", field, error))
}

fn estimated_schedule_fee(is_native: bool, sponsored: bool, kind: &ScheduleKind) -> Amount {
    if is_native {
        match kind {
            ScheduleKind::Milestone { .. } => ESTIMATED_FEE_NATIVE_MILESTONE,
            ScheduleKind::Linear { .. } | ScheduleKind::CliffLinear { .. } => {
                ESTIMATED_FEE_NATIVE_LINEAR
            }
        }
    } else if sponsored {
        ESTIMATED_FEE_TOKEN_SPONSORED
    } else {
        ESTIMATED_FEE_TOKEN
    }
}

#[derive(Clone, Copy)]
enum KindName {
    Linear,
    CliffLinear,
    Milestone,
}

fn normalize_kind_name(raw: &str) -> Option<KindName> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "linear" => Some(KindName::Linear),
        "cliff" | "cliff-linear" | "cliff_linear" => Some(KindName::CliffLinear),
        "milestone" => Some(KindName::Milestone),
        _ => None,
    }
}

fn parse_amount_str(text: &str, field: &str) -> Result<Amount, String> {
    let trimmed = text.trim();
    trimmed
        .parse::<Amount>()
        .map_err(|error| format!("{}: invalid amount '{}': {}", field, trimmed, error))
}

fn parse_timestamp_str(text: &str, field: &str) -> Result<Timestamp, String> {
    let trimmed = text.trim();
    trimmed
        .parse::<Timestamp>()
        .map_err(|error| format!("{}: invalid timestamp '{}': {}", field, trimmed, error))
}

fn parse_tranches_str(text: &str) -> Result<Vec<Amount>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    trimmed
        .split([';', '|', ','])
        .enumerate()
        .map(|(i, part)| parse_amount_str(part, &format!("tranches[{}]", i)))
        .collect()
}

fn parse_optional_bool_str(text: &str, field: &str) -> Result<Option<bool>, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "" => Ok(None),
        "true" | "yes" | "1" => Ok(Some(true)),
        "false" | "no" | "0" => Ok(Some(false)),
        other => Err(format!(
            "{}: invalid boolean '{}' (expected true or false)",
            field, other
        )),
    }
}

fn non_empty_opt(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Split one comma-separated CSV line, supporting double-quoted fields and `""` escapes.
fn split_csv_line(line: &str) -> Result<Vec<String>, String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    let mut field_started = false;
    let mut ended_quote = false;

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                    ended_quote = true;
                }
            } else {
                current.push(ch);
            }
        } else if ch == ',' {
            fields.push(current.trim().to_string());
            current.clear();
            field_started = false;
            ended_quote = false;
        } else if ch == '"' && !field_started {
            in_quotes = true;
            field_started = true;
        } else if ch.is_whitespace() && !field_started {
            // Ignore leading whitespace before an optional quote or value.
        } else if ended_quote {
            if !ch.is_whitespace() {
                return Err(format!("unexpected character '{}' after closing quote", ch));
            }
        } else {
            field_started = true;
            current.push(ch);
        }
    }

    if in_quotes {
        return Err("unclosed quote in CSV row".to_string());
    }
    fields.push(current.trim().to_string());
    Ok(fields)
}
