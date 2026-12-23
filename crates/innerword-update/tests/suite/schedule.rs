use std::time::{Duration, SystemTime};

use innerword_update::schedule::{
    EVERY, LAUNCH_DELAY_MAX, LAUNCH_DELAY_MIN, launch_delay, wait_before_look,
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
        wait_before_look(None, now, after_launch),
        after_launch,
        "never looked"
    );
    assert_eq!(
        wait_before_look(Some(now - 25 * HOUR), now, after_launch),
        after_launch,
        "overdue: as soon as the launch allows"
    );
    assert_eq!(
        wait_before_look(Some(now - 20 * HOUR), now, after_launch),
        4 * HOUR,
        "four hours are left of the day"
    );
    assert_eq!(
        wait_before_look(Some(now - 20 * HOUR), now, Duration::ZERO),
        4 * HOUR,
    );
    assert_eq!(wait_before_look(Some(now), now, Duration::ZERO), EVERY);
}

#[test]
fn a_last_look_in_the_future_counts_as_none() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    // The clock was set back: waiting for a day after a time to come would wait longer
    // than a day.
    assert_eq!(
        wait_before_look(Some(now + 30 * 24 * HOUR), now, MINUTE),
        MINUTE
    );
}
