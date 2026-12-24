//! The feeds the site publishes (`site/updates/*.xml`) are read as the app reads them
//! and checked with the key the app carries (`SUPublicEDKey` of `packaging/Info.plist`):
//! a feed edited by hand, or signed with another key, fails here before it is pushed
//! (docs/auto-update-design.md, 9.3).

use std::fs;
use std::path::{Path, PathBuf};

use innerword_update::{Feed, PublicKey, verify_feed};

use super::support::{feed, item};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository")
}

/// `SUPublicEDKey` of `packaging/Info.plist`, when it is there.
fn public_key_of_the_app() -> Option<String> {
    let text = fs::read_to_string(repository().join("packaging/Info.plist")).expect("Info.plist");
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..roxmltree::ParsingOptions::default()
    };
    let plist = roxmltree::Document::parse_with_options(&text, options).expect("a plist");
    let dict = plist
        .root_element()
        .children()
        .find(|node| node.has_tag_name("dict"))
        .expect("a dict");
    let mut elements = dict.children().filter(|node| node.is_element());
    while let Some(node) = elements.next() {
        if node.has_tag_name("key") && node.text() == Some("SUPublicEDKey") {
            return elements
                .next()
                .and_then(|value| value.text())
                .map(str::to_string);
        }
    }
    None
}

#[test]
fn every_published_feed_is_signed_with_the_apps_key_and_reads_whole() {
    let dir = repository().join("site/updates");
    let mut feeds: Vec<PathBuf> = match fs::read_dir(&dir) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "xml"))
            .collect(),
        Err(_) => Vec::new(),
    };
    feeds.sort();
    if feeds.is_empty() {
        eprintln!("no feed is published yet: {} has none", dir.display());
        return;
    }
    let key = public_key_of_the_app()
        .expect("feeds are published, so packaging/Info.plist must carry SUPublicEDKey");
    let key = PublicKey::from_base64(&key).expect("SUPublicEDKey is a key");
    for path in feeds {
        let bytes = fs::read(&path).expect("readable");
        let signed = verify_feed(&bytes, &key)
            .unwrap_or_else(|error| panic!("{}: {}", path.display(), error.reason()));
        let feed = Feed::read(signed)
            .unwrap_or_else(|error| panic!("{}: {}", path.display(), error.reason()));
        let name = path.file_name().expect("a name").to_string_lossy();
        let faults = faults(&name, &feed);
        assert!(faults.is_empty(), "{}: {faults:#?}", path.display());
    }
}

/// What is wrong with a feed of ours that would be read all the same. A copy of the app
/// passes over an item it cannot read and says "you have the newest version", so a slip of
/// the pen has to be found here.
fn faults(name: &str, feed: &Feed) -> Vec<String> {
    let mut faults = feed.skipped.clone();
    if feed.items.is_empty() {
        faults.push("it has no item".to_string());
    }
    // `macos-universal.xml` has the files `Inner-Word-<version>-universal.dmg`.
    let build = name
        .strip_prefix("macos-")
        .and_then(|rest| rest.strip_suffix(".xml"));
    for item in &feed.items {
        let version = &item.version;
        let Some(file) = &item.enclosure else {
            continue;
        };
        if file.os.is_none() {
            faults.push(format!(
                "{version} names no sparkle:os, which Sparkle and WinSparkle read differently"
            ));
        }
        if file.ed_signature.as_deref().unwrap_or("").is_empty() {
            faults.push(format!("{version} has no sparkle:edSignature"));
        }
        if file.length.is_none_or(|length| length == 0) {
            faults.push(format!("{version} has no length that is a number"));
        }
        if let Some(build) = build {
            let expected = format!("/v{version}/Inner-Word-{version}-{build}.dmg");
            if !(file.url.starts_with("https://") && file.url.ends_with(&expected)) {
                faults.push(format!(
                    "{version} names the file {}, not one that ends in {expected}",
                    file.url
                ));
            }
        }
    }
    faults
}

#[test]
fn a_slip_in_a_feed_to_publish_is_found() {
    let good = item("0.14.0", "macos", "10.15.7");
    let read = |items: &[String]| Feed::read(feed(items).as_bytes()).expect("a feed");
    let name = "macos-universal.xml";
    assert_eq!(
        faults(name, &read(std::slice::from_ref(&good))),
        Vec::<String>::new()
    );
    assert_eq!(faults(name, &read(&[])).len(), 1, "no item");
    for (from, to) in [
        ("length=\"31457280\"", "length=\"31,457,280\""),
        ("length=\"31457280\" ", ""),
        ("sparkle:os=\"macos\"", ""),
        (
            "sparkle:edSignature=\"c2lnbmF0dXJl\"",
            "sparkle:edSignature=\"\"",
        ),
        ("0.14.0-universal.dmg", "0.14.0-arm64.dmg"),
        ("download/v0.14.0", "download/v0.13.1"),
        (
            "<sparkle:version>0.14.0<",
            "<sparkle:version>0.14.0-beta.1<",
        ),
    ] {
        let slipped = good.replace(from, to);
        assert_ne!(slipped, good, "{from}");
        assert!(
            !faults(name, &read(&[slipped])).is_empty(),
            "{from} -> {to}"
        );
    }
}
