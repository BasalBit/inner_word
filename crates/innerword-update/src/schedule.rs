//! When the next scheduled look is due (docs/auto-update-design.md, 4.2): once a day,
//! counted from the last look that succeeded on this machine or the last try of this launch,
//! and never in the first seconds of a launch. The clock is the caller's.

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

/// The least time between two scheduled looks of one launch, whatever the clock says.
pub const LEAST_BETWEEN: Duration = Duration::from_secs(60 * 60);

/// A wait is made in steps of this length at most. A timer stands still while the machine
/// sleeps and the clock on the wall does not, so after each step the wait is judged again
/// ([`still_to_wait`]): a laptop that sleeps at night would otherwise look every third day.
pub const STEP: Duration = Duration::from_secs(60 * 60);

/// How long to wait from `now` before the next scheduled look: a day after the last look
/// that succeeded or the last try of this launch, whichever is later, and at least
/// `at_least` (what is left of the launch delay, or [`LEAST_BETWEEN`] after a try).
///
/// A time in the future (the clock was set back since) counts as none, each of the two by
/// itself: were the later of them taken first, a kept look from the future would hide the
/// try of a moment ago, and a look that fails would be made again at once, for ever.
pub fn wait_before_look(
    last_look: Option<SystemTime>,
    last_try: Option<SystemTime>,
    now: SystemTime,
    at_least: Duration,
) -> Duration {
    let last = [last_look, last_try]
        .into_iter()
        .flatten()
        .filter(|at| *at <= now)
        .max();
    let due_in = last.map_or(Duration::ZERO, |last| {
        (last + EVERY).duration_since(now).unwrap_or(Duration::ZERO)
    });
    due_in.max(at_least)
}

/// What is left of a wait after `step` of it: the rest, or less where the clock says that the
/// look is due sooner (`by_the_clock`, [`wait_before_look`] asked again).
pub fn still_to_wait(left: Duration, step: Duration, by_the_clock: Duration) -> Duration {
    left.saturating_sub(step).min(by_the_clock)
}
