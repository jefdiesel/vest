#![no_main]

use libfuzzer_sys::fuzz_target;
use vesting_core::Event;
use vesting_program::{selector, VestingEvent};

fuzz_target!(|data: &[u8]| {
    // Primary target: on-chain `ProgramEvent.data` payload (`VestingEvent`).
    if let Ok(vesting_event) = borsh::from_slice::<VestingEvent>(data) {
        let _sel = selector(&vesting_event.event);
        let reencoded =
            borsh::to_vec(&vesting_event).expect("re-encoding a decoded VestingEvent must succeed");
        assert_eq!(
            reencoded, data,
            "VestingEvent borsh encoding must be canonical"
        );
        let decoded = borsh::from_slice::<VestingEvent>(&reencoded)
            .expect("re-decoding re-encoded VestingEvent must succeed");
        assert_eq!(decoded, vesting_event);
    }

    // Also decode arbitrary bytes directly as `vesting_core::Event`.
    if let Ok(event) = borsh::from_slice::<Event>(data) {
        let _sel = selector(&event);
        let reencoded = borsh::to_vec(&event).expect("re-encoding a decoded Event must succeed");
        assert_eq!(reencoded, data, "Event borsh encoding must be canonical");
        let decoded = borsh::from_slice::<Event>(&reencoded)
            .expect("re-decoding re-encoded Event must succeed");
        assert_eq!(decoded, event);
    }
});
