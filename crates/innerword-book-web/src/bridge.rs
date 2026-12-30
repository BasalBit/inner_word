//! The bridge: what the page posts (`docs/books-design.md`, section 5, "Messages to the app").
//!
//! Every message is one JSON string posted to the view's one script message handler,
//! [`crate::BRIDGE_NAME`], with `"v": 1` and a `"kind"`. The app reads it with [`parse`]; one it
//! cannot read is dropped and logged. Nothing a message says is ever run, opened, or taken as a
//! command: the worst one can do is say a place or a note of this one book.
//!
//! The place and the note stay raw JSON ([`RawValue`]): `innerword_book`'s `Place::from_json` and
//! `Note::from_json` read them and refuse what is not one.

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::Settings;

/// The longest message the view takes. The longest a page posts is a note with 100,000 letters.
pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
/// The version of the messages (`"v"`).
pub const VERSION: u64 = 1;

/// The most a title, a label or a sentence of the page's may be long, in characters; what is
/// longer is cut.
const MAX_WORDS: usize = 500;
const MAX_AUTHORS: usize = 20;

/// One message of the page.
#[derive(Debug)]
pub enum Message {
    /// The book is on the screen (after every load).
    Ready(Ready),
    /// Where the reader is, a moment after they moved.
    Place(Placed),
    /// A note was made or changed: this is all of it.
    Note { rev: u64, note: Box<RawValue> },
    /// A note was deleted.
    NoteGone { rev: u64, uid: String },
    /// How books are shown was changed in the page.
    Settings(Settings),
    /// What the page is doing, whenever it changes.
    Status(Status),
    /// The list of shortcuts is wanted.
    Help,
    /// The book cannot be shown; the page says so itself.
    Error { code: ErrorCode, message: String },
}

/// See [`Message::Ready`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    pub layout: Layout,
    /// How many pages, of a [`Layout::Fixed`] book; else 0.
    pub pages: u32,
    /// What the file itself says; may be empty.
    pub title: String,
    pub authors: Vec<String>,
}

/// Whether the pages of a book stand still.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// A PDF, a comic, an EPUB with fixed pages: they can be drawn on.
    Fixed,
    /// The lines follow the window and the size of the text.
    Flowing,
}

/// See [`Message::Place`].
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    pub rev: u64,
    /// The JSON of an `innerword_book::Place`.
    pub place: Box<RawValue>,
    /// How much of the book lies before it, 0 to 1.
    pub fraction: f64,
    /// "Page 12 of 340", or the chapter; may be empty.
    pub label: String,
    pub by: By,
}

/// How the reader came to a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    /// They read on to it: it counts for how far they are.
    Reading,
    /// A link, the contents, a note or the find took them there to look.
    Jump,
}

/// See [`Message::Status`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub rev: u64,
    pub tool: Tool,
    /// A line is being drawn, or something is held.
    pub pointer_down: bool,
    /// A note is being typed.
    pub editing: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Where [`crate::calls::Call::Back`] goes ("page 12"), or `None`.
    pub back: Option<String>,
    /// Whether words are selected.
    pub selection: bool,
    /// The size of the pages or of the text, in percent.
    pub zoom: u32,
    /// The find, while there is one.
    pub find: Option<Found>,
    /// The list that is open beside the book.
    pub side: Option<Tab>,
}

/// Which of how many words the find stands on; both grow while a long book is searched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Found {
    pub current: u32,
    pub total: u32,
}

/// The tools of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Read,
    Pencil,
    Highlighter,
    Write,
    Eraser,
}

/// The lists beside the book.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tab {
    Contents,
    Notes,
    Bookmarks,
}

/// Why a book is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// A PDF that asks for one.
    Password,
    Damaged,
    /// Protected against copying, or a format that turned out to be another one.
    Unsupported,
    /// This macOS's WebKit cannot run the reader.
    OldWebkit,
}

