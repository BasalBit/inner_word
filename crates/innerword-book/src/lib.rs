//! Books for Inner Word: the file somebody reads, and what the library knows about it.
//!
//! A book is a library item of kind `book` (`docs/books-design.md`): a PDF, an EPUB, a
//! Kindle or FB2 book or a comic archive, kept byte for byte. This crate is the part
//! without a window and without a database:
//!
//! - [`sniff`]: what a file is, by its bytes and never by its name, with its title, authors
//!   and language where it says them, or why it is no book that can be read here
//!   ([`Refusal`]). A file is untrusted: every read has a cap, no size it names is believed.
//! - [`Manifest`]: the content of a book's row, the JSON that names the pieces of the file
//!   (`"file":"<32 hex digits>"`, the token the store reads: the key must keep its name).
//! - [`Pieces`]: the file cut into pieces of [`limits::PART_BYTES`] as it is read, and
//!   [`write_out`], which puts them together again. A book never stands in memory whole.
//! - [`Place`]: where a reader is. [`Note`]: one thing written on a book (a pencil stroke, a
//!   highlight, an underline, a typed note, a bookmark). What a view posts is checked when
//!   it is read ([`Note::from_json`]), so a value of these types is always one the library
//!   may keep.
//! - [`notes_as_markdown`]: the notes of a book as a text.

#![warn(missing_docs)]

mod manifest;
mod markdown;
mod note;
mod pieces;
mod place;
mod refusal;
mod sniff;
mod xml;
mod zip;

pub mod limits;

pub use manifest::{BookKind, Manifest, ManifestError, Part};
pub use markdown::notes_as_markdown;
pub use note::{Color, Ink, Marking, Note, NoteError, NoteKind, Rect, TextBox, Written};
pub use pieces::{Piece, Pieces, Stopped, WriteOutError, write_out};
pub use place::{Place, Spot};
pub use refusal::{Refusal, Unsupported};
pub use sniff::{Sniffed, sniff};
