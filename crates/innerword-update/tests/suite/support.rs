//! What the tests share: a key of their own, feeds made in the form `sign_update` gives
//! them, a small server on 127.0.0.1.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signer, SigningKey};
use innerword_update::signature::feed_signature_comment;
use innerword_update::{PublicKey, System, Version};

/// A key made from a fixed seed: the same in every run.
pub fn signing_key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

pub fn public_key(key: &SigningKey) -> PublicKey {
    PublicKey::from_bytes(&key.verifying_key().to_bytes()).expect("a key")
}

/// The signature of `bytes`, as `sparkle:edSignature` writes it.
pub fn sign(key: &SigningKey, bytes: &[u8]) -> String {
    STANDARD.encode(key.sign(bytes).to_bytes())
}

/// `feed` with the signature comment `sign_update <feed>` appends.
pub fn signed(key: &SigningKey, feed: &str) -> Vec<u8> {
    let mut bytes = feed.as_bytes().to_vec();
    let comment = feed_signature_comment(&sign(key, feed.as_bytes()), feed.len());
    bytes.extend_from_slice(comment.as_bytes());
    bytes
}

/// One item, as `release-feed.sh` writes it.
pub fn item(version: &str, os: &str, minimum: &str) -> String {
    format!(
        r#"    <item>
      <title>Version {version}</title>
      <link>https://github.com/BasalBit/inner_word/releases/tag/v{version}</link>
      <pubDate>Mon, 21 Dec 2026 12:00:00 +0000</pubDate>
      <sparkle:version>{version}</sparkle:version>
      <sparkle:shortVersionString>{version}</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>{minimum}</sparkle:minimumSystemVersion>
      <description sparkle:format="markdown"><![CDATA[### Added

- Something new in {version}.]]></description>
      <enclosure url="https://github.com/BasalBit/inner_word/releases/download/v{version}/Inner-Word-{version}-universal.dmg" length="31457280" type="application/octet-stream" sparkle:os="{os}" sparkle:edSignature="c2lnbmF0dXJl"/>
    </item>
"#
    )
}

/// A feed of these items.
pub fn feed(items: &[String]) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <channel>
    <title>Inner Word</title>
{}  </channel>
</rss>
"#,
        items.concat()
    )
}

pub fn v(text: &str) -> Version {
    Version::parse(text).expect("a version")
}

pub fn macos(version: &str) -> System {
    System {
        platform: innerword_update::Platform::MacOs,
        windows_arch: "arm64",
        os_version: Some(v(version)),
    }
}

/// What the server got and answered.
pub struct Served {
    pub port: u16,
    pub requests: mpsc::Receiver<String>,
}

/// A server on 127.0.0.1 that answers each connection with `status`, `body`, and the
/// request it read sent back to the test; `delay` before the answer.
pub fn serve(status: &'static str, body: Vec<u8>, delay: Duration) -> Served {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let (sender, requests) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buffer[..n]),
                }
            }
            let _ = sender.send(String::from_utf8_lossy(&request).into_owned());
            thread::sleep(delay);
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/rss+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    Served { port, requests }
}
