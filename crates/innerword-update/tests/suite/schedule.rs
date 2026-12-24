use std::time::{Duration, SystemTime};

use innerword_update::schedule::{
    EVERY, LAUNCH_DELAY_MAX, LAUNCH_DELAY_MIN, LEAST_BETWEEN, STEP, launch_delay, still_to_wait,
    wait_before_look,
};

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);

#[test]
fn the_first_look_of_a_launch_waits_between_half_a_minute_and_five_minutes() {
    for seed in [0, 1, 270, 271, 12_345, u64::MAX] {
        let delay = launch_delay(seed);
        assert!(
            (LAUNCH_DELAY_MIN..=LAUNCH_DELAY_MAX).contains(&delay),
            "{seed}: {delay:?}"
        );
    }
    assert_eq!(launch_delay(0), LAUNCH_DELAY_MIN);
    assert_eq!(launch_delay(270), LAUNCH_DELAY_MAX);
}

#[test]
fn a_look_is_due_a_day_after_the_last_and_never_before_the_launch_delay() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let after_launch = 2 * MINUTE;
    assert_eq!(
        wait_before_look(None, None, now, after_launch),
        after_launch,
        "never looked"
    );
    assert_eq!(
        wait_before_look(Some(now - 25 * HOUR), None, now, after_launch),
        after_launch,
        "overdue: as soon as the launch allows"
    );
    assert_eq!(
        wait_before_look(Some(now - 20 * HOUR), None, now, after_launch),
        4 * HOUR,
        "four hours are left of the day"
    );
    assert_eq!(
        wait_before_look(Some(now - 20 * HOUR), None, now, Duration::ZERO),
        4 * HOUR,
    );
    assert_eq!(
        wait_before_look(Some(now), None, now, Duration::ZERO),
        EVERY
    );
}

#[test]
fn a_last_look_in_the_future_counts_as_none() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    // The clock was set back: waiting for a day after a time to come would wait longer
    // than a day.
    assert_eq!(
        wait_before_look(Some(now + 30 * 24 * HOUR), None, now, MINUTE),
        MINUTE
    );
}

#[test]
fn a_look_that_fails_waits_a_day_whatever_look_is_kept() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    // The clock was a month ahead at the last look that succeeded, and a try a moment ago
    // failed (no network, no feed there yet). The kept time must not hide the try, or the
    // next look comes at once, and the one after it.
    for kept in [None, Some(now - 20 * HOUR), Some(now + 30 * 24 * HOUR)] {
        assert_eq!(
            wait_before_look(kept, Some(now - MINUTE), now, Duration::ZERO),
            EVERY - MINUTE,
            "{kept:?}"
        );
    }
    // Both in the future: still never sooner than the least time between two looks.
    let ahead = Some(now + HOUR);
    assert_eq!(
        wait_before_look(ahead, ahead, now, LEAST_BETWEEN),
        LEAST_BETWEEN
    );
}

#[test]
fn a_wait_ends_when_the_clock_says_so_or_when_it_is_waited_out() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    // Awake all the time: a step less.
    let by_the_clock = wait_before_look(Some(now), None, now + STEP, Duration::ZERO);
    assert_eq!(still_to_wait(EVERY, STEP, by_the_clock), EVERY - STEP);
    // Asleep for a day during the step: due.
    let by_the_clock = wait_before_look(Some(now), None, now + EVERY + STEP, Duration::ZERO);
    assert_eq!(still_to_wait(EVERY, STEP, by_the_clock), Duration::ZERO);
    // The clock stands still, or was set back a little: the time waited counts.
    assert_eq!(still_to_wait(STEP, STEP, EVERY), Duration::ZERO);
    assert_eq!(still_to_wait(3 * STEP, STEP, EVERY), 2 * STEP);
}
