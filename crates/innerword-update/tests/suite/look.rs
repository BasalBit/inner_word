use innerword_update::{Found, LookError, MapFetcher, Outcome, Request, SignatureError, look};

use super::support::{feed, item, macos, public_key, signed, signing_key, v};

const FEED: &str = "https://innerword.io/updates/macos-universal.xml";

#[test]
fn a_look_finds_the_newer_version_in_a_signed_feed() {
    let key = signing_key(1);
    let bytes = signed(
        &key,
        &feed(&[
            item("0.14.0", "macos", "10.15.7"),
            item("0.13.0", "macos", "10.15.7"),
        ]),
    );
    let fetcher = MapFetcher::new().with(FEED, bytes);
    let request = Request {
        feed: FEED,
        key: &public_key(&key),
        running: &v("0.13.0"),
        system: &macos("15.2"),
    };
    assert_eq!(
        look(&fetcher, &request),
        Ok(Outcome::Newer(Found {
            version: v("0.14.0"),
            shown: "0.14.0".to_string(),
            critical: false,
            link: Some("https://github.com/BasalBit/inner_word/releases/tag/v0.14.0".to_string()),
        }))
    );
    assert_eq!(
        fetcher.asked(),
        vec![FEED.to_string()],
        "one request, the feed's"
    );

    let request = Request {
        running: &v("0.14.0"),
        ..request
    };
    assert_eq!(look(&fetcher, &request), Ok(Outcome::Newest));
}

#[test]
fn a_look_says_why_it_found_nothing() {
    let key = signing_key(1);
    let running = v("0.13.0");
    let system = macos("15.2");
    let public = public_key(&key);
    let request = Request {
        feed: FEED,
        key: &public,
        running: &running,
        system: &system,
    };

    let offline = MapFetcher::new().failing(FEED, "no network: the address could not be resolved");
    let error = look(&offline, &request).unwrap_err();
    assert!(matches!(error, LookError::Fetch(_)));
    assert_eq!(
        error.reason(),
        "no network: the address could not be resolved"
    );

    let unsigned = MapFetcher::new().with(FEED, feed(&[item("0.14.0", "macos", "10.15.7")]));
    assert_eq!(
        look(&unsigned, &request).unwrap_err(),
        LookError::Signature(SignatureError::Unsigned)
    );

    let by_another = MapFetcher::new().with(
        FEED,
        signed(
            &signing_key(9),
            &feed(&[item("0.14.0", "macos", "10.15.7")]),
        ),
    );
    assert_eq!(
        look(&by_another, &request).unwrap_err(),
        LookError::Signature(SignatureError::Mismatch)
    );

    let not_a_feed = MapFetcher::new().with(FEED, signed(&key, "<html></html>"));
    assert!(matches!(
        look(&not_a_feed, &request).unwrap_err(),
        LookError::Feed(_)
    ));
}

#[test]
fn a_critical_update_is_critical_only_below_its_bound() {
    let key = signing_key(1);
    let text = feed(&[r#"<item><sparkle:version>0.16.0</sparkle:version><sparkle:criticalUpdate sparkle:version="0.14.2"/><enclosure url="https://example.com/b.dmg" sparkle:os="macos"/></item>"#.to_string()]);
    let fetcher = MapFetcher::new().with(FEED, signed(&key, &text));
    let public = public_key(&key);
    let system = macos("15.2");
    for (running, critical) in [("0.14.0", true), ("0.14.2", false), ("0.15.0", false)] {
        let running = v(running);
        let request = Request {
            feed: FEED,
            key: &public,
            running: &running,
            system: &system,
        };
        match look(&fetcher, &request) {
            Ok(Outcome::Newer(found)) => assert_eq!(found.critical, critical, "{running}"),
            other => panic!("{running}: {other:?}"),
        }
    }
}
