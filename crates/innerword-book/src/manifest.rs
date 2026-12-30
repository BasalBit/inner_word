//! The content of a book's row in the library.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::limits::MAX_BOOK_BYTES;

/// What the `format` field of every manifest says.
const FORMAT: &str = "innerword-book";

/// The version this crate writes. One that is newer is refused.
const VERSION: u32 = 1;

/// What kind of file a book is, told by its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BookKind {
    /// A PDF.
    Pdf,
    /// An EPUB, version 2 or 3.
    Epub,
    /// A Kindle book: MOBI, AZW or AZW3 (KF8).
    Mobi,
    /// An FB2, plain XML.
    Fb2,
    /// An FB2 in a ZIP archive (`.fb2.zip`, `.fbz`).
    Fbz,
    /// A comic: pictures in a ZIP archive.
    Cbz,
}

impl BookKind {
    /// The value in the manifest: `"pdf"`, `"epub"`, `"mobi"`, `"fb2"`, `"fbz"` or `"cbz"`.
    pub fn as_str(self) -> &'static str {
        match self {
            BookKind::Pdf => "pdf",
            BookKind::Epub => "epub",
            BookKind::Mobi => "mobi",
            BookKind::Fb2 => "fb2",
            BookKind::Fbz => "fbz",
            BookKind::Cbz => "cbz",
        }
    }

    /// What a reader calls the format: `"PDF"`, `"EPUB"`, `"Kindle"`, `"FB2"` or `"CBZ"`.
    pub fn label(self) -> &'static str {
        match self {
            BookKind::Pdf => "PDF",
            BookKind::Epub => "EPUB",
            BookKind::Mobi => "Kindle",
            BookKind::Fb2 | BookKind::Fbz => "FB2",
            BookKind::Cbz => "CBZ",
        }
    }

    /// The media type the file is served as.
    pub fn media_type(self) -> &'static str {
        match self {
            BookKind::Pdf => "application/pdf",
            BookKind::Epub => "application/epub+zip",
            BookKind::Mobi => "application/x-mobipocket-ebook",
            BookKind::Fb2 => "application/x-fictionbook+xml",
            BookKind::Fbz => "application/x-zip-compressed-fb2",
            BookKind::Cbz => "application/vnd.comicbook+zip",
        }
    }
}

/// One piece of a book's file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// The name of its stored bytes: 32 lowercase hex digits, the first half of their
    /// SHA-256 (`innerword_store::FileId`). The store reads this key: it keeps its name.
    pub file: String,
    /// How many bytes it has: `part` of the manifest for all but the last.
    pub len: u64,
}

/// A book as the library keeps it: what the file is, which pieces it is made of, and what
/// it says about itself. Written once, at the import; what the reader does with the book is
/// kept beside it ([`crate::Place`], [`crate::Note`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    format: String,
    version: u32,
    /// What kind of file it is.
    pub kind: BookKind,
    /// The name the file had.
    pub name: String,
    /// How many bytes the file has.
    pub len: u64,
    /// The SHA-256 of the whole file, 64 lowercase hex digits: by it a file the library has
    /// already is known.
    pub sha256: String,
    /// The size of every piece but the last.
    pub part: u64,
    /// The pieces, in order.
    pub parts: Vec<Part>,
    /// The title: the book's own, else the file's name without its ending.
    pub title: String,
    /// Who wrote it, as far as the file says.
    #[serde(default)]
    pub authors: Vec<String>,
    /// The language the file says it is in (`"en"`), as it is written there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Fields this version does not know, kept.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// Why a stored manifest cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// Not the JSON of a manifest.
    #[error("the record of this book cannot be read: {0}")]
    Json(#[from] serde_json::Error),
    /// Written by a newer version of the app.
    #[error("this book was added by a newer version of Inner Word")]
    TooNew,
    /// Its fields do not agree with each other.
    #[error("the record of this book is not whole: {0}")]
    Broken(&'static str),
}

/// What [`Manifest::new`] is made of, beside the parts.
pub(crate) struct About {
    pub(crate) kind: BookKind,
    pub(crate) name: String,
    pub(crate) len: u64,
    pub(crate) sha256: String,
    pub(crate) title: String,
    pub(crate) authors: Vec<String>,
    pub(crate) language: Option<String>,
}

impl Manifest {
    pub(crate) fn made(about: About, part: u64, parts: Vec<Part>) -> Manifest {
        Manifest {
            format: FORMAT.to_owned(),
            version: VERSION,
            kind: about.kind,
            name: about.name,
            len: about.len,
            sha256: about.sha256,
            part,
            parts,
            title: about.title,
            authors: about.authors,
            language: about.language,
            other: Map::new(),
        }
    }

    /// Reads a stored manifest and checks that its pieces make up the file it names, so that
    /// [`Manifest::part_of`] can be believed.
    pub fn from_json(json: &str) -> Result<Manifest, ManifestError> {
        /// Read first: a newer version may have changed everything else.
        #[derive(Deserialize)]
        struct Head {
            format: String,
            version: u32,
        }
        let head: Head = serde_json::from_str(json)?;
        if head.format != FORMAT {
            return Err(ManifestError::Broken("it is not the record of a book"));
        }
        if head.version > VERSION {
            return Err(ManifestError::TooNew);
        }
        let manifest: Manifest = serde_json::from_str(json)?;
        manifest.check().map_err(ManifestError::Broken)?;
        Ok(manifest)
    }

    fn check(&self) -> Result<(), &'static str> {
        let Some((last, whole)) = self.parts.split_last() else {
            return Err("it has no pieces");
        };
        if self.len > MAX_BOOK_BYTES {
            return Err("it is too large");
        }
        if self.part == 0 || last.len == 0 || last.len > self.part {
            return Err("the size of a piece is wrong");
        }
        if whole.iter().any(|part| part.len != self.part) {
            return Err("the size of a piece is wrong");
        }
        // Neither can overflow: every piece is at most `part`, which is checked against the
        // whole first.
        let before = self.part.checked_mul(whole.len() as u64);
        if before.and_then(|before| before.checked_add(last.len)) != Some(self.len) {
            return Err("its pieces are not as long as the file");
        }
        if !self.parts.iter().all(|part| is_hex(&part.file, 32)) || !is_hex(&self.sha256, 64) {
            return Err("the name of a piece is wrong");
        }
        Ok(())
    }

    /// The manifest as JSON, as it is stored.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a manifest is always written")
    }

    /// The piece that has the byte at `offset`, and how far into the piece that byte is.
    /// `None` past the end.
    pub fn part_of(&self, offset: u64) -> Option<(usize, u64)> {
        (offset < self.len).then(|| ((offset / self.part) as usize, offset % self.part))
    }
}

/// Whether `text` is exactly `digits` lowercase hex digits.
pub(crate) fn is_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
