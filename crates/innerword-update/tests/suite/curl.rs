//! The real curl, against a server of the test's own on 127.0.0.1: never the network.

use std::path::PathBuf;
use std::time::Duration;

use innerword_update::{Curl, Fetcher, MAX_FEED_BYTES};

use super::support::serve;

fn local() -> Curl {
    Curl::new("0.13.0").local_only()
}

#[test]
fn curl_brings_the_feed_and_says_who_asks_and_nothing_more() {
    let served = serve("200 OK", b"<rss/>".to_vec(), Duration::ZERO);
    let address = format!(
        "http://127.0.0.1:{}/updates/macos-universal.xml",
        served.port
    );
    assert_eq!(local().fetch(&address), Ok(b"<rss/>".to_vec()));
    let request = served
        .requests
        .recv_timeout(Duration::from_secs(5))
        .expect("asked");
    assert!(
        request.starts_with("GET /updates/macos-universal.xml "),
        "{request}"
    );
    assert!(
        request.contains("User-Agent: Inner Word/0.13.0\r\n"),
        "{request}"
    );
    for header in ["Cookie:", "Authorization:", "Referer:"] {
        assert!(!request.contains(header), "{header} in {request}");
    }
}

#[test]
fn an_error_of_the_server_says_so() {
    let served = serve("404 Not Found", b"Not found".to_vec(), Duration::ZERO);
    let address = format!("http://127.0.0.1:{}/feed.xml", served.port);
    let error = local().fetch(&address).unwrap_err();
    assert_eq!(error.reason, "the server has no list of versions (404)");
    assert_eq!(error.address, address);
}

#[test]
fn another_error_of_the_server_is_named_by_its_number() {
    let served = serve("503 Service Unavailable", Vec::new(), Duration::ZERO);
    let address = format!("http://127.0.0.1:{}/feed.xml", served.port);
    let error = local().fetch(&address).unwrap_err();
    assert_eq!(error.reason, "the server answered with an error (503)");
}

#[test]
fn an_answer_larger_than_a_feed_is_refused() {
    let served = serve("200 OK", vec![b'x'; MAX_FEED_BYTES + 10], Duration::ZERO);
    let address = format!("http://127.0.0.1:{}/feed.xml", served.port);
    let error = local().fetch(&address).unwrap_err();
    assert!(
        error.reason.contains("more than 1024 KB"),
        "{}",
        error.reason
    );
}

#[test]
fn a_server_that_does_not_answer_in_time_is_given_up() {
    let served = serve("200 OK", b"<rss/>".to_vec(), Duration::from_secs(5));
    let address = format!("http://127.0.0.1:{}/feed.xml", served.port);
    let error = local()
        .with_time_limit(Duration::from_secs(1))
        .fetch(&address)
        .unwrap_err();
    assert!(error.reason.contains("longer than 1 s"), "{}", error.reason);
}

#[test]
fn only_https_is_looked_at_and_locally_only_the_mac_itself() {
    // A curl that does not exist: a refused address never runs it.
    let nowhere = PathBuf::from("/nonexistent/curl");
    let release = Curl::with_program(nowhere.clone(), "0.13.0");
    for address in [
        "http://innerword.io/updates/macos-universal.xml",
        "file:///etc/hosts",
        "ftp://innerword.io/x",
        "https://innerword.io/a b",
    ] {
        let error = release.fetch(address).unwrap_err();
        assert!(
            error.reason.contains("only an https"),
            "{address}: {}",
            error.reason
        );
    }
    let local = Curl::with_program(nowhere, "0.13.0").local_only();
    for address in [
        "https://innerword.io/updates/macos-universal.xml",
        "http://localhost:8080/feed.xml",
        "http://127.0.0.2:8080/feed.xml",
    ] {
        let error = local.fetch(address).unwrap_err();
        assert!(
            error.reason.contains("only a file"),
            "{address}: {}",
            error.reason
        );
    }
}

#[test]
fn a_local_feed_file_is_read() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("feed.xml");
    std::fs::write(&path, b"<rss/>").expect("written");
    let address = format!("file://{}", path.display());
    assert_eq!(local().fetch(&address), Ok(b"<rss/>".to_vec()));
}
