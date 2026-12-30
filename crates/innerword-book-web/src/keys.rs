//! The keys the reader acts on inside its page (`docs/books-design.md`, section 7).
//!
//! They are the page's own: it takes them as they are pressed, and none is a binding of the
//! app. **None has `cmd`**: every chord with it is the app's, and the page leaves it alone. The
//! app shows them in its list of shortcuts, under "In a book".
//!
//! `web/src/keys.json` is the same list with what each key does in the page; a test holds the
//! two equal.

/// One thing the page does, and the keys that do it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReaderKey {
    /// GPUI keystroke text in its normal form, the key to show first.
    pub keys: &'static [&'static str],
    /// What it does, as the list of shortcuts says it.
    pub what: &'static str,
}

const fn key(keys: &'static [&'static str], what: &'static str) -> ReaderKey {
    ReaderKey { keys, what }
}

/// Every key the page acts on while nothing is being typed in it.
pub const READER_KEYS: &[ReaderKey] = &[
    key(&["right"], "Page to the right"),
    key(&["left"], "Page to the left"),
    key(&["down"], "A few lines down"),
    key(&["up"], "A few lines up"),
    key(&["space", "pagedown"], "Next page"),
    key(&["shift-space", "pageup"], "Previous page"),
    key(&["home"], "Beginning of the book"),
    key(&["end"], "End of the book"),
    key(&["v"], "Read"),
    key(&["p"], "Pencil"),
    key(&["h"], "Highlighter"),
    key(&["t"], "Write"),
    key(&["e"], "Eraser"),
    key(&["1"], "Yellow"),
    key(&["2"], "Red"),
    key(&["3"], "Green"),
    key(&["4"], "Blue"),
    key(&["5"], "Black"),
    key(&["["], "Thin line"),
    key(&["]"], "Thick line"),
    key(&["u"], "Underline the selected words"),
    key(&["n"], "Write a note here"),
    key(&["b"], "Add or remove a bookmark"),
    key(&["l"], "Contents, notes and bookmarks"),
    key(&["a"], "How the book looks"),
    key(&["="], "Larger"),
    key(&["-"], "Smaller"),
    key(&["0"], "Actual size"),
    key(&["shift-/"], "Keyboard shortcuts"),
    key(&["escape"], "Close what is open, or back to reading"),
    key(&["enter"], "Write in the chosen note"),
    key(&["backspace", "delete"], "Delete the chosen note"),
];

/// Whether `keystroke` (GPUI keystroke text in its normal form) is one the page acts on.
pub fn is_reader_key(keystroke: &str) -> bool {
    READER_KEYS.iter().any(|key| key.keys.contains(&keystroke))
}
