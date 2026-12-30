//! What the app asks the page (`docs/books-design.md`, section 5, "Calls into the page").
//!
//! A [`Call`] has a body for `innerword_web::WebPage::call_async` ([`Call::body`]: an async
//! function body that WebKit runs with one argument, `arg`, and whose promise it awaits) and the
//! JSON text of that argument ([`Call::argument`]). The page answers JSON text, which
//! [`answer`] reads: `{"ok":true,…}`, or `{"ok":false,"why":"…"}` when it could
//! not. Before the page posted `ready` it answers every call but [`Call::Collect`] and
//! [`Call::Theme`] that way.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use serde_json::value::RawValue;

use crate::bridge::{self, Message, Tab, Tool};
use crate::settings::Color;
use crate::{Settings, Theme};

/// One call. A `place` is the JSON of an `innerword_book::Place`, a `uid` a note's.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// Everything the app was not told yet, answered at once: a note half typed and a line half
    /// drawn are finished first. -> [`Collected`], through [`collected`].
    Collect,
    /// Goes to a place to look at it; [`Call::Back`] comes back.
    Go {
        place: String,
    },
    /// A page on, or back.
    Turn(Turn),
    /// Back to where the last jump began. -> [`Went`]
    Back,
    /// To the furthest place read. -> [`Went`]
    Furthest,
    /// -> [`Chosen`]: the pencil is not to be had in a book whose lines move.
    Tool(Tool),
    /// The colour of the tool in hand.
    Color(Color),
    /// A note on the selected words, else where the reader is, opened for typing.
    NoteHere,
    /// Puts a bookmark on the page, or takes the one there away. -> [`Bookmarked`]
    Bookmark,
    /// Marks the selected words, or the ones the find stands on. -> [`Marked`]
    Mark {
        kind: MarkKind,
        color: Option<Color>,
    },
    /// -> [`Changed`]
    Undo,
    /// -> [`Changed`]
    Redo,
    /// The pages, or the text of a flowing book. -> [`Zoomed`]
    Zoom(ZoomTo),
    /// The next (or the one before) place of the words; an empty query ends the find.
    /// -> [`FindAnswer`]
    Find {
        query: String,
        backwards: bool,
        case: bool,
    },
    /// Opens a list beside the book, or closes it.
    Side(Option<Tab>),
    Theme(Theme),
    /// What books look like was changed elsewhere; nothing is posted back.
    Settings(Settings),
    /// Goes to a note and shows which it is.
    GotoNote {
        uid: String,
    },
    /// Goes to a note and opens it for typing.
    EditNote {
        uid: String,
    },
    DeleteNote {
        uid: String,
    },
}

/// See [`Call::Turn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Next,
    Previous,
    /// As the arrow keys: a book that is read from right to left goes on to the left.
    Left,
    Right,
}

/// See [`Call::Mark`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Highlight,
    Underline,
}

/// See [`Call::Zoom`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomTo {
    In,
    Out,
    Actual,
    /// The width of the window; a flowing book has no such size.
    Width,
    /// The whole page, likewise.
    Page,
    Percent(u16),
}

