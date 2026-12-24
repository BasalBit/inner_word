//! The system a copy of the app runs on, and which item of a feed is for it.

use crate::feed::{Critical, Feed, Item};
use crate::version::Version;

/// The operating systems Inner Word is built for, or will be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Linux,
    Windows,
}

/// What a feed's item is compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct System {
    pub platform: Platform,
    /// Windows' name for the processor in `sparkle:os` (`x64`, `arm64`, `x86`).
    pub windows_arch: &'static str,
    /// The system's version, when it is known (macOS "15.2"). Unknown, an item's
    /// minimum is not asked.
    pub os_version: Option<Version>,
}

impl System {
    /// The system this build is for, with the version the caller read.
    pub fn this(os_version: Option<Version>) -> System {
        let platform = if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(target_os = "windows") {
            Platform::Windows
        } else {
            Platform::Linux
        };
        let windows_arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            "x86" => "x86",
            other => other,
        };
        System {
            platform,
            windows_arch,
            os_version,
        }
    }

    /// Whether an enclosure's `sparkle:os` names this system. None is the feed's own
    /// platform: feeds are per platform. Sparkle reads a missing one as macOS and
    /// WinSparkle as Windows, which is why every item we publish names its system
    /// (docs/auto-update-design.md, section 8).
    pub fn accepts(&self, os: Option<&str>) -> bool {
        let Some(os) = os else {
            return true;
        };
        match self.platform {
            Platform::MacOs => os == "macos",
            Platform::Linux => os == "linux" || os.strip_prefix("linux-").is_some(),
            Platform::Windows => match os.strip_prefix("windows") {
                Some("") => true,
                Some(rest) => rest.strip_prefix('-') == Some(self.windows_arch),
                None => false,
            },
        }
    }

    /// Whether this system is recent enough for the item, and not too recent. A system
    /// whose version is not known runs everything.
    pub fn runs(&self, item: &Item) -> bool {
        let Some(this) = &self.os_version else {
            return true;
        };
        item.minimum_system
            .as_ref()
            .is_none_or(|minimum| this >= minimum)
            && item
                .maximum_system
                .as_ref()
                .is_none_or(|maximum| this <= maximum)
    }
}

/// The newest item of the feed that is for this system and newer than the running
/// version; none when the running version is the newest there is for it. An item of a
/// channel (`sparkle:channel`) is for those who asked for that channel, and nobody can here.
pub fn newest_for<'a>(feed: &'a Feed, running: &Version, system: &System) -> Option<&'a Item> {
    feed.items
        .iter()
        .filter(|item| item.channel.is_none())
        .filter(|item| {
            let file = item.enclosure.as_ref();
            system.accepts(file.and_then(|file| file.os.as_deref()))
        })
        .filter(|item| system.runs(item))
        .filter(|item| &item.version > running)
        .max_by(|a, b| a.version.cmp(&b.version))
}

/// Whether the item is critical for the running version.
pub fn is_critical(item: &Item, running: &Version) -> bool {
    match &item.critical {
        Critical::No => false,
        Critical::Yes => true,
        Critical::Below(version) => running < version,
    }
}
