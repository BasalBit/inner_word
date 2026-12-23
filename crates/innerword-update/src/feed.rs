//! The feed of versions: Sparkle's appcast, an RSS file with one `item` per version
//! (docs/auto-update-design.md, 9.2). The same file is read by Sparkle on macOS 12 and
//! later and by this crate everywhere else, so only what both read is used here.
//!
//! An item that cannot be read is left out and named in [`Feed::skipped`]; the feed
//! still gives the others. A file that is no appcast at all is a [`FeedError`].

use crate::version::Version;

/// Sparkle's namespace, in which `sparkle:version` and the other names are.
pub const SPARKLE_NS: &str = "http://www.andymatuschak.org/xml-namespaces/sparkle";

/// A feed is a small file: a few items of a few kilobytes each.
pub const MAX_FEED_BYTES: usize = 1024 * 1024;

/// The items of a feed that could be read.
#[derive(Clone, Debug)]
pub struct Feed {
    pub items: Vec<Item>,
    /// One sentence per item that was left out, saying why.
    pub skipped: Vec<String>,
}

/// One version in the feed.
#[derive(Clone, Debug)]
pub struct Item {
    /// The item's title, as written ("Version 0.14.0").
    pub title: Option<String>,
    /// `sparkle:version`: what is compared with the running version.
    pub version: Version,
    /// `sparkle:shortVersionString`, else the version: what the writer is shown.
    pub shown_version: String,
    /// `sparkle:minimumSystemVersion`: the oldest version of the system it runs on.
    pub minimum_system: Option<Version>,
    /// `sparkle:criticalUpdate`.
    pub critical: Critical,
    /// The item's `link`: the page of the release.
    pub link: Option<String>,
    /// The file the version is downloaded as.
    pub enclosure: Enclosure,
}

/// Whether an item fixes something that must not wait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Critical {
    No,
    /// For every version before it.
    Yes,
    /// Only for a running version older than this one (`sparkle:criticalUpdate
    /// sparkle:version="…"`).
    Below(Version),
}

/// The downloadable file of an item.
#[derive(Clone, Debug)]
pub struct Enclosure {
    pub url: String,
    pub length: Option<u64>,
    /// `sparkle:os`: `macos`, `windows`, `windows-x64`, …; none means the feed's own
    /// platform (feeds are per platform).
    pub os: Option<String>,
    /// `sparkle:edSignature`, base64.
    pub ed_signature: Option<String>,
}

/// A file that is no feed of versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedError {
    TooLarge(usize),
    NotText,
    NotXml(String),
    NotAnAppcast,
}

impl FeedError {
    /// What went wrong, as a clause for a sentence of the caller's.
    pub fn reason(&self) -> String {
        match self {
            FeedError::TooLarge(bytes) => format!(
                "the feed is {} KB, more than a feed can be ({} KB)",
                bytes / 1024,
                MAX_FEED_BYTES / 1024
            ),
            FeedError::NotText => "the feed is not text".to_string(),
            FeedError::NotXml(why) => format!("the feed is not well-formed XML ({why})"),
            FeedError::NotAnAppcast => "the feed is not a list of versions".to_string(),
        }
    }
}

impl Feed {
    /// Reads a feed. `bytes` is what was signed (`signature::verify_feed`), not the
    /// signature after it.
    pub fn read(bytes: &[u8]) -> Result<Feed, FeedError> {
        if bytes.len() > MAX_FEED_BYTES {
            return Err(FeedError::TooLarge(bytes.len()));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| FeedError::NotText)?;
        // No DTD: no entities, nothing that grows while it is read.
        let options = roxmltree::ParsingOptions {
            allow_dtd: false,
            ..roxmltree::ParsingOptions::default()
        };
        let document = roxmltree::Document::parse_with_options(text, options)
            .map_err(|error| FeedError::NotXml(error.to_string()))?;
        let rss = document.root_element();
        if !rss.has_tag_name("rss") {
            return Err(FeedError::NotAnAppcast);
        }
        let channel = rss
            .children()
            .find(|node| node.has_tag_name("channel"))
            .ok_or(FeedError::NotAnAppcast)?;
        let mut feed = Feed {
            items: Vec::new(),
            skipped: Vec::new(),
        };
        for (at, item) in channel
            .children()
            .filter(|node| node.has_tag_name("item"))
            .enumerate()
        {
            match read_item(item) {
                Ok(read) => feed.items.push(read),
                Err(why) => feed
                    .skipped
                    .push(format!("The item at index {at} was left out: {why}.")),
            }
        }
        Ok(feed)
    }
}

