//! How books are shown: one set for every book, changed in the page's "How the book looks" and
//! by the zoom, kept by the app.

use serde::{Deserialize, Serialize};

/// The settings as the page knows them. The app keeps [`Settings::to_json`] and gives it back
/// when a book opens; what it cannot read any more is what it was at the start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// A flowing book page by page, or as one long column.
    pub flow: Flow,
    /// Columns side by side while it goes by pages: 1 or 2.
    pub columns: u8,
    /// The size of a flowing book's text in percent, 50 to 400.
    pub size: u16,
    /// The letters of a flowing book.
    pub font: Font,
    /// The spacing of its lines, 1 to 3 times the letters; `None`: the book's own.
    pub line: Option<f64>,
    /// Whether the pages of a PDF or a comic are dimmed in the dark theme.
    pub dim: bool,
    /// The size of pages that stand still.
    pub zoom: Zoom,
    /// The colour of the pencil and of typed notes.
    pub ink: Color,
    /// The colour of the marker.
    pub mark: Color,
    /// The width of the pencil's line.
    pub width: Width,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            flow: Flow::Pages,
            columns: 1,
            size: 100,
            font: Font::Book,
            line: None,
            dim: true,
            zoom: Zoom::Fit(Fit::Auto),
            ink: Color::Red,
            mark: Color::Yellow,
            width: Width::Thin,
        }
    }
}

/// See [`Settings::flow`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Flow {
    Pages,
    Scroll,
}

/// See [`Settings::font`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Font {
    /// The book's own.
    Book,
    Charter,
    /// The Mac's.
    System,
}

/// See [`Settings::zoom`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Zoom {
    /// Follows the window.
    Fit(Fit),
    /// In percent, 10 to 600; 100 is a point of the page to a pixel of the window.
    Percent(u16),
}

/// See [`Zoom::Fit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// As wide as is comfortable to read.
    Auto,
    Width,
    Page,
}

/// The five colours of notes, named as `innerword_book::note::Color` names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Yellow,
    Red,
    Green,
    Blue,
    Black,
}

impl Color {
    /// All of them in the order of the page's keys `1` to `5`.
    pub const ALL: [Color; 5] = [
        Color::Yellow,
        Color::Red,
        Color::Green,
        Color::Blue,
        Color::Black,
    ];
}

/// See [`Settings::width`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Width {
    Thin,
    Thick,
}

impl Settings {
    /// Reads what [`Settings::to_json`] wrote, or what the page posted.
    pub fn from_json(json: &str) -> Result<Settings, String> {
        if !json.trim_start().starts_with('{') {
            return Err("the settings are an object".to_string());
        }
        let settings: Settings = serde_json::from_str(json).map_err(|error| error.to_string())?;
        settings.check()?;
        Ok(settings)
    }

    /// The text the app keeps and the page is given.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        let wrong = |what: &str| Err(format!("{what} is not one the reader has"));
        if !(1..=2).contains(&self.columns) {
            return wrong("columns");
        }
        if !(50..=400).contains(&self.size) {
            return wrong("size");
        }
        if self.line.is_some_and(|line| !(1.0..=3.0).contains(&line)) {
            return wrong("line");
        }
        if matches!(self.zoom, Zoom::Percent(percent) if !(10..=600).contains(&percent)) {
            return wrong("zoom");
        }
        Ok(())
    }
}
