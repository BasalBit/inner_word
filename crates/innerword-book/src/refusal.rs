//! Why a file is no book that can be read here.

/// Why [`crate::sniff`] or [`crate::Pieces`] refused a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The book has copy protection (Kindle, Adobe, Apple, Readium): only the shop's own
    /// app opens it.
    Protected,
    /// The book asks for a password.
    Password,
    /// A format of books that is not read here.
    Unsupported(Unsupported),
    /// Nothing that looks like a book.
    NotABook,
    /// The file has the marks of a book of this kind, and what must follow them is not
    /// there: it is cut off or damaged.
    Damaged,
    /// Nothing in it.
    Empty,
    /// More than [`crate::limits::MAX_BOOK_BYTES`].
    TooLarge,
    /// The file could not be read, with what the system said.
    Unreadable(String),
}

/// A format of books that is not read here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// Amazon's newer format (KFX).
    Kfx,
    /// Amazon's Topaz (AZW1, TPZ).
    Topaz,
    /// A comic as a RAR archive (CBR).
    Cbr,
    /// A comic as a 7-Zip archive (CB7).
    Cb7,
    /// DjVu.
    Djvu,
}

impl Refusal {
    /// One sentence for the reader about the file `name`.
    pub fn sentence(&self, name: &str) -> String {
        match self {
            Refusal::Protected => format!(
                "“{name}” has copy protection, so it opens only in the app of the shop it came from."
            ),
            Refusal::Password => format!(
                "“{name}” is locked with a password. Save a copy without the password and import that."
            ),
            Refusal::Unsupported(Unsupported::Kfx) => format!(
                "“{name}” is a Kindle book in the KFX format, which cannot be read here. EPUB, AZW3 and MOBI can."
            ),
            Refusal::Unsupported(Unsupported::Topaz) => format!(
                "“{name}” is a Kindle book in the old Topaz format, which cannot be read here. EPUB, AZW3 and MOBI can."
            ),
            Refusal::Unsupported(Unsupported::Cbr) => format!(
                "“{name}” is a RAR archive (CBR), which cannot be read here. A comic as a ZIP archive (CBZ) can."
            ),
            Refusal::Unsupported(Unsupported::Cb7) => format!(
                "“{name}” is a 7-Zip archive (CB7), which cannot be read here. A comic as a ZIP archive (CBZ) can."
            ),
            Refusal::Unsupported(Unsupported::Djvu) => format!(
                "“{name}” is a DjVu file, which cannot be read here. Convert it to a PDF and import that."
            ),
            Refusal::NotABook => format!(
                "“{name}” is not a book that can be read here: PDF, EPUB, MOBI, AZW3, FB2 and CBZ can."
            ),
            Refusal::Damaged => format!("“{name}” is damaged or not complete."),
            Refusal::Empty => format!("“{name}” is empty."),
            Refusal::TooLarge => format!("“{name}” is larger than 1 GB, the most a book can have."),
            Refusal::Unreadable(why) => format!("“{name}” could not be read: {why}."),
        }
    }
}

impl From<std::io::Error> for Refusal {
    fn from(error: std::io::Error) -> Refusal {
        Refusal::Unreadable(error.to_string())
    }
}
