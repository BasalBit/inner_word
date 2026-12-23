//! When the next scheduled look is due (docs/auto-update-design.md, 4.2): once a day,
//! counted from the last look that succeeded on this machine, and never in the first
//! seconds of a launch. The clock is the caller's.

use std::time::{Duration, SystemTime};

/// A scheduled look comes once a day.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// The first look of a launch waits at least this long after the launch…
pub const LAUNCH_DELAY_MIN: Duration = Duration::from_secs(30);
/// …and at most this long, so that copies started at the same moment do not all ask in
/// the same second.
pub const LAUNCH_DELAY_MAX: Duration = Duration::from_secs(300);

/// How long after the launch the first look of this launch may come, from a number that
/// differs between launches (the caller's: the nanoseconds of the clock will do).
pub fn launch_delay(seed: u64) -> Duration {
    let span = (LAUNCH_DELAY_MAX - LAUNCH_DELAY_MIN).as_secs() + 1;
    LAUNCH_DELAY_MIN + Duration::from_secs(seed % span)
}

/// How long to wait from `now` before the next scheduled look, given the last look
/// that succeeded and the time still to wait after the launch. A last look in the
/// future (the clock was set back) counts as none.
pub fn wait_before_look(
    last_look: Option<SystemTime>,
    now: SystemTime,
    after_launch: Duration,
) -> Duration {
    let due_in = match last_look {
        Some(last) if last <= now => (last + EVERY).duration_since(now).unwrap_or(Duration::ZERO),
        _ => Duration::ZERO,
    };
    due_in.max(after_launch)
}
