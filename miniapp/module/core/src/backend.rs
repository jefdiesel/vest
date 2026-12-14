//! The module's two backends behind one small trait.
//!
//! - feature `lez`: the SDK's `LezBackend`, a LEZ rc3 wallet and RPC from the settings. This is
//!   what the Basecamp package builds.
//! - without it: `JsonFileBackend`, the CLI's JSON-file ledger (schedules and events as hex borsh),
//!   with a fixed clock and a list of "wallet" accounts from the settings. It moves nothing and
//!   exists for the module's tests.

use vesting_core::{AccountId, Schedule};
use vesting_sdk::{Backend, ScheduleId};

/// One account of the connected wallet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletAccount {
    pub id: AccountId,
    pub private: bool,
    /// Native LEZ balance (smallest unit), or None when not read yet.
    pub balance: Option<u128>,
}

/// What the module needs beyond the SDK's `Backend`.
pub trait ModuleBackend: Backend {
    /// The wallet's accounts (signing public accounts and held private accounts).
    fn accounts(&self) -> Result<Vec<WalletAccount>, String>;
    /// Give an existing on-chain schedule account a local id.
    fn import_account(&mut self, account: AccountId) -> Result<ScheduleId, String>;
    /// Like [`Self::import_account`], also returning the decoded [`Schedule`] already read during
    /// import so callers can surface the new row immediately with zero extra RPC calls.
    fn import_account_with_state(
        &mut self,
        account: AccountId,
    ) -> Result<(ScheduleId, Option<Schedule>), String> {
        self.import_account(account).map(|id| (id, None))
    }
    /// Register already-verified canonical schedule accounts from the chain scan into the local
    /// id map with zero network reads (persisting once). Returns how many new accounts were added.
    fn register_known_accounts(&mut self, _accounts: &[AccountId]) -> Result<usize, String> {
        Ok(0)
    }
    /// Snapshot of all `(local_id, account)` entries currently in the local id map (0 RPCs).
    fn id_map_entries(&self) -> Vec<(ScheduleId, AccountId)> {
        Vec::new()
    }
    /// The on-chain account of a schedule id, when there is one.
    fn schedule_address(&self, id: ScheduleId) -> Option<AccountId>;
    /// The on-chain schedule id decoded from `ScheduleState.nonce[24..32]`, when known.
    fn schedule_chain_id(&self, _id: ScheduleId) -> Option<u64> {
        None
    }
    /// The local id of an already-imported schedule account, when known.
    fn schedule_id(&self, _account: &AccountId) -> Option<ScheduleId> {
        None
    }
    /// Whether schedule account `account` already has a local id (`false` when unknown).
    fn knows(&self, account: &AccountId) -> bool {
        self.schedule_id(account).is_some()
    }
}

#[cfg(feature = "lez")]
impl ModuleBackend for vesting_sdk::LezBackend {
    fn accounts(&self) -> Result<Vec<WalletAccount>, String> {
        Ok(self
            .wallet_accounts()
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|(id, private, balance)| WalletAccount {
                id,
                private,
                balance: Some(balance),
            })
            .collect())
    }

    fn import_account(&mut self, account: AccountId) -> Result<ScheduleId, String> {
        // The SDK keeps a known account's id and refuses one that holds no schedule of this
        // program before it gets an id (nothing is saved for it).
        vesting_sdk::LezBackend::import(self, account).map_err(|e| e.to_string())
    }

    fn import_account_with_state(
        &mut self,
        account: AccountId,
    ) -> Result<(ScheduleId, Option<Schedule>), String> {
        vesting_sdk::LezBackend::import_with_state(self, account).map_err(|e| e.to_string())
    }

    fn register_known_accounts(&mut self, accounts: &[AccountId]) -> Result<usize, String> {
        vesting_sdk::LezBackend::register_known(self, accounts).map_err(|e| e.to_string())
    }

    fn id_map_entries(&self) -> Vec<(ScheduleId, AccountId)> {
        vesting_sdk::LezBackend::id_map_entries(self)
    }

    fn schedule_address(&self, id: ScheduleId) -> Option<AccountId> {
        vesting_sdk::LezBackend::address(self, id).ok()
    }

    fn schedule_chain_id(&self, id: ScheduleId) -> Option<u64> {
        vesting_sdk::LezBackend::schedule_nonce(self, id)
            .and_then(|nonce| crate::discover::chain_id_from_nonce(&nonce))
    }

    fn schedule_id(&self, account: &AccountId) -> Option<ScheduleId> {
        vesting_sdk::LezBackend::id_of(self, account)
    }
}

#[cfg(not(feature = "lez"))]
pub use json::JsonFileBackend;

