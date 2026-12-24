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

/// The versions a copy of 0.13.1 on macOS `system` is told of, one feed of the one item (and
/// 0.13.2, which everybody can have).
fn told(system: &str, odd: &str) -> String {
    let text = feed(&[odd.to_string(), item("0.13.2", "macos", "10.15.7")]);
    let read = Feed::read(text.as_bytes()).expect("a feed");
    newest_for(&read, &v("0.13.1"), &macos(system))
        .expect("a newer one")
        .version
        .to_string()
}

/// An item with one more element in it.
fn item_with(version: &str, element: &str) -> String {
    item(version, "macos", "10.15.7").replacen(
        "      <description",
        &format!("      {element}\n      <description"),
        1,
    )
}

#[test]
fn an_item_of_a_channel_is_not_for_everybody() {
    // Sparkle offers an item with a channel (a beta) only to an app that asks for that
    // channel. This check asks for none, and copies of it stay installed for years: were they
    // told of every channel, no feed of ours could ever have one.
    let beta = item_with("0.14.0", "<sparkle:channel>beta</sparkle:channel>");
    assert_eq!(told("15.2", &beta), "0.13.2");
    let default = item_with("0.14.0", "<sparkle:channel></sparkle:channel>");
    assert_eq!(told("15.2", &default), "0.14.0", "no name: the default one");
}

#[test]
fn an_item_for_older_systems_only_is_not_offered_to_a_newer_one() {
    let old = item_with(
        "0.14.0",
        "<sparkle:maximumSystemVersion>11.7.10</sparkle:maximumSystemVersion>",
    );
    assert_eq!(told("11.7.10", &old), "0.14.0");
    assert_eq!(told("12.0", &old), "0.13.2");
}

#[test]
fn a_version_without_a_file_or_with_an_odd_length_is_told_of_all_the_same() {
    // Sparkle's information-only item: a page and no file. A version the app cannot install
    // by itself (one that changes the key, say) is published like that.
    let page = r#"    <item>
      <title>Version 0.14.0</title>
      <link>https://github.com/BasalBit/inner_word/releases/tag/v0.14.0</link>
      <sparkle:version>0.14.0</sparkle:version>
      <sparkle:informationalUpdate></sparkle:informationalUpdate>
    </item>
"#;
    assert_eq!(told("15.2", page), "0.14.0");
    // The length is the installer's business, and this check downloads nothing.
    for length in ["", "16,222,066"] {
        let odd = item("0.14.0", "macos", "10.15.7")
            .replace("length=\"31457280\"", &format!("length=\"{length}\""));
        assert!(odd.contains(&format!("length=\"{length}\"")));
        assert_eq!(told("15.2", &odd), "0.14.0", "{length:?}");
    }
}