impl Call {
    /// The name the page knows it by.
    pub fn name(&self) -> &'static str {
        match self {
            Call::Collect => "collect",
            Call::Go { .. } => "go",
            Call::Turn(_) => "turn",
            Call::Back => "back",
            Call::Furthest => "furthest",
            Call::Tool(_) => "tool",
            Call::Color(_) => "color",
            Call::NoteHere => "note_here",
            Call::Bookmark => "bookmark",
            Call::Mark { .. } => "mark",
            Call::Undo => "undo",
            Call::Redo => "redo",
            Call::Zoom(_) => "zoom",
            Call::Find { .. } => "find",
            Call::Side(_) => "side",
            Call::Theme(_) => "theme",
            Call::Settings(_) => "settings",
            Call::GotoNote { .. } => "goto_note",
            Call::EditNote { .. } => "edit_note",
            Call::DeleteNote { .. } => "delete_note",
        }
    }

    /// The body of the async function WebKit runs.
    pub fn body(&self) -> String {
        format!(
            "return await window.{}.call(\"{}\", arg);",
            crate::BRIDGE_NAME,
            self.name()
        )
    }

    /// The JSON text of the argument.
    pub fn argument(&self) -> String {
        match self {
            Call::Go { place } => {
                let place: Option<&RawValue> = serde_json::from_str(place).ok();
                json!({ "place": place }).to_string()
            }
            Call::Turn(turn) => match turn {
                Turn::Next => json!({ "by": 1 }),
                Turn::Previous => json!({ "by": -1 }),
                Turn::Left => json!({ "to": "left" }),
                Turn::Right => json!({ "to": "right" }),
            }
            .to_string(),
            Call::Tool(tool) => json!({ "name": tool }).to_string(),
            Call::Color(color) => json!({ "name": color }).to_string(),
            Call::Mark { kind, color } => {
                let kind = match kind {
                    MarkKind::Highlight => "highlight",
                    MarkKind::Underline => "underline",
                };
                match color {
                    Some(color) => json!({ "kind": kind, "color": color }),
                    None => json!({ "kind": kind }),
                }
                .to_string()
            }
            Call::Zoom(to) => match to {
                ZoomTo::In => json!({ "to": "in" }),
                ZoomTo::Out => json!({ "to": "out" }),
                ZoomTo::Actual => json!({ "to": "actual" }),
                ZoomTo::Width => json!({ "to": "width" }),
                ZoomTo::Page => json!({ "to": "page" }),
                ZoomTo::Percent(percent) => json!({ "percent": percent }),
            }
            .to_string(),
            Call::Find {
                query,
                backwards,
                case,
            } => json!({ "query": query, "next": if *backwards { -1 } else { 1 }, "case": case })
                .to_string(),
            Call::Side(tab) => json!({ "tab": tab }).to_string(),
            Call::Theme(theme) => json!({ "theme": theme }).to_string(),
            Call::Settings(settings) => json!({ "settings": settings }).to_string(),
            Call::GotoNote { uid } | Call::EditNote { uid } | Call::DeleteNote { uid } => {
                json!({ "uid": uid }).to_string()
            }
            Call::Collect
            | Call::Back
            | Call::Furthest
            | Call::NoteHere
            | Call::Bookmark
            | Call::Undo
            | Call::Redo => "{}".to_string(),
        }
    }
}

/// See [`Call::Back`] and [`Call::Furthest`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Went {
    pub went: bool,
}

/// See [`Call::Tool`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Chosen {
    /// The tool that is in hand now.
    pub tool: Tool,
    /// Why it is not the one that was asked for (the page says it too).
    #[serde(default)]
    pub why: Option<String>,
}

/// See [`Call::Bookmark`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Bookmarked {
    pub bookmarked: bool,
}

/// See [`Call::Mark`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Marked {
    /// `false`: no words were selected or found.
    pub marked: bool,
    #[serde(default)]
    pub uid: Option<String>,
}

/// See [`Call::Undo`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Changed {
    /// How many notes came back, went or changed; 0: there was nothing to undo.
    pub changed: u32,
}

/// See [`Call::Zoom`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Zoomed {
    pub percent: u32,
}

/// See [`Call::Find`]. In a long PDF the numbers grow afterwards: the status has them.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct FindAnswer {
    pub found: bool,
    pub current: u32,
    pub total: u32,
}

#[derive(Deserialize)]
struct Answered {
    ok: bool,
    #[serde(default)]
    why: Option<String>,
}

/// Reads the answer of a call; the page's own reason when it could not do it.
pub fn answer<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    let cannot = |error| format!("the reader's answer cannot be read: {error}");
    let answered: Answered = serde_json::from_str(text).map_err(cannot)?;
    if !answered.ok {
        return Err(answered
            .why
            .unwrap_or_else(|| "the reader did not say why".to_string()));
    }
    serde_json::from_str(text).map_err(cannot)
}

/// Whether a call with nothing to answer was done.
pub fn done(text: &str) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Nothing {}
    answer::<Nothing>(text).map(|Nothing {}| ())
}

/// The messages of a [`Call::Collect`], in the order they were made: each is what the page would
/// have posted, and is to be taken the same way. One that cannot be read is told of beside the
/// others and takes none of them with it.
#[derive(Debug, Default)]
pub struct Collected {
    pub messages: Vec<Message>,
    pub unread: Vec<String>,
}

/// Reads the answer of a [`Call::Collect`].
pub fn collected(text: &str) -> Result<Collected, String> {
    #[derive(Deserialize)]
    struct Raw {
        messages: Vec<Box<RawValue>>,
    }
    let raw: Raw = answer(text)?;
    let mut collected = Collected::default();
    for message in &raw.messages {
        match bridge::parse(message.get()) {
            Ok(message) => collected.messages.push(message),
            Err(why) => collected.unread.push(why),
        }
    }
    Ok(collected)
}