#[cfg(not(feature = "lez"))]
mod json {
    use super::{ModuleBackend, WalletAccount};
    use borsh::BorshDeserialize;
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};
    use vesting_core::{AccountId, Event, Schedule, Timestamp};
    use vesting_sdk::{Backend, BackendError, ScheduleId};

    #[derive(Serialize, Deserialize, Default)]
    struct StateFile {
        next_id: ScheduleId,
        /// id -> hex(borsh(Schedule))
        schedules: BTreeMap<ScheduleId, String>,
        /// hex(borsh(Event)), in submission order
        events: Vec<String>,
    }

    /// The CLI's JSON-file ledger, for tests: no chain, no fees, a fixed clock.
    pub struct JsonFileBackend {
        path: PathBuf,
        now: Timestamp,
        state: StateFile,
        accounts: Vec<WalletAccount>,
        sponsor: Option<(u128, u128)>,
        submitted_sponsors: Vec<Option<(u128, u128)>>,
        ata_fee_estimate: Option<vesting_sdk::FeeEstimate>,
        /// In-memory schedule account id map for `discover` / `adopt_known_wallet_schedules` tests.
        id_map: BTreeMap<ScheduleId, AccountId>,
        next_map_id: ScheduleId,
    }

    impl JsonFileBackend {
        pub fn open(
            path: &Path,
            now_override: Option<Timestamp>,
            accounts: Vec<WalletAccount>,
        ) -> Result<Self, BackendError> {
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
                accounts,
                sponsor: None,
                submitted_sponsors: Vec::new(),
                ata_fee_estimate: None,
                id_map: BTreeMap::new(),
                next_map_id: 0,
            })
        }

        #[allow(dead_code)]
        pub fn set_ata_fee_estimate(&mut self, est: Option<vesting_sdk::FeeEstimate>) {
            self.ata_fee_estimate = est;
        }

        pub fn set_sponsor(&mut self, deposit: u128, per_claim: u128) {
            self.sponsor = Some((deposit, per_claim));
        }

        pub fn clear_sponsor(&mut self) {
            self.sponsor = None;
        }

        pub fn reload_after_external_write(&mut self) {
            if let Ok(bytes) = fs::read(&self.path) {
                if let Ok(state) = serde_json::from_slice::<StateFile>(&bytes) {
                    self.state = state;
                }
            }
            self.sponsor = None;
        }

        pub fn set_accounts(&mut self, accounts: Vec<WalletAccount>) {
            self.accounts = accounts;
        }

        #[allow(dead_code)]
        pub fn sponsor(&self) -> Option<(u128, u128)> {
            self.sponsor
        }

        #[allow(dead_code)]
        pub fn submitted_sponsors(&self) -> &[Option<(u128, u128)>] {
            &self.submitted_sponsors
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
            let bytes = hex::decode(encoded).map_err(|e| BackendError::Decode(e.to_string()))?;
            Schedule::try_from_slice(&bytes).map_err(|e| BackendError::Decode(e.to_string()))
        }

        fn store(&mut self, id: ScheduleId, schedule: &Schedule) -> Result<(), BackendError> {
            let bytes = borsh::to_vec(schedule).map_err(|e| BackendError::Decode(e.to_string()))?;
            self.state.schedules.insert(id, hex::encode(bytes));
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
            let bytes = borsh::to_vec(event).map_err(|e| BackendError::Decode(e.to_string()))?;
            self.state.events.push(hex::encode(bytes));
            self.submitted_sponsors.push(self.sponsor);
            self.flush()
        }

        fn estimate_create_token_account_fee(
            &mut self,
            _owner: AccountId,
            _definition: AccountId,
            _fee_payer: AccountId,
        ) -> Result<Option<vesting_sdk::FeeEstimate>, BackendError> {
            Ok(self.ata_fee_estimate.clone())
        }
    }

    impl ModuleBackend for JsonFileBackend {
        fn accounts(&self) -> Result<Vec<WalletAccount>, String> {
            Ok(self.accounts.clone())
        }

        fn import_account(&mut self, _account: AccountId) -> Result<ScheduleId, String> {
            Err("importing a schedule account needs the chain (the lez feature)".into())
        }

        fn register_known_accounts(&mut self, accounts: &[AccountId]) -> Result<usize, String> {
            let mut added = 0usize;
            for &account in accounts {
                if self.schedule_id(&account).is_some() {
                    continue;
                }
                let id = self.next_map_id;
                self.next_map_id = id.saturating_add(1);
                self.id_map.insert(id, account);
                added += 1;
            }
            Ok(added)
        }

        fn id_map_entries(&self) -> Vec<(ScheduleId, AccountId)> {
            self.id_map.iter().map(|(&id, &a)| (id, a)).collect()
        }

        fn schedule_address(&self, id: ScheduleId) -> Option<AccountId> {
            self.id_map.get(&id).copied()
        }

        fn schedule_chain_id(&self, id: ScheduleId) -> Option<u64> {
            self.state.schedules.contains_key(&id).then_some(id)
        }

        fn schedule_id(&self, account: &AccountId) -> Option<ScheduleId> {
            self.id_map
                .iter()
                .find(|(_, a)| *a == account)
                .map(|(&id, _)| id)
        }
    }
}
