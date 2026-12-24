//! One look: the feed fetched, its signature checked, read, and the newest item for
//! this system compared with the running version. It blocks: the caller runs it on a
//! background thread, never the main thread.

use crate::feed::{Feed, FeedError};
use crate::fetch::{FetchError, Fetcher};
use crate::signature::{PublicKey, SignatureError, verify_feed};
use crate::system::{System, is_critical, newest_for};
use crate::version::Version;

/// What a look needs to know.
#[derive(Clone, Debug)]
pub struct Request<'a> {
    /// The feed's address, as the build names it.
    pub feed: &'a str,
    /// The key the build carries.
    pub key: &'a PublicKey,
    /// The running version.
    pub running: &'a Version,
    pub system: &'a System,
}

/// What a look found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The running version is the newest there is for this system.
    Newest,
    Newer(Found),
}

/// A newer version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub version: Version,
    /// What the writer is shown ("0.14.0").
    pub shown: String,
    /// It fixes something that must not wait, for the running version.
    pub critical: bool,
    /// The page of the release, when the feed names it.
    pub link: Option<String>,
}

/// Why a look found nothing out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LookError {
    Fetch(FetchError),
    Signature(SignatureError),
    Feed(FeedError),
}

impl LookError {
    /// What went wrong, as a clause for a sentence of the caller's ("Could not look for
    /// a new version: …").
    pub fn reason(&self) -> String {
        match self {
            LookError::Fetch(error) => error.reason.clone(),
            LookError::Signature(error) => error.reason(),
            LookError::Feed(error) => error.reason(),
        }
    }
}

/// Fetches, checks and reads the feed, and says whether a newer version is out. Only
/// the signed part of the feed is read.
pub fn look(fetcher: &dyn Fetcher, request: &Request) -> Result<Outcome, LookError> {
    let bytes = fetcher.fetch(request.feed).map_err(LookError::Fetch)?;
    let signed = verify_feed(&bytes, request.key).map_err(LookError::Signature)?;
    let feed = Feed::read(signed).map_err(LookError::Feed)?;
    Ok(match newest_for(&feed, request.running, request.system) {
        None => Outcome::Newest,
        Some(item) => Outcome::Newer(Found {
            version: item.version.clone(),
            shown: item.shown_version.clone(),
            critical: is_critical(item, request.running),
            link: item.link.clone(),
        }),
    })
}
