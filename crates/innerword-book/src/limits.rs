//! How large things may be.

/// The largest book: 1 GB.
pub const MAX_BOOK_BYTES: u64 = 1024 * 1024 * 1024;

/// The size of a piece of a book, all but the last: 8 MB. Each is stored in a transaction
/// of its own, so no save waits for more than one.
pub const PART_BYTES: usize = 8 * 1024 * 1024;

/// The most points of one pencil stroke; a longer one is two notes.
pub const MAX_POINTS: usize = 4_000;

/// The most rectangles of one highlight or underline (one a line of the marked words).
pub const MAX_BOXES: usize = 2_000;

/// The most characters kept of the words a note marks; longer ones are cut there.
pub const MAX_QUOTE_CHARS: usize = 10_000;

/// The most characters a reader writes in one note.
pub const MAX_TEXT_CHARS: usize = 100_000;

/// The longest place in a flowing book (an EPUB CFI), in bytes.
pub const MAX_CFI_BYTES: usize = 4_096;

/// The largest number of a page, from 0.
pub const MAX_PAGE: u32 = 999_999;

/// The most bytes read of an EPUB's package file (the OPF).
pub(crate) const MAX_OPF_BYTES: u64 = 4 * 1024 * 1024;

/// The most bytes read of another XML file: FB2's description, `container.xml`,
/// `encryption.xml`, `ComicInfo.xml`.
pub(crate) const MAX_XML_BYTES: u64 = 1024 * 1024;

/// The most characters kept of a title, an author's name or a language.
pub(crate) const MAX_NAME_CHARS: usize = 500;

/// The most authors kept.
pub(crate) const MAX_AUTHORS: usize = 50;
