use innerword_update::{Feed, Platform, System, newest_for};

use super::support::{feed, item, macos, v};

fn system(platform: Platform, arch: &'static str) -> System {
    System {
        platform,
        windows_arch: arch,
        os_version: None,
    }
}

#[test]
fn each_system_takes_its_own_items() {
    let mac = system(Platform::MacOs, "arm64");
    assert!(mac.accepts(None), "no sparkle:os: the feed's own platform");
    assert!(mac.accepts(Some("macos")));
    assert!(!mac.accepts(Some("windows")));
    assert!(!mac.accepts(Some("linux")));

    let windows = system(Platform::Windows, "x64");
    assert!(windows.accepts(Some("windows")));
    assert!(windows.accepts(Some("windows-x64")));
    assert!(!windows.accepts(Some("windows-arm64")));
    assert!(!windows.accepts(Some("windowsx64")));
    assert!(!windows.accepts(Some("macos")));

    let linux = system(Platform::Linux, "x64");
    assert!(linux.accepts(Some("linux")));
    assert!(linux.accepts(Some("linux-x86_64")));
    assert!(!linux.accepts(Some("macos")));
}

#[test]
fn the_newest_item_for_this_system_and_newer_than_what_runs_is_chosen() {
    let text = feed(&[
        item("0.13.0", "macos", "10.15.7"),
        item("0.15.0", "windows", "10.15.7"),
        item("0.14.0", "macos", "10.15.7"),
        item("0.14.1", "macos", "13.0"),
    ]);
    let read = Feed::read(text.as_bytes()).expect("a feed");

    let on_12 = macos("12.7");
    let chosen = newest_for(&read, &v("0.13.0"), &on_12).expect("a newer one");
    assert_eq!(
        chosen.version,
        v("0.14.0"),
        "0.15.0 is for Windows, 0.14.1 needs 13"
    );

    let on_14 = macos("14.2");
    let chosen = newest_for(&read, &v("0.13.0"), &on_14).expect("a newer one");
    assert_eq!(chosen.version, v("0.14.1"));

    assert!(
        newest_for(&read, &v("0.14.1"), &on_14).is_none(),
        "the newest runs already"
    );
    assert!(
        newest_for(&read, &v("0.20.0"), &on_14).is_none(),
        "a newer build runs"
    );
}

#[test]
fn an_unknown_system_version_does_not_hold_an_item_back() {
    let text = feed(&[item("0.14.0", "macos", "13.0")]);
    let read = Feed::read(text.as_bytes()).expect("a feed");
    let unknown = system(Platform::MacOs, "arm64");
    assert!(newest_for(&read, &v("0.13.0"), &unknown).is_some());
}
