//! Public transaction timestamp window helpers for 60-second LEZ v0.4.1 blocks.
//!
//! On official testnet (60 s blocks), a public call with a 1-minute validity window
//! `[now, now + 60_000)` must NOT claim the last block's timestamp directly as `now`:
//! if the next block arrives >60 s after the last block, the transaction reverts outside
//! its window and burns the full gas limit. Instead:
//!
//! - Claim `last_block_ms + 30_000` (`PUBLIC_TIME_WINDOW_MS / 2`), and
//! - If the last block is already >= 40 s old (`LATE_BLOCK_AGE_MS`), wait for the next
//!   block before constructing the transaction.
//!
//! Note: Vest's own `Instruction::ClaimAsOf` uses an open-ended lower-bound validity window
//! (`timestamp_window(as_of..)`) with no 1-minute upper bound, so `ClaimAsOf` does not
//! revert on 60 s blocks when `as_of <= last_block_ms`. Other Vest instructions read the
//! on-chain clock actor directly. These helpers exist for any public call that uses a
//! 1-minute validity window on 60 s blocks.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 1-minute public timestamp validity window (milliseconds), matching LNS `PUBLIC_TIME_WINDOW_MS`.
pub const PUBLIC_TIME_WINDOW_MS: u64 = 60_000;
/// Offset added to the last block's timestamp when claiming "now" in a 1-minute window (~30 s).
pub const PUBLIC_CLAIM_OFFSET_MS: u64 = PUBLIC_TIME_WINDOW_MS / 2;
/// Age threshold (milliseconds) at which the last block is considered late on 60 s blocks:
/// wait for the next block before building a 1-minute-window public call.
pub const LATE_BLOCK_AGE_MS: u64 = 40_000;
/// Polling interval while waiting for a fresh block.
pub const BLOCK_POLL_INTERVAL_MS: u64 = 2_000;

/// Timestamp to claim for a 1-minute public validity window given `last_block_ms`:
/// `last_block_ms + 30_000` (~30 s past the last block).
#[must_use]
pub const fn public_claim_time(last_block_ms: u64) -> u64 {
    last_block_ms.saturating_add(PUBLIC_CLAIM_OFFSET_MS)
}

/// Whether `last_block_ms` is already >= 40 s old relative to `wall_now_ms`.
#[must_use]
pub const fn block_is_late(last_block_ms: u64, wall_now_ms: u64) -> bool {
    wall_now_ms.saturating_sub(last_block_ms) >= LATE_BLOCK_AGE_MS
}

/// Compute a safe public-window claim timestamp, waiting for the next block when the last
/// block is >= 40 s old. Uses injectable clock/sleep callbacks for deterministic testing.
pub fn wait_for_fresh_block_with<R, W, S>(
    mut read_last_block_ms: R,
    mut wall_now_ms: W,
    mut sleep_ms: S,
    max_wait_ms: u64,
) -> Result<u64, String>
where
    R: FnMut() -> Result<u64, String>,
    W: FnMut() -> u64,
    S: FnMut(u64),
{
    let initial = read_last_block_ms()?;
    let started = wall_now_ms();
    if !block_is_late(initial, started) {
        return Ok(public_claim_time(initial));
    }
    loop {
        let elapsed = wall_now_ms().saturating_sub(started);
        if elapsed >= max_wait_ms {
            return Err(format!(
                "timed out after {} ms waiting for a fresh block after timestamp {}",
                max_wait_ms, initial
            ));
        }
        sleep_ms(BLOCK_POLL_INTERVAL_MS.min(max_wait_ms - elapsed));
        let latest = read_last_block_ms()?;
        if latest > initial {
            return Ok(public_claim_time(latest));
        }
    }
}

/// Production wrapper around [`wait_for_fresh_block_with`] using wall-clock time and `thread::sleep`.
pub fn wait_for_fresh_block<R>(read_last_block_ms: R, max_wait_ms: u64) -> Result<u64, String>
where
    R: FnMut() -> Result<u64, String>,
{
    wait_for_fresh_block_with(
        read_last_block_ms,
        || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64
        },
        |ms| std::thread::sleep(Duration::from_millis(ms)),
        max_wait_ms,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn fresh_block_claims_thirty_seconds_later_without_waiting() {
        let sleeps = Cell::new(0u64);
        let claimed = wait_for_fresh_block_with(
            || Ok(1_000_000),
            || 1_015_000, // 15 s old (< 40 s)
            |ms| sleeps.set(sleeps.get() + ms),
            90_000,
        )
        .unwrap();
        assert_eq!(claimed, 1_030_000);
        assert_eq!(sleeps.get(), 0);
    }

    #[test]
    fn late_block_waits_for_next_block_then_claims_thirty_seconds_later() {
        let wall = Cell::new(1_045_000u64); // 45 s old (>= 40 s)
        let polls = Cell::new(0u32);
        let claimed = wait_for_fresh_block_with(
            || {
                let n = polls.get();
                polls.set(n + 1);
                if n < 3 {
                    Ok(1_000_000)
                } else {
                    Ok(1_060_000)
                }
            },
            || wall.get(),
            |ms| wall.set(wall.get() + ms),
            90_000,
        )
        .unwrap();
        assert_eq!(claimed, 1_090_000);
        assert_eq!(polls.get(), 4);
    }

    #[test]
    fn late_block_times_out_if_no_new_block_arrives() {
        let wall = Cell::new(1_040_000u64); // exactly 40 s old
        let err = wait_for_fresh_block_with(
            || Ok(1_000_000),
            || wall.get(),
            |ms| wall.set(wall.get() + ms),
            6_000,
        )
        .unwrap_err();
        assert!(err.contains("timed out"), "{err}");
    }
}
