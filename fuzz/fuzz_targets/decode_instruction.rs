#![no_main]

use libfuzzer_sys::fuzz_target;
use vesting_program::{Instruction, Internal, ScheduleState};

fuzz_target!(|data: &[u8]| {
    // Primary target: decode arbitrary bytes as a root program `Instruction` and
    // verify canonical borsh round-trip without panicking.
    if let Ok(instruction) = borsh::from_slice::<Instruction>(data) {
        let reencoded =
            borsh::to_vec(&instruction).expect("re-encoding a decoded Instruction must succeed");
        assert_eq!(
            reencoded, data,
            "Instruction borsh encoding must be canonical"
        );
        let decoded = borsh::from_slice::<Instruction>(&reencoded)
            .expect("re-decoding re-encoded Instruction must succeed");
        assert_eq!(decoded, instruction);
    }

    // Also exercise internal forwarded messages and persisted schedule actor state.
    if let Ok(internal) = borsh::from_slice::<Internal>(data) {
        let reencoded =
            borsh::to_vec(&internal).expect("re-encoding a decoded Internal must succeed");
        assert_eq!(reencoded, data, "Internal borsh encoding must be canonical");
        let decoded = borsh::from_slice::<Internal>(&reencoded)
            .expect("re-decoding re-encoded Internal must succeed");
        assert_eq!(decoded, internal);
    }

    if let Ok(state) = borsh::from_slice::<ScheduleState>(data) {
        let reencoded =
            borsh::to_vec(&state).expect("re-encoding a decoded ScheduleState must succeed");
        assert_eq!(
            reencoded, data,
            "ScheduleState borsh encoding must be canonical"
        );
        let decoded = borsh::from_slice::<ScheduleState>(&reencoded)
            .expect("re-decoding re-encoded ScheduleState must succeed");
        assert_eq!(decoded, state);
    }
});
