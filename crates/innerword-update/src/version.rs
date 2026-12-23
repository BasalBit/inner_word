//! A version as Inner Word writes it: dotted numbers. The app's version is the crate's,
//! which `scripts/bundle.sh` also writes as `CFBundleVersion`, and a macOS version is
//! written the same way ("10.15.7").

use std::cmp::Ordering;
use std::fmt;

/// Dotted numbers, compared as numbers part by part, a missing part counting as 0
/// (`1.2` is `1.2.0`).
#[derive(Clone, Debug)]
pub struct Version {
    parts: Vec<u64>,
}

/// More parts than this is no version of ours.
const MAX_PARTS: usize = 8;

impl Version {
    /// Reads "0.13.0", "1.2" or "12". Anything else is not a version: letters, a
    /// suffix ("1.0-beta"), an empty part, a part of more than nine digits.
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        for part in text.split('.') {
            if part.is_empty() || part.len() > 9 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            parts.push(part.parse().ok()?);
        }
        if parts.len() > MAX_PARTS {
            return None;
        }
        Some(Version { parts })
    }

    /// The numbers, as written.
    pub fn parts(&self) -> &[u64] {
        &self.parts
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Version) -> Ordering {
        let len = self.parts.len().max(other.parts.len());
        for at in 0..len {
            let mine = self.parts.get(at).copied().unwrap_or(0);
            let theirs = other.parts.get(at).copied().unwrap_or(0);
            match mine.cmp(&theirs) {
                Ordering::Equal => {}
                unequal => return unequal,
            }
        }
        Ordering::Equal
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Version) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Version) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Version {}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, part) in self.parts.iter().enumerate() {
            if at > 0 {
                f.write_str(".")?;
            }
            write!(f, "{part}")?;
        }
        Ok(())
    }
}
