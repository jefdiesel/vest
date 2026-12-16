//! SDK errors: core errors plus SDK-specific validation failures.

use std::fmt;
use vesting_core::{AccountId, VestingError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SdkError {
    /// A rule from `vesting-core` rejected the operation.
    Core(VestingError),
    /// The storage/chain layer failed.
    Backend(String),
    /// `claim_private` was given an account that is not private (RFP Privacy 3).
    TargetNotPrivate { account: AccountId },
    /// A token schedule or operation referenced a token program other than the canonical one.
    NonCanonicalTokenProgram {
        program: AccountId,
        expected: Option<AccountId>,
    },
    /// A batch containing token schedules exceeds [`crate::MAX_TOKEN_BATCH`].
    TokenBatchTooLarge { count: usize, max: usize },
    /// A batch of schedules exceeds the client-side native ceiling [`crate::MAX_NATIVE_BATCH`].
    NativeBatchTooLarge { count: usize, max: usize },
}

impl SdkError {
    /// Stable numeric code. Core codes are unchanged; SDK codes start at 1000.
    pub fn code(&self) -> u32 {
        match self {
            SdkError::Core(error) => error.code(),
            SdkError::Backend(_) => 1000,
            SdkError::TargetNotPrivate { .. } => 1001,
            SdkError::NonCanonicalTokenProgram { .. } => 1002,
            SdkError::TokenBatchTooLarge { .. } => 1003,
            SdkError::NativeBatchTooLarge { .. } => 1004,
        }
    }

    pub fn message(&self) -> String {
        match self {
            SdkError::Core(error) => error.message(),
            SdkError::Backend(message) => format!("backend error: {}", message),
            SdkError::TargetNotPrivate { account } => format!(
                "The claim target {} is a public account. Only a private (shielded) account can receive a private claim.",
                hex::encode(account)
            ),
            SdkError::NonCanonicalTokenProgram { program, expected } => match expected {
                Some(exp) => format!(
                    "Vest only accepts tokens made with the network's token program (expected {}, got {}).",
                    hex::encode(exp),
                    hex::encode(program)
                ),
                None => format!(
                    "Vest only accepts tokens made with the network's token program (config is not initialized; got {}).",
                    hex::encode(program)
                ),
            },
            SdkError::TokenBatchTooLarge { .. } => crate::MAX_TOKEN_BATCH_MSG.to_string(),
            SdkError::NativeBatchTooLarge { .. } => crate::MAX_NATIVE_BATCH_MSG.to_string(),
        }
    }
}

impl fmt::Display for SdkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for SdkError {}

impl From<VestingError> for SdkError {
    fn from(error: VestingError) -> Self {
        SdkError::Core(error)
    }
}