#[derive(Deserialize)]
struct Head {
    v: u64,
    kind: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct NoteBody {
    rev: u64,
    note: Box<RawValue>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GoneBody {
    rev: u64,
    uid: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ErrorBody {
    code: ErrorCode,
    message: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

/// A message's own fields: everything but the two every message has.
fn body<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    // The fields are taken out by their text, so that a raw value stays as it was written.
    let mut fields: Fields = serde_json::from_str(text).map_err(|error| error.to_string())?;
    fields.0.retain(|(name, _)| name != "v" && name != "kind");
    let own = fields
        .0
        .iter()
        .map(|(name, value)| format!("{}:{}", serde_json::Value::from(name.as_str()), value.get()))
        .collect::<Vec<_>>()
        .join(",");
    serde_json::from_str(&format!("{{{own}}}")).map_err(|error| error.to_string())
}

/// The fields of an object in the order they were written, one named twice refused.
struct Fields(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Fields, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Fields;
            fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                out.write_str("an object")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Fields, M::Error> {
                let mut fields: Vec<(String, Box<RawValue>)> = Vec::new();
                while let Some((name, value)) = map.next_entry::<String, Box<RawValue>>()? {
                    if fields.iter().any(|(known, _)| *known == name) {
                        return Err(serde::de::Error::custom("a field is named twice"));
                    }
                    fields.push((name, value));
                }
                Ok(Fields(fields))
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

/// Reads one message. The error says what is wrong with it, for the log; it quotes nothing of
/// the book beyond a name serde does not know.
pub fn parse(text: &str) -> Result<Message, String> {
    if text.len() > MAX_MESSAGE_BYTES {
        return Err(format!("a message of {} bytes", text.len()));
    }
    let head: Head = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if head.v != VERSION {
        return Err(format!("a message of version {}", head.v));
    }
    let named = |error: String| format!("{}: {error}", head.kind);
    Ok(match head.kind.as_str() {
        "ready" => {
            let mut ready: Ready = body(text).map_err(named)?;
            cut(&mut ready.title);
            ready.authors.truncate(MAX_AUTHORS);
            ready.authors.iter_mut().for_each(cut);
            Message::Ready(ready)
        }
        "place" => {
            let mut placed: Placed = body(text).map_err(named)?;
            if !(0.0..=1.0).contains(&placed.fraction) {
                return Err("place: a fraction is from 0 to 1".to_string());
            }
            cut(&mut placed.label);
            Message::Place(placed)
        }
        "note" => {
            let NoteBody { rev, note } = body(text).map_err(named)?;
            Message::Note { rev, note }
        }
        "note_gone" => {
            let GoneBody { rev, uid } = body(text).map_err(named)?;
            if !is_uid(&uid) {
                return Err("note_gone: that is not the uid of a note".to_string());
            }
            Message::NoteGone { rev, uid }
        }
        "settings" => {
            let settings: Settings = body(text).map_err(named)?;
            settings.check().map_err(named)?;
            Message::Settings(settings)
        }
        "status" => {
            let mut status: Status = body(text).map_err(named)?;
            if let Some(back) = &mut status.back {
                cut(back);
            }
            Message::Status(status)
        }
        "help" => {
            let Nothing {} = body(text).map_err(named)?;
            Message::Help
        }
        "error" => {
            let ErrorBody { code, mut message } = body(text).map_err(named)?;
            cut(&mut message);
            Message::Error { code, message }
        }
        _ => return Err("a message of a kind nobody knows".to_string()),
    })
}

/// 32 lowercase hex digits, as `innerword_book::Note::uid`.
fn is_uid(text: &str) -> bool {
    text.len() == 32
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// One line, and not longer than what is shown.
fn cut(words: &mut String) {
    *words = words
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_WORDS)
        .collect::<String>()
        .trim()
        .to_string();
}

impl Message {
    /// The message as the page posts it. For the engine that stands in for WebKit in tests.
    pub fn to_json(&self) -> String {
        let (kind, own) = match self {
            Message::Ready(ready) => ("ready", serde_json::to_string(ready)),
            Message::Place(placed) => ("place", serde_json::to_string(placed)),
            Message::Note { rev, note } => (
                "note",
                serde_json::to_string(&NoteBody {
                    rev: *rev,
                    note: note.clone(),
                }),
            ),
            Message::NoteGone { rev, uid } => (
                "note_gone",
                serde_json::to_string(&GoneBody {
                    rev: *rev,
                    uid: uid.clone(),
                }),
            ),
            Message::Settings(settings) => ("settings", serde_json::to_string(settings)),
            Message::Status(status) => ("status", serde_json::to_string(status)),
            Message::Help => ("help", Ok("{}".to_string())),
            Message::Error { code, message } => (
                "error",
                serde_json::to_string(&ErrorBody {
                    code: *code,
                    message: message.clone(),
                }),
            ),
        };
        let own = own.unwrap_or_else(|_| "{}".to_string());
        let comma = if own == "{}" { "" } else { "," };
        format!(r#"{{"v":{VERSION},"kind":"{kind}"{comma}{}"#, &own[1..])
    }
}