fn read_item(item: roxmltree::Node) -> Result<Item, String> {
    let enclosure_node = child(item, "enclosure", false).ok_or("it has no enclosure")?;
    let url = enclosure_node
        .attribute("url")
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .ok_or("its enclosure has no url")?
        .to_string();
    let length = match enclosure_node.attribute("length") {
        None => None,
        Some(text) => Some(
            text.trim()
                .parse::<u64>()
                .map_err(|_| format!("its enclosure's length \"{text}\" is not a number"))?,
        ),
    };
    let enclosure = Enclosure {
        url,
        length,
        os: enclosure_node
            .attribute((SPARKLE_NS, "os"))
            .map(|os| os.trim().to_ascii_lowercase()),
        ed_signature: enclosure_node
            .attribute((SPARKLE_NS, "edSignature"))
            .map(|signature| signature.trim().to_string()),
    };

    // Sparkle reads the version from the element, and from the enclosure's attribute in
    // older feeds.
    let version_text = text_of(item, "version")
        .or_else(|| {
            enclosure_node
                .attribute((SPARKLE_NS, "version"))
                .map(str::to_string)
        })
        .ok_or("it has no sparkle:version")?;
    let version = Version::parse(&version_text)
        .ok_or_else(|| format!("its version \"{version_text}\" is not dotted numbers"))?;
    let shown_version = text_of(item, "shortVersionString")
        .or_else(|| {
            enclosure_node
                .attribute((SPARKLE_NS, "shortVersionString"))
                .map(str::to_string)
        })
        .unwrap_or_else(|| version.to_string());
    let minimum_system = match text_of(item, "minimumSystemVersion") {
        None => None,
        Some(text) => Some(Version::parse(&text).ok_or_else(|| {
            format!("its minimum system version \"{text}\" is not dotted numbers")
        })?),
    };
    let critical = match child(item, "criticalUpdate", true) {
        None => Critical::No,
        Some(node) => match node.attribute((SPARKLE_NS, "version")) {
            None => Critical::Yes,
            Some(text) => Critical::Below(Version::parse(text).ok_or_else(|| {
                format!("its critical update's version \"{text}\" is not dotted numbers")
            })?),
        },
    };
    Ok(Item {
        title: plain_text(item, "title"),
        version,
        shown_version,
        minimum_system,
        critical,
        link: plain_text(item, "link"),
        enclosure,
    })
}

/// The first child element of that name: in Sparkle's namespace, or in none.
fn child<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    name: &str,
    sparkle: bool,
) -> Option<roxmltree::Node<'a, 'input>> {
    node.children().find(|child| {
        child.is_element()
            && child.tag_name().name() == name
            && if sparkle {
                child.tag_name().namespace() == Some(SPARKLE_NS)
            } else {
                child.tag_name().namespace().is_none()
            }
    })
}

/// The trimmed text of a child element in Sparkle's namespace, when it has any.
fn text_of(node: roxmltree::Node, name: &str) -> Option<String> {
    let child = child(node, name, true)?;
    let text: String = child
        .descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The trimmed text of a child element in no namespace, when it has any.
fn plain_text(node: roxmltree::Node, name: &str) -> Option<String> {
    let child = child(node, name, false)?;
    let text: String = child
        .descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}
