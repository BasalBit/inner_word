//! What a reader writes on a book.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::limits::{MAX_BOXES, MAX_PAGE, MAX_POINTS, MAX_QUOTE_CHARS, MAX_TEXT_CHARS};
use crate::manifest::is_hex;
use crate::place::{Place, share};

/// One note, as JSON:
///
/// ```json
/// {"uid":"<32 hex digits>","kind":"ink","place":{"page":3,"y":0.2,"fraction":0.01},
///  "sort":0.012,"data":{"color":"red","width":0.004,"points":[[0.1,0.2,0.5]]},
///  "quote":"","text":""}
/// ```
///
/// `data` by kind: [`Ink`], [`Marking`] (a highlight, an underline), [`TextBox`], and
/// nothing for a bookmark. `data`, `quote` and `text` may be left out. A note that was read
/// is one the library may keep: numbers are brought into their range, a quote that is too
/// long is cut, and everything else that is wrong is an error.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawNote", into = "RawNote")]
pub struct Note {
    /// The note's own name, 32 lowercase hex digits, made by the view: an undo brings the
    /// same note back.
    pub uid: String,
    /// Where it is.
    pub place: Place,
    /// Its order in the book, 0 to 1.
    pub sort: f64,
    /// What it is.
    pub written: Written,
    /// The words it marks.
    pub quote: String,
    /// What the reader wrote.
    pub text: String,
}

/// What a note is: its kind with what belongs to it.
#[derive(Clone, Debug, PartialEq)]
pub enum Written {
    /// A pencil stroke, on a page that stands still.
    Ink(Ink),
    /// Words marked with a colour.
    Highlight(Marking),
    /// Words underlined.
    Underline(Marking),
    /// A typed note, on a page or on words.
    Text(TextBox),
    /// A bookmark.
    Bookmark,
}

/// The kind of a note, as it is stored in its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteKind {
    /// `"ink"`
    Ink,
    /// `"highlight"`
    Highlight,
    /// `"underline"`
    Underline,
    /// `"text"`
    Text,
    /// `"bookmark"`
    Bookmark,
}

impl NoteKind {
    /// The value in the JSON and in the row.
    pub fn as_str(self) -> &'static str {
        match self {
            NoteKind::Ink => "ink",
            NoteKind::Highlight => "highlight",
            NoteKind::Underline => "underline",
            NoteKind::Text => "text",
            NoteKind::Bookmark => "bookmark",
        }
    }

    /// The kind a value names; `None` for any other text.
    pub fn parse(text: &str) -> Option<NoteKind> {
        [
            NoteKind::Ink,
            NoteKind::Highlight,
            NoteKind::Underline,
            NoteKind::Text,
            NoteKind::Bookmark,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == text)
    }
}

/// The colours of a note. How each looks on Paper and Night is the view's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    /// `"yellow"`
    #[default]
    Yellow,
    /// `"red"`
    Red,
    /// `"green"`
    Green,
    /// `"blue"`
    Blue,
    /// `"black"`: ink on Paper, light on Night.
    Black,
}

/// A pencil stroke: `{"color":"red","width":0.004,"points":[[x,y,p],...]}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ink {
    /// Its colour.
    pub color: Color,
    /// How wide the line is, as a share of the page's width.
    pub width: f64,
    /// Its points: across and down as shares of the page's width and height, and how hard
    /// the pencil was pressed, 0 to 1. At least one, at most
    /// [`crate::limits::MAX_POINTS`].
    pub points: Vec<[f64; 3]>,
}

/// Words marked: `{"color":"yellow","boxes":[{"page":3,"x":..,"y":..,"w":..,"h":..}]}`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marking {
    /// Its colour.
    pub color: Color,
    /// Where the words are on pages that stand still, one rectangle a line (a selection can
    /// go over the end of a page). Empty in a flowing book, whose place is the range of
    /// words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boxes: Vec<Rect>,
}

/// A typed note: `{"color":"yellow","box":{"page":3,"x":..,"y":..,"w":..,"h":..}}`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextBox {
    /// Its colour.
    pub color: Color,
    /// Where it is written on a page that stands still; none when it is a note on words.
    #[serde(default, rename = "box", skip_serializing_if = "Option::is_none")]
    pub rect: Option<Rect>,
}

/// A rectangle on a page, in shares of the page's width and height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    /// The page, from 0.
    pub page: u32,
    /// The left edge.
    pub x: f64,
    /// The upper edge.
    pub y: f64,
    /// The width.
    pub w: f64,
    /// The height.
    pub h: f64,
}

/// Why a note cannot be kept.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("this is not a note that can be kept: {0}")]
pub struct NoteError(String);

/// A bookmark has nothing of its own; what a view sends along is dropped.
#[derive(Deserialize)]
struct Nothing {}

#[derive(Serialize, Deserialize)]
struct RawNote {
    uid: String,
    kind: NoteKind,
    place: Place,
    sort: f64,
    #[serde(default)]
    data: Map<String, Value>,
    #[serde(default)]
    quote: String,
    #[serde(default)]
    text: String,
}

