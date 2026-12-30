//! What the page is given when it loads.

use serde::Serialize;
use serde_json::value::RawValue;

use crate::Settings;

/// The look of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Paper,
    Night,
}

/// A book as the page opens it, served as [`crate::BOOK_JSON`]. The place and the notes are the
/// JSON of `innerword_book` (`Place::to_json`, `Note::to_json`).
#[derive(Clone, Debug)]
pub struct Opening<'a> {
    /// `innerword_book::BookKind::as_str`.
    pub kind: &'a str,
    /// The title the library shows.
    pub title: &'a str,
    pub authors: &'a [String],
    /// The name of the file; its ending says what is in a zip.
    pub name: &'a str,
    /// The length of the file in bytes.
    pub len: u64,
    /// Where the reader was; `None`: the beginning.
    pub place: Option<&'a str>,
    /// The furthest they read.
    pub furthest: Option<&'a str>,
    pub notes: &'a [String],
    pub settings: &'a Settings,
    pub theme: Theme,
}

#[derive(Serialize)]
struct Book<'a> {
    kind: &'a str,
    title: &'a str,
    authors: &'a [String],
    name: &'a str,
    len: u64,
}

#[derive(Serialize)]
struct Whole<'a> {
    book: Book<'a>,
    place: Option<&'a RawValue>,
    furthest: Option<&'a RawValue>,
    notes: Vec<&'a RawValue>,
    settings: &'a Settings,
    theme: Theme,
}

impl Opening<'_> {
    /// The text of `book.json`. A place or a note that is not JSON is left out: a book opens
    /// with what can be read of what was kept.
    pub fn to_json(&self) -> String {
        fn raw(json: &str) -> Option<&RawValue> {
            serde_json::from_str(json).ok()
        }
        serde_json::to_string(&Whole {
            book: Book {
                kind: self.kind,
                title: self.title,
                authors: self.authors,
                name: self.name,
                len: self.len,
            },
            place: self.place.and_then(raw),
            furthest: self.furthest.and_then(raw),
            notes: self.notes.iter().filter_map(|note| raw(note)).collect(),
            settings: self.settings,
            theme: self.theme,
        })
        .unwrap_or_else(|_| "{}".to_string())
    }
}
