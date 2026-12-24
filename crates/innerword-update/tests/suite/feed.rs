use innerword_update::{Critical, Feed, FeedError, MAX_FEED_BYTES};

use super::support::{feed, item, v};

#[test]
fn a_feed_as_the_release_script_writes_it_is_read_whole() {
    let text = feed(&[
        item("0.14.0", "macos", "10.15.7"),
        item("0.13.0", "macos", "10.15.7"),
    ]);
    let read = Feed::read(text.as_bytes()).expect("a feed");
    assert!(read.skipped.is_empty(), "{:?}", read.skipped);
    assert_eq!(read.items.len(), 2);
    let newest = &read.items[0];
    assert_eq!(newest.version, v("0.14.0"));
    assert_eq!(newest.shown_version, "0.14.0");
    assert_eq!(newest.title.as_deref(), Some("Version 0.14.0"));
    assert_eq!(newest.minimum_system, Some(v("10.15.7")));
    assert_eq!(newest.critical, Critical::No);
    assert_eq!(
        newest.link.as_deref(),
        Some("https://github.com/BasalBit/inner_word/releases/tag/v0.14.0")
    );
    let file = newest.enclosure.as_ref().expect("a file");
    assert_eq!(file.os.as_deref(), Some("macos"));
    assert_eq!(file.length, Some(31_457_280));
    assert_eq!(file.ed_signature.as_deref(), Some("c2lnbmF0dXJl"));
    assert!(file.url.ends_with("Inner-Word-0.14.0-universal.dmg"));
}

#[test]
fn an_older_feed_with_the_version_on_its_enclosure_is_read_too() {
    let text = feed(&[r#"<item>
      <title>Old style</title>
      <enclosure url="https://example.com/a.dmg" sparkle:version="0.12.0" sparkle:shortVersionString="0.12" length="10"/>
    </item>"#
        .to_string()]);
    let read = Feed::read(text.as_bytes()).expect("a feed");
    assert_eq!(read.items.len(), 1);
    assert_eq!(read.items[0].version, v("0.12.0"));
    assert_eq!(read.items[0].shown_version, "0.12");
    assert_eq!(read.items[0].enclosure.as_ref().expect("a file").os, None);
}

#[test]
fn an_item_that_cannot_be_read_is_left_out_and_said_and_the_others_stay() {
    let text = feed(&[
        r#"<item><title>No enclosure</title><sparkle:version>0.20.0</sparkle:version></item>"#
            .to_string(),
        r#"<item><sparkle:version>0.21.0-beta</sparkle:version><enclosure url="https://example.com/b.dmg"/></item>"#
            .to_string(),
        r#"<item><sparkle:version>0.22.0</sparkle:version><sparkle:minimumSystemVersion>new</sparkle:minimumSystemVersion><enclosure url="https://example.com/c.dmg"/></item>"#
            .to_string(),
        item("0.14.0", "macos", "10.15.7"),
    ]);
    let read = Feed::read(text.as_bytes()).expect("a feed");
    assert_eq!(read.items.len(), 1);
    assert_eq!(read.items[0].version, v("0.14.0"));
    assert_eq!(read.skipped.len(), 3);
    assert!(read.skipped[0].contains("index 0") && read.skipped[0].contains("no enclosure"));
    assert!(read.skipped[1].contains("0.21.0-beta"));
    assert!(read.skipped[2].contains("\"new\""));
}

#[test]
fn a_critical_update_is_read_with_its_bound() {
    let text = feed(&[
        r#"<item><sparkle:version>0.15.0</sparkle:version><sparkle:criticalUpdate/><enclosure url="https://example.com/a.dmg"/></item>"#
            .to_string(),
        r#"<item><sparkle:version>0.16.0</sparkle:version><sparkle:criticalUpdate sparkle:version="0.14.2"></sparkle:criticalUpdate><enclosure url="https://example.com/b.dmg"/></item>"#
            .to_string(),
    ]);
    let read = Feed::read(text.as_bytes()).expect("a feed");
    assert_eq!(read.items[0].critical, Critical::Yes);
    assert_eq!(read.items[1].critical, Critical::Below(v("0.14.2")));
}

#[test]
fn what_is_no_feed_says_why() {
    assert_eq!(
        Feed::read(b"<html><body>Not found</body></html>").unwrap_err(),
        FeedError::NotAnAppcast
    );
    assert_eq!(
        Feed::read(br#"<rss version="2.0"></rss>"#).unwrap_err(),
        FeedError::NotAnAppcast,
        "an rss without a channel"
    );
    assert!(matches!(
        Feed::read(b"<rss><channel>").unwrap_err(),
        FeedError::NotXml(_)
    ));
    assert_eq!(
        Feed::read(&[0xff, 0xfe, 0x00]).unwrap_err(),
        FeedError::NotText
    );
    let large = vec![b' '; MAX_FEED_BYTES + 1];
    assert_eq!(
        Feed::read(&large).unwrap_err(),
        FeedError::TooLarge(MAX_FEED_BYTES + 1)
    );
    for error in [
        FeedError::NotAnAppcast,
        FeedError::NotText,
        FeedError::NotXml("x".into()),
        FeedError::TooLarge(2_000_000),
    ] {
        assert!(
            error.reason().starts_with("the feed "),
            "{}",
            error.reason()
        );
    }
}

#[test]
fn a_feed_with_a_document_type_is_refused() {
    // Entities would let a feed grow while it is read: no DTD at all.
    let text = r#"<?xml version="1.0"?>
<!DOCTYPE rss [<!ENTITY a "aaaaaaaaaa">]>
<rss version="2.0"><channel><title>&a;</title></channel></rss>"#;
    assert!(matches!(
        Feed::read(text.as_bytes()).unwrap_err(),
        FeedError::NotXml(_)
    ));
}

#[test]
fn an_empty_feed_has_no_items() {
    let read = Feed::read(feed(&[]).as_bytes()).expect("a feed");
    assert!(read.items.is_empty());
    assert!(read.skipped.is_empty());
}
