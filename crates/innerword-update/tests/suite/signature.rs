use innerword_update::signature::FEED_SIGNATURE_MARKER;
use innerword_update::{PublicKey, SignatureError, verify, verify_feed};

use super::support::{feed, item, public_key, sign, signed, signing_key};

#[test]
fn a_feed_signed_with_the_key_gives_back_what_was_signed() {
    let key = signing_key(1);
    let text = feed(&[item("0.14.0", "macos", "10.15.7")]);
    let bytes = signed(&key, &text);
    let part = verify_feed(&bytes, &public_key(&key)).expect("signed by the key");
    assert_eq!(
        part,
        text.as_bytes(),
        "the signed part is the feed, without the comment"
    );
}

#[test]
fn a_changed_byte_or_another_key_is_refused() {
    let key = signing_key(1);
    let text = feed(&[item("0.14.0", "macos", "10.15.7")]);
    let mut bytes = signed(&key, &text);
    let at = text.find("0.14.0").expect("there");
    bytes[at] = b'9';
    assert_eq!(
        verify_feed(&bytes, &public_key(&key)).unwrap_err(),
        SignatureError::Mismatch
    );
    let bytes = signed(&key, &text);
    assert_eq!(
        verify_feed(&bytes, &public_key(&signing_key(2))).unwrap_err(),
        SignatureError::Mismatch
    );
}

#[test]
fn an_unsigned_feed_is_refused() {
    let text = feed(&[item("0.14.0", "macos", "10.15.7")]);
    assert_eq!(
        verify_feed(text.as_bytes(), &public_key(&signing_key(1))).unwrap_err(),
        SignatureError::Unsigned
    );
}

#[test]
fn the_comment_must_say_the_length_of_what_comes_before_it() {
    let key = signing_key(1);
    let text = feed(&[]);
    let signature = sign(&key, text.as_bytes());
    let bytes = format!(
        "{text}{FEED_SIGNATURE_MARKER}\nedSignature: {signature}\nlength: {}\n-->\n",
        text.len() + 1
    );
    assert_eq!(
        verify_feed(bytes.as_bytes(), &public_key(&key)).unwrap_err(),
        SignatureError::LengthDiffers {
            signed: text.len(),
            said: text.len() as u64 + 1
        }
    );
}

#[test]
fn nothing_may_follow_the_comment_and_the_last_comment_counts() {
    let key = signing_key(1);
    let text = feed(&[]);
    let mut bytes = signed(&key, &text);
    bytes.extend_from_slice(b"<!-- more -->");
    assert!(matches!(
        verify_feed(&bytes, &public_key(&key)).unwrap_err(),
        SignatureError::Malformed(_)
    ));
    // A feed whose text contains the marker earlier (a description quoting it) is read
    // up to the last one, which is the signature's.
    let text = format!(
        "{}<!-- note: {FEED_SIGNATURE_MARKER} quoted -->\n",
        feed(&[])
    );
    let bytes = signed(&key, &text);
    assert_eq!(
        verify_feed(&bytes, &public_key(&key)).expect("signed"),
        text.as_bytes()
    );
}

#[test]
fn a_malformed_comment_says_what_is_wrong() {
    let key = public_key(&signing_key(1));
    for (comment, expected) in [
        ("edSignature: abc\nlength: 10\n", "not closed"),
        ("length: 10\n-->", "no edSignature"),
        ("edSignature: abc\n-->", "no length"),
        ("edSignature: abc\nlength: ten\n-->", "not a number"),
        ("edSignature: !!!\nlength: 0\n-->", "not base64"),
        ("edSignature: YWJj\nlength: 0\n-->", "not 64 bytes"),
    ] {
        let bytes = format!("{FEED_SIGNATURE_MARKER}\n{comment}");
        let error = verify_feed(bytes.as_bytes(), &key).unwrap_err();
        assert!(
            error.reason().contains(expected),
            "{comment:?}: {} should say {expected:?}",
            error.reason()
        );
    }
}

#[test]
fn a_download_is_checked_against_its_signature() {
    let key = signing_key(3);
    let bytes = b"the bytes of a disk image".to_vec();
    let signature = sign(&key, &bytes);
    assert_eq!(verify(&bytes, &signature, &public_key(&key)), Ok(()));
    assert_eq!(
        verify(b"other bytes", &signature, &public_key(&key)),
        Err(SignatureError::Mismatch)
    );
}

#[test]
fn the_public_key_is_read_as_sparkle_writes_it() {
    let key = public_key(&signing_key(4));
    let written = key.to_base64();
    assert_eq!(written.len(), 44, "32 bytes in base64");
    assert_eq!(PublicKey::from_base64(&written), Ok(key.clone()));
    assert_eq!(PublicKey::from_base64(&format!("  {written}\n")), Ok(key));
    for bad in ["", "not base64!", "YWJj"] {
        assert_eq!(
            PublicKey::from_base64(bad),
            Err(SignatureError::BadKey),
            "{bad:?}"
        );
    }
}
