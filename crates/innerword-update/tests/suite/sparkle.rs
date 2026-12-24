//! A feed signed by Sparkle's own `sign_update` (2.11.1), not by the tests' helper: the
//! first time it signs a file the tool writes the XML again (its declaration, a warning
//! comment before the root, every empty element with an end tag) and signs what it wrote.
//! What it makes is what installed copies have to read for as long as they run, so one such
//! file is kept as it came. The key was made for it and thrown away; nothing else is signed
//! with it.

use innerword_update::{
    Feed, FeedError, MapFetcher, Outcome, PublicKey, Request, SignatureError, look, verify_feed,
};

use super::support::{macos, v};

const FEED: &[u8] = include_bytes!("../fixtures/signed-by-sparkle-2.11.1.xml");
const KEY: &str = "3HU0JQALpaR7u9eNMqC5TkLVWE+PvelPY8Gs9f6uz5g=";
const ADDRESS: &str = "https://innerword.io/updates/macos-universal.xml";

fn key() -> PublicKey {
    PublicKey::from_base64(KEY).expect("a key")
}

#[test]
fn a_feed_signed_by_sparkles_own_tool_is_believed_and_read_whole() {
    let signed = verify_feed(FEED, &key()).expect("signed with the key");
    let feed = Feed::read(signed).expect("a feed");
    assert!(feed.skipped.is_empty(), "{:?}", feed.skipped);
    let versions: Vec<_> = feed.items.iter().map(|item| item.version.clone()).collect();
    assert_eq!(versions, [v("0.13.10"), v("0.13.9")]);

    let fetcher = MapFetcher::new().with(ADDRESS, FEED);
    for (running, found) in [
        ("0.13.1", Some("0.13.10")),
        ("0.13.9", Some("0.13.10")),
        ("0.13.10", None),
        ("0.14.0", None),
    ] {
        let running = v(running);
        let said = look(
            &fetcher,
            &Request {
                feed: ADDRESS,
                key: &key(),
                running: &running,
                system: &macos("15.2"),
            },
        );
        let said = match said.expect("read") {
            Outcome::Newest => None,
            Outcome::Newer(found) => Some(found.shown),
        };
        assert_eq!(said.as_deref(), found, "running {running}");
    }
}

#[test]
fn no_changed_byte_of_it_is_believed() {
    let key = key();
    let end = verify_feed(FEED, &key).expect("signed").len();
    for at in (0..end).step_by(97) {
        let mut changed = FEED.to_vec();
        changed[at] ^= 1;
        assert!(verify_feed(&changed, &key).is_err(), "the byte at {at}");
    }
    // Cut anywhere: never read as a shorter list.
    for at in (0..FEED.len() - 5).step_by(211) {
        assert!(verify_feed(&FEED[..at], &key).is_err(), "cut at {at}");
    }
    assert_eq!(
        verify_feed(b"", &key).unwrap_err(),
        SignatureError::Unsigned
    );
    assert_eq!(Feed::read(b"<x/>").unwrap_err(), FeedError::NotAnAppcast);
}