impl Note {
    /// What kind of note it is.
    pub fn kind(&self) -> NoteKind {
        match self.written {
            Written::Ink(_) => NoteKind::Ink,
            Written::Highlight(_) => NoteKind::Highlight,
            Written::Underline(_) => NoteKind::Underline,
            Written::Text(_) => NoteKind::Text,
            Written::Bookmark => NoteKind::Bookmark,
        }
    }

    /// Reads and checks a note as a view posts it.
    pub fn from_json(json: &str) -> Result<Note, NoteError> {
        serde_json::from_str(json).map_err(|error| NoteError(error.to_string()))
    }

    /// The note as JSON, as a view reads it.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a note is always written")
    }

    /// `data` as JSON, as its row holds it.
    pub fn data_json(&self) -> String {
        Value::Object(self.data()).to_string()
    }

    /// A note put together from the columns of its row (`place` and `data` are JSON).
    pub fn from_row(
        uid: &str,
        kind: &str,
        place: &str,
        sort: f64,
        data: &str,
        quote: &str,
        text: &str,
    ) -> Result<Note, NoteError> {
        let wrong = |error: String| NoteError(error);
        RawNote {
            uid: uid.to_owned(),
            kind: NoteKind::parse(kind)
                .ok_or_else(|| NoteError(format!("{kind:?} is not a kind of note")))?,
            place: Place::from_json(place).map_err(wrong)?,
            sort,
            data: serde_json::from_str(data).map_err(|error| NoteError(error.to_string()))?,
            quote: quote.to_owned(),
            text: text.to_owned(),
        }
        .try_into()
        .map_err(wrong)
    }

    fn data(&self) -> Map<String, Value> {
        let value = match &self.written {
            Written::Ink(ink) => serde_json::to_value(ink),
            Written::Highlight(marking) | Written::Underline(marking) => {
                serde_json::to_value(marking)
            }
            Written::Text(text) => serde_json::to_value(text),
            Written::Bookmark => Ok(Value::Object(Map::new())),
        };
        match value {
            Ok(Value::Object(map)) => map,
            _ => unreachable!("the data of a note is written as an object"),
        }
    }
}

impl TryFrom<RawNote> for Note {
    type Error = String;

    fn try_from(raw: RawNote) -> Result<Note, String> {
        if !is_hex(&raw.uid, 32) {
            return Err("the uid is not 32 lowercase hex digits".into());
        }
        if raw.text.chars().nth(MAX_TEXT_CHARS).is_some() {
            return Err(format!(
                "the text is longer than {MAX_TEXT_CHARS} characters"
            ));
        }
        let written = match raw.kind {
            NoteKind::Ink => Written::Ink(ink(read(raw.data)?)?),
            NoteKind::Highlight => Written::Highlight(marking(read(raw.data)?)?),
            NoteKind::Underline => Written::Underline(marking(read(raw.data)?)?),
            NoteKind::Text => {
                let mut text: TextBox = read(raw.data)?;
                text.rect = text.rect.map(rect).transpose()?;
                Written::Text(text)
            }
            NoteKind::Bookmark => {
                read::<Nothing>(raw.data)?;
                Written::Bookmark
            }
        };
        Ok(Note {
            uid: raw.uid,
            place: raw.place,
            sort: share(raw.sort),
            written,
            quote: cut(raw.quote),
            text: raw.text,
        })
    }
}

impl From<Note> for RawNote {
    fn from(note: Note) -> RawNote {
        RawNote {
            kind: note.kind(),
            data: note.data(),
            uid: note.uid,
            place: note.place,
            sort: note.sort,
            quote: note.quote,
            text: note.text,
        }
    }
}

fn read<T: DeserializeOwned>(data: Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(data)).map_err(|error| format!("data: {error}"))
}

fn ink(mut ink: Ink) -> Result<Ink, String> {
    if ink.points.is_empty() || ink.points.len() > MAX_POINTS {
        return Err(format!("a stroke has 1 to {MAX_POINTS} points"));
    }
    ink.width = share(ink.width);
    if ink.width == 0.0 {
        return Err("a stroke has a width".into());
    }
    for value in ink.points.iter_mut().flatten() {
        // A hundred-thousandth of a page is finer than any screen, and a third of the digits.
        *value = (share(*value) * 1e5).round() / 1e5;
    }
    Ok(ink)
}

fn marking(mut marking: Marking) -> Result<Marking, String> {
    if marking.boxes.len() > MAX_BOXES {
        return Err(format!("words are marked with at most {MAX_BOXES} boxes"));
    }
    for one in &mut marking.boxes {
        *one = rect(*one)?;
    }
    Ok(marking)
}

/// The part of `rect` that is on the page.
fn rect(rect: Rect) -> Result<Rect, String> {
    if rect.page > MAX_PAGE {
        return Err(format!("{} is not the number of a page", rect.page));
    }
    let (x, y) = (share(rect.x), share(rect.y));
    Ok(Rect {
        page: rect.page,
        x,
        y,
        w: share(rect.w).min(1.0 - x),
        h: share(rect.h).min(1.0 - y),
    })
}

/// The first [`MAX_QUOTE_CHARS`] characters.
fn cut(mut quote: String) -> String {
    if let Some((at, _)) = quote.char_indices().nth(MAX_QUOTE_CHARS) {
        quote.truncate(at);
        quote.push('…');
    }
    quote
}
