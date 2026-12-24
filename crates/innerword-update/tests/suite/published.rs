//! The feeds the site publishes (`site/updates/*.xml`) are read as the app reads them
//! and checked with the key the app carries (`SUPublicEDKey` of `packaging/Info.plist`):
//! a feed edited by hand, or signed with another key, fails here before it is pushed
//! (docs/auto-update-design.md, 9.3).

use std::fs;
use std::path::{Path, PathBuf};

use innerword_update::{Feed, PublicKey, verify_feed};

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
        assert!(
            feed.skipped.is_empty(),
            "{}: {:?}",
            path.display(),
            feed.skipped
        );
        for item in &feed.items {
            assert!(
                item.enclosure.os.is_some(),
                "{}: {} names no sparkle:os, which Sparkle and WinSparkle read differently",
                path.display(),
                item.version
            );
            assert!(
                item.enclosure.ed_signature.is_some(),
                "{}: {} has no sparkle:edSignature",
                path.display(),
                item.version
            );
        }
    }
}
