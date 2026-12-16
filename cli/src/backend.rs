//! The CLI's JSON-file implementation of the SDK's `Backend` trait.
//!
//! Schedules and events are stored as hex-encoded borsh bytes, which keeps
//! `vesting-core` free of serde dependencies.

use borsh::BorshDeserialize;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use vesting_core::{AccountId, Amount, Event, Schedule, Timestamp};

pub use vesting_sdk::{Backend, BackendError, ScheduleId};

#[derive(Serialize, Deserialize, Default)]
struct StateFile {
    next_id: ScheduleId,
    /// id -> hex(borsh(Schedule))
    schedules: BTreeMap<ScheduleId, String>,
    /// hex(borsh(Event)), in submission order
    events: Vec<String>,
    /// Optional local fee-float mirror for token schedules: id -> (float, per_claim)
    #[serde(default)]
    floats: BTreeMap<ScheduleId, (u128, u128)>,
}

pub struct JsonFileBackend {
    path: PathBuf,
    now: Timestamp,
    state: StateFile,
    dry_run: bool,
    sponsor: Option<(u128, u128)>,
}

impl JsonFileBackend {
    pub fn open(path: &Path, now_override: Option<Timestamp>) -> Result<Self, BackendError> {
        let state = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| BackendError::Decode(error.to_string()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => StateFile::default(),
            Err(error) => return Err(BackendError::Io(error.to_string())),
        };
        let now = now_override.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as Timestamp
        });
        Ok(Self {
            path: path.to_path_buf(),
            now,
            state,
            dry_run: false,
            sponsor: None,
        })
    }

    pub fn set_dry_run(&mut self, dry_run: bool) {
        self.dry_run = dry_run;
    }

    pub fn set_sponsor(&mut self, deposit: u128, per_claim: u128) {
        self.sponsor = Some((deposit, per_claim));
    }

    fn flush(&self) -> Result<(), BackendError> {
        let bytes = serde_json::to_vec_pretty(&self.state)
            .map_err(|error| BackendError::Decode(error.to_string()))?;
        fs::write(&self.path, bytes).map_err(|error| BackendError::Io(error.to_string()))
    }
}

impl Backend for JsonFileBackend {
    fn now(&self) -> Timestamp {
        self.now
    }

    fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
        let encoded = self
            .state
            .schedules
            .get(&id)
            .ok_or(BackendError::NotFound(id))?;
        let bytes =
            hex::decode(encoded).map_err(|error| BackendError::Decode(error.to_string()))?;
        Schedule::try_from_slice(&bytes).map_err(|error| BackendError::Decode(error.to_string()))
    }

    fn store(&mut self, id: ScheduleId, schedule: &Schedule) -> Result<(), BackendError> {
        let is_new = !self.state.schedules.contains_key(&id);
        let bytes =
            borsh::to_vec(schedule).map_err(|error| BackendError::Decode(error.to_string()))?;
        self.state.schedules.insert(id, hex::encode(bytes));
        if is_new && schedule.token != [0u8; 32] {
            if let Some((deposit, per_claim)) = self.sponsor {
                self.state.floats.insert(id, (deposit, per_claim));
            }
        }
        self.flush()
    }

    fn next_id(&mut self) -> ScheduleId {
        let id = self.state.next_id;
        self.state.next_id = id + 1;
        id
    }

    fn list(&self) -> Vec<(ScheduleId, Schedule)> {
        self.state
            .schedules
            .iter()
            .filter_map(|(id, encoded)| {
                let bytes = hex::decode(encoded).ok()?;
                let schedule = Schedule::try_from_slice(&bytes).ok()?;
                Some((*id, schedule))
            })
            .collect()
    }

    fn submit(&mut self, event: &Event) -> Result<(), BackendError> {
        let bytes =
            borsh::to_vec(event).map_err(|error| BackendError::Decode(error.to_string()))?;
        self.state.events.push(hex::encode(bytes));
        self.flush()
    }

    fn top_up_float(
        &mut self,
        id: ScheduleId,
        payer: AccountId,
        amount: Amount,
    ) -> Result<Amount, BackendError> {
        let schedule = self.load(id)?;
        if schedule.token == [0u8; 32] {
            return Err(BackendError::Io(
                vesting_core::VestingError::NoFloatSponsor.to_string(),
            ));
        }
        let (current_float, per_claim) = self.state.floats.get(&id).copied().unwrap_or((0, 0));
        let (new_float, event) = vesting_core::top_up_float(
            &schedule,
            payer,
            current_float,
            per_claim,
            amount,
            self.now,
        )
        .map_err(|e| BackendError::Io(format!("vesting error {}: {e}", e.code())))?;
        if self.dry_run {
            return Err(BackendError::DryRun(format!(
                "action: applies (local ledger)\nfloat-top-up schedule {id}: +{amount} LEZ -> float {new_float} LEZ"
            )));
        }
        self.state.floats.insert(id, (new_float, per_claim));
        let bytes =
            borsh::to_vec(&event).map_err(|error| BackendError::Decode(error.to_string()))?;
        self.state.events.push(hex::encode(bytes));
        self.flush()?;
        Ok(new_float)
    }

    fn withdraw_float(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
    ) -> Result<Amount, BackendError> {
        let schedule = self.load(id)?;
        if schedule.token == [0u8; 32] {
            return Err(BackendError::Io(
                vesting_core::VestingError::NoFloatToWithdraw.to_string(),
            ));
        }
        let (current_float, per_claim) = self.state.floats.get(&id).copied().unwrap_or((0, 0));
        let (amount, event) =
            vesting_core::withdraw_float(&schedule, caller, current_float, self.now)
                .map_err(|e| BackendError::Io(format!("vesting error {}: {e}", e.code())))?;
        if self.dry_run {
            return Err(BackendError::DryRun(format!(
                "action: applies (local ledger)\nfloat-withdraw schedule {id}: {amount} LEZ -> creator (float becomes 0)"
            )));
        }
        self.state.floats.insert(id, (0, per_claim));
        let bytes =
            borsh::to_vec(&event).map_err(|error| BackendError::Decode(error.to_string()))?;
        self.state.events.push(hex::encode(bytes));
        self.flush()?;
        Ok(amount)
    }
}
