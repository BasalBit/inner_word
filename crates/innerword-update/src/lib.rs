//! Updates for Inner Word, the part every platform shares
//! (docs/auto-update-design.md, 3.2).
//!
//! - [`feed`]: the feed of versions, Sparkle's appcast, read.
//! - [`signature`]: Ed25519 as Sparkle signs a feed and a download, with one key for
//!   every platform.
//! - [`system`]: which item of a feed is for this system and newer than what runs.
//! - [`fetch`]: the feed got with `curl`, or from a map in tests.
//! - [`look`]: the whole look, on a background thread.
//! - [`schedule`]: when the next look is due.
//! - [`settings`]: what the machine keeps.
//!
//! On macOS 12 and later Sparkle does its own looking and installing; this crate is what
//! everything else uses to say that a version is out. The installers of Linux and
//! Windows will come here with their ports (sections 7 and 8).

pub mod feed;
pub mod fetch;
pub mod look;
pub mod schedule;
pub mod settings;
pub mod signature;
pub mod system;
pub mod version;

pub use feed::{Critical, Enclosure, Feed, FeedError, Item, MAX_FEED_BYTES, SPARKLE_NS};
pub use fetch::{Curl, FetchError, Fetcher, MapFetcher};
pub use look::{Found, LookError, Outcome, Request, look};
pub use settings::{FileSettings, MachineSettings, MemorySettings, Stored};
pub use signature::{PublicKey, SignatureError, verify, verify_feed};
pub use system::{Platform, System, newest_for};
pub use version::Version;
