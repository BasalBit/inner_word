//! Ed25519 signatures as Sparkle makes them: `generate_keys` gives a 32-byte public key,
//! written in base64 as `SUPublicEDKey`; `sign_update` gives a 64-byte signature in
//! base64, over a whole file (`sparkle:edSignature` of an enclosure) or over a feed.
//!
//! A signed feed ends in a comment that `sign_update <feed>` appends, which Sparkle reads
//! when `SURequireSignedFeed` is on (`SPUExtractSignedFeed.m`):
//!
//! ```text
//! <!-- sparkle-signatures:
//! edSignature: <base64>
//! length: <bytes>
//! -->
//! ```
//!
//! The signature covers every byte before the last `<!-- sparkle-signatures:`, and
//! `length` is how many those are. One key signs every platform's feeds and downloads
//! (docs/auto-update-design.md, 9.1); WinSparkle reads the same key.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, VerifyingKey};

/// What begins the signature comment at the end of a signed feed.
pub const FEED_SIGNATURE_MARKER: &str = "<!-- sparkle-signatures:";

/// The public half of the key that signs updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey(VerifyingKey);

/// Why a signature was not accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignatureError {
    /// The public key the build carries cannot be read.
    BadKey,
    /// The feed has no signature comment.
    Unsigned,
    /// The comment or the signature is not in Sparkle's form; the words say what.
    Malformed(&'static str),
    /// The comment says another length than the bytes before it.
    LengthDiffers { signed: usize, said: u64 },
    /// The signature is not the key's for these bytes.
    Mismatch,
}

impl SignatureError {
    /// What went wrong, as a clause for a sentence of the caller's.
    pub fn reason(&self) -> String {
        match self {
            SignatureError::BadKey => "this copy's key for updates cannot be read".to_string(),
            SignatureError::Unsigned => "the feed is not signed".to_string(),
            SignatureError::Malformed(what) => {
                format!("the feed's signature is malformed ({what})")
            }
            SignatureError::LengthDiffers { signed, said } => {
                format!("the feed's signature is for {said} bytes, and {signed} come before it")
            }
            SignatureError::Mismatch => {
                "the signature does not match: it was not made with the key for updates".to_string()
            }
        }
    }
}

impl PublicKey {
    /// Reads `SUPublicEDKey`: 32 bytes in base64.
    pub fn from_base64(text: &str) -> Result<PublicKey, SignatureError> {
        let bytes = STANDARD
            .decode(text.trim())
            .map_err(|_| SignatureError::BadKey)?;
        let bytes: [u8; 32] = bytes.try_into().map_err(|_| SignatureError::BadKey)?;
        VerifyingKey::from_bytes(&bytes)
            .map(PublicKey)
            .map_err(|_| SignatureError::BadKey)
    }

    /// The key as `SUPublicEDKey` writes it.
    pub fn to_base64(&self) -> String {
        STANDARD.encode(self.0.to_bytes())
    }

    /// The key from its 32 bytes (tests make one from a signing key of their own).
    pub fn from_bytes(bytes: &[u8; 32]) -> Result<PublicKey, SignatureError> {
        VerifyingKey::from_bytes(bytes)
            .map(PublicKey)
            .map_err(|_| SignatureError::BadKey)
    }
}

/// Whether `signature`, base64 as `sparkle:edSignature` writes it, is the key's for
/// `bytes`.
pub fn verify(bytes: &[u8], signature: &str, key: &PublicKey) -> Result<(), SignatureError> {
    let raw = STANDARD
        .decode(signature.trim())
        .map_err(|_| SignatureError::Malformed("the signature is not base64"))?;
    let raw: [u8; 64] = raw
        .try_into()
        .map_err(|_| SignatureError::Malformed("the signature is not 64 bytes"))?;
    let signature = Signature::from_bytes(&raw);
    key.0
        .verify_strict(bytes, &signature)
        .map_err(|_| SignatureError::Mismatch)
}

/// The part of a signed feed that its signature covers, once the signature is the
/// key's. Only that part is read: nothing after the comment counts.
pub fn verify_feed<'a>(bytes: &'a [u8], key: &PublicKey) -> Result<&'a [u8], SignatureError> {
    let marker = FEED_SIGNATURE_MARKER.as_bytes();
    let at = rfind(bytes, marker).ok_or(SignatureError::Unsigned)?;
    let signed = &bytes[..at];
    let rest = &bytes[at + marker.len()..];
    let end = find(rest, b"-->").ok_or(SignatureError::Malformed(
        "the signature comment is not closed",
    ))?;
    if !rest[end + 3..].iter().all(u8::is_ascii_whitespace) {
        return Err(SignatureError::Malformed(
            "there is more after the signature comment",
        ));
    }
    let comment = std::str::from_utf8(&rest[..end])
        .map_err(|_| SignatureError::Malformed("the signature comment is not text"))?;
    let mut signature = None;
    let mut length = None;
    for line in comment.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("edSignature:") {
            signature = Some(value.trim());
        } else if let Some(value) = line.strip_prefix("length:") {
            length = Some(
                value
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| SignatureError::Malformed("its length is not a number"))?,
            );
        }
    }
    let signature = signature.ok_or(SignatureError::Malformed("it has no edSignature"))?;
    let said = length.ok_or(SignatureError::Malformed("it has no length"))?;
    if said != signed.len() as u64 {
        return Err(SignatureError::LengthDiffers {
            signed: signed.len(),
            said,
        });
    }
    verify(signed, signature, key)?;
    Ok(signed)
}

/// The comment `sign_update` appends to a feed, for a signature already made (base64).
pub fn feed_signature_comment(signature: &str, signed_length: usize) -> String {
    format!("{FEED_SIGNATURE_MARKER}\nedSignature: {signature}\nlength: {signed_length}\n-->\n")
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}
