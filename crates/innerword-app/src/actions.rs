//! App-level actions, their default key bindings and their command
//! descriptors.
//!
//! The bindings here have no key context, so they work wherever focus is in
//! the window. They are installed before the widget, editor and library
//! bindings: a binding with no context ties with the deepest context and the
//! later one wins, so a crate that needs one of these keys inside its own
//! context can still take it.
//!
//! Not here, although they work anywhere in the window: the comment keys
//! (`cmd-alt-m`, `cmd-alt-]`, `cmd-alt-[`, `cmd-alt-c`, `cmd-2`), which
//! `innerword-comments` binds and handles itself, and the keys of the editor
//! tools (`cmd-.`, `cmd-k`, `cmd-t`, the find keys), which live in the
//! context of the editor area.

use gpui::{KeyBinding, actions};
use innerword_ui::CommandDescriptor;

actions!(
    app,
    [
        /// Quit Inner Word.
        Quit,
        /// Close the current window.
        CloseWindow,
        /// Show the version of Inner Word.
        About,
        /// Hide Inner Word.
        Hide,
        /// Hide every other application.
        HideOthers,
        /// Show all hidden applications.
        ShowAll,
        /// Minimize the window.
        Minimize,
        /// Zoom the window.
        Zoom,
        /// Enter or leave full screen.
        ToggleFullScreen,
        /// In a message window: take the way out it suggests.
        AcceptMessage,
    ]
);

actions!(
    workspace,
    [
        /// Open the command palette.
        ToggleCommandPalette,
        /// Open a document by name.
        QuickOpen,
        /// Create a document in the folder selected in the library.
        NewDocument,
        /// Create a folder in the folder selected in the library.
        NewFolder,
        /// Create a whiteboard in the folder selected in the library and open
        /// it.
        NewBoard,
        /// Move focus to the library sidebar.
        FocusLibrary,
        /// Move focus to the editor.
        FocusEditor,
        /// Show or hide the library sidebar.
        ToggleSidebar,
        /// Make the library sidebar wider.
        WidenSidebar,
        /// Make the library sidebar narrower.
        NarrowSidebar,
        /// Search the text of every document.
        SearchLibrary,
        /// Export the current document or its folder.
        Export,
        /// Export the open document (or the open page) as a PDF: the pages
        /// "Print…" makes, into a file.
        ExportPdf,
        /// Stop preparing the pages of a PDF export.
        CancelPdfExport,
        /// Print the open document.
        Print,
        /// Stop preparing the pages of a print.
        CancelPrint,
        /// Open the settings.
        OpenSettings,
        /// Show every keyboard shortcut, to look one up or to change it.
        ShowShortcuts,
        /// Choose a shortcuts file and import the keys it changes.
        ImportShortcuts,
        /// Write every keyboard shortcut to a file.
        ExportShortcuts,
        /// Put every keyboard shortcut back to its default.
        ResetAllShortcuts,
        /// Put the keyboard shortcuts back as they were before the last
        /// import or the last "reset all".
        UndoShortcutsChange,
        /// Switch the current document between the flowing column and page view.
        TogglePageView,
        /// Turn Vim mode on or off.
        ToggleVimMode,
        /// Derive the document's title from its text again.
        UseTitleFromText,
        /// List the earlier versions of the current document.
        ShowVersionHistory,
        /// Open the settings of the current document: paper, margins, type.
        OpenDocumentSettings,
        /// Turn the pages of the current document: portrait or landscape.
        TogglePageOrientation,
        /// Make the body text of the current document one point larger.
        IncreaseBodyTextSize,
        /// Make the body text of the current document one point smaller.
        DecreaseBodyTextSize,
        /// Give the lines of the current document more room.
        IncreaseLineHeight,
        /// Give the lines of the current document less room.
        DecreaseLineHeight,
        /// Use the Paper (light) theme.
        UseLightTheme,
        /// Use the Night (dark) theme.
        UseDarkTheme,
        /// Follow the system appearance.
        UseSystemTheme,
        /// Dismiss the notifications at the bottom of the window.
        DismissNotifications,
        /// Save the open document now, without waiting for the autosave.
        SaveNow,
        /// Rename the open document: its row in the library becomes a field.
        RenameDocument,
        /// Show the open document's row in the library.
        RevealInLibrary,
        /// Open the welcome document; it is written again when it is gone.
        OpenWelcomeDocument,
        /// Choose the language the open document's spelling is checked in.
        ChooseSpellingLanguage,
        /// Show what agents on this Mac can do with the library: the command
        /// line tool, the skill and the MCP server.
        ShowAgents,
        /// Ask the assistant in a small chat at the selection: about the
        /// selected text, or a plain question when nothing is selected.
        AskAssistant,
        /// Go to the assistant's side chat, opening it when it is closed.
        FocusAssistant,
        /// Show or hide the assistant's side chat.
        ToggleAssistant,
        /// Add a web page (an HTML file or a folder) to the library, kept
        /// whole and offline.
        ImportPage,
        /// Stop adding the pages that are being added.
        CancelAddingPages,
        /// Show what came of the pages added last: every page with its
        /// outcome and its whole sentence (the summary's "Show Why").
        ShowPageReport,
        /// Add books (PDF, EPUB and the other formats) to the library, each
        /// file as it is.
        ImportBook,
        /// Stop adding the books that are being added.
        CancelAddingBooks,
        /// Show what came of the books added last.
        ShowBookReport,
        /// Open the book that was read last, where it was left.
        ContinueReading,
        /// Load the open page again, as it was stored.
        ReloadPage,
        /// Copy the address the open page came from.
        CopyPageAddress,
        /// Open the address the open page came from in the browser.
        OpenPageAddress,
    ]
);

/// Category of the commands about documents and folders.
pub const CATEGORY_FILE: &str = "File";
/// Category of the commands that change the open document as a whole:
/// its paper and its typography.
pub const CATEGORY_DOCUMENT: &str = "Document";
/// Category of the commands that move around the app.
pub const CATEGORY_GO: &str = "Go";
/// Category of the view toggles.
pub const CATEGORY_VIEW: &str = "View";
/// Category of the app-wide commands.
pub const CATEGORY_APP: &str = "App";
/// Category of the commands about pages (web pages kept in the library).
pub const CATEGORY_PAGES: &str = "Pages";
/// Category of the commands about books.
pub const CATEGORY_BOOK: &str = "Book";
/// Category of the assistant's commands. They are listed only while the
/// assistant is shown (its engine is installed and the setting is on):
/// see [`crate::commands::set_category_hidden`].
pub const CATEGORY_ASSISTANT: &str = "Assistant";
/// Category of the commands of updates. They are listed only in a run that has an
/// updater: see [`crate::updates`].
pub const CATEGORY_UPDATES: &str = "Updates";

/// The commands of updates (docs/auto-update-design.md, 4.3). None has a default key;
/// the list of shortcuts has them "Anywhere".
pub fn update_commands() -> Vec<CommandDescriptor> {
    use crate::updates::{CheckForUpdates, DownloadUpdate, WhatsNew};
    vec![
        CommandDescriptor::new("Check for updates", CATEGORY_UPDATES, CheckForUpdates).keywords([
            "new version",
            "upgrade",
            "update",
            "latest",
        ]),
        CommandDescriptor::new("Download update…", CATEGORY_UPDATES, DownloadUpdate).keywords([
            "new version",
            "upgrade",
            "install",
        ]),
        CommandDescriptor::new("What's new in Inner Word", CATEGORY_UPDATES, WhatsNew).keywords([
            "release notes",
            "changes",
            "version",
            "changelog",
        ]),
    ]
}

/// The app's context-free key bindings.
pub fn key_bindings() -> Vec<KeyBinding> {
    vec![
        // The message window shown when the library cannot be opened. First
        // in the list: key hints and menus show the binding added last, and
        // that must stay cmd-q.
        KeyBinding::new(
            "enter",
            AcceptMessage,
            Some(crate::window::ERROR_WINDOW_KEY_CONTEXT),
        ),
        KeyBinding::new(
            "escape",
            Quit,
            Some(crate::window::ERROR_WINDOW_KEY_CONTEXT),
        ),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        KeyBinding::new("cmd-shift-p", ToggleCommandPalette, None),
        KeyBinding::new("cmd-p", QuickOpen, None),
        KeyBinding::new("cmd-n", NewDocument, None),
        KeyBinding::new("cmd-shift-n", NewFolder, None),
        KeyBinding::new("cmd-0", FocusLibrary, None),
        KeyBinding::new("cmd-1", FocusEditor, None),
        KeyBinding::new("cmd-alt-s", ToggleSidebar, None),
        KeyBinding::new("cmd-alt-right", WidenSidebar, None),
        KeyBinding::new("cmd-alt-left", NarrowSidebar, None),
        KeyBinding::new("cmd-shift-f", SearchLibrary, None),
        KeyBinding::new("cmd-shift-s", Export, None),
        KeyBinding::new("cmd-s", SaveNow, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-/", ShowShortcuts, None),
        KeyBinding::new("cmd-alt-p", TogglePageView, None),
        KeyBinding::new("cmd-alt-v", ToggleVimMode, None),
        KeyBinding::new("cmd-alt-a", ShowAgents, None),
        KeyBinding::new("cmd-j", AskAssistant, None),
        KeyBinding::new("cmd-3", FocusAssistant, None),
    ]
}

/// The app's commands for the palette and the list of keyboard shortcuts.
pub fn commands() -> Vec<CommandDescriptor> {
    vec![
        CommandDescriptor::new("New document", CATEGORY_FILE, NewDocument)
            .keywords(["create", "add", "page", "file"]),
        CommandDescriptor::new("New folder", CATEGORY_FILE, NewFolder).keywords([
            "create",
            "add",
            "directory",
            "group",
        ]),
        CommandDescriptor::new("New whiteboard", CATEGORY_FILE, NewBoard).keywords([
            "create",
            "add",
            "drawing",
            "canvas",
            "diagram",
            "sketch",
            "excalidraw",
            "board",
        ]),
        CommandDescriptor::new("Export", CATEGORY_FILE, Export).keywords([
            "markdown",
            "word",
            "docx",
            "plain text",
            "save as",
            "copy",
        ]),
        // No key by default either, like Print: the list of keyboard
        // shortcuts gives it one.
        CommandDescriptor::new("Export as PDF…", CATEGORY_FILE, ExportPdf).keywords([
            "pdf",
            "save as pdf",
            "paper",
            "pages",
            "print to file",
        ]),
        CommandDescriptor::new("Cancel PDF export", CATEGORY_FILE, CancelPdfExport)
            .keywords(["stop", "pdf", "export", "abort"]),
        // Neither has a key by default: `cmd-p` opens a document here. The
        // list of keyboard shortcuts gives them one.
        CommandDescriptor::new("Print", CATEGORY_FILE, Print).keywords([
            "printer",
            "paper",
            "pdf",
            "save as pdf",
            "page range",
            "copies",
        ]),
        CommandDescriptor::new("Cancel printing", CATEGORY_FILE, CancelPrint)
            .keywords(["stop", "print", "abort"]),
        CommandDescriptor::new("Save now", CATEGORY_FILE, SaveNow)
            .keywords(["write", "store", "autosave"]),
        CommandDescriptor::new("Rename document", CATEGORY_FILE, RenameDocument).keywords([
            "name",
            "title",
            "this document",
        ]),
        CommandDescriptor::new("Version history", CATEGORY_FILE, ShowVersionHistory).keywords([
            "versions",
            "snapshots",
            "restore",
            "revert",
            "earlier",
            "previous",
            "go back",
            "recover",
        ]),
        CommandDescriptor::new("Take title from text", CATEGORY_FILE, UseTitleFromText)
            .keywords(["rename", "name", "derive", "reset"]),
        CommandDescriptor::new("Close window", CATEGORY_FILE, CloseWindow),
        CommandDescriptor::new("Document settings", CATEGORY_DOCUMENT, OpenDocumentSettings)
            .keywords([
                "page setup",
                "paper",
                "page size",
                "a4",
                "us letter",
                "custom",
                "margins",
                "orientation",
                "font",
                "text size",
                "line height",
                "paragraph spacing",
                "typography",
                "this document",
            ]),
        CommandDescriptor::new(
            "Switch portrait and landscape",
            CATEGORY_DOCUMENT,
            TogglePageOrientation,
        )
        .keywords(["orientation", "page setup", "rotate", "sideways"]),
        CommandDescriptor::new("Larger body text", CATEGORY_DOCUMENT, IncreaseBodyTextSize)
            .keywords(["font size", "base size", "bigger", "zoom", "typography"]),
        CommandDescriptor::new("Smaller body text", CATEGORY_DOCUMENT, DecreaseBodyTextSize)
            .keywords(["font size", "base size", "typography"]),
        CommandDescriptor::new("More line spacing", CATEGORY_DOCUMENT, IncreaseLineHeight)
            .keywords(["line height", "leading", "looser", "typography"]),
        CommandDescriptor::new("Less line spacing", CATEGORY_DOCUMENT, DecreaseLineHeight)
            .keywords(["line height", "leading", "tighter", "typography"]),
        CommandDescriptor::new("Open document", CATEGORY_GO, QuickOpen).keywords([
            "quick open",
            "switch",
            "find file",
            "go to",
        ]),
        CommandDescriptor::new("Search library", CATEGORY_GO, SearchLibrary).keywords([
            "find",
            "full text",
            "everywhere",
            "all documents",
        ]),
        CommandDescriptor::new("Reveal in library", CATEGORY_GO, RevealInLibrary).keywords([
            "show",
            "sidebar",
            "where",
            "folder",
            "this document",
        ]),
        CommandDescriptor::new("Go to library", CATEGORY_GO, FocusLibrary)
            .keywords(["focus", "sidebar", "folders", "tree"]),
        CommandDescriptor::new("Go to text", CATEGORY_GO, FocusEditor)
            .keywords(["focus", "editor", "document", "write"]),
        CommandDescriptor::new("Command palette", CATEGORY_GO, ToggleCommandPalette)
            .keywords(["commands", "actions", "run"]),
        CommandDescriptor::new("Show or hide library", CATEGORY_VIEW, ToggleSidebar)
            .keywords(["sidebar", "toggle", "folders"]),
        CommandDescriptor::new("Widen library", CATEGORY_VIEW, WidenSidebar)
            .keywords(["sidebar", "resize", "bigger"]),
        CommandDescriptor::new("Narrow library", CATEGORY_VIEW, NarrowSidebar)
            .keywords(["sidebar", "resize", "smaller"]),
        CommandDescriptor::new("Turn page view on or off", CATEGORY_VIEW, TogglePageView)
            .keywords(["toggle", "paper", "pages", "print layout", "flow"]),
        CommandDescriptor::new("Turn Vim mode on or off", CATEGORY_VIEW, ToggleVimMode).keywords([
            "toggle",
            "vi",
            "modal",
            "normal mode",
        ]),
        CommandDescriptor::new("Use Paper theme", CATEGORY_VIEW, UseLightTheme).keywords([
            "light",
            "appearance",
            "day",
        ]),
        CommandDescriptor::new("Use Night theme", CATEGORY_VIEW, UseDarkTheme)
            .keywords(["dark", "appearance"]),
        CommandDescriptor::new("Follow system appearance", CATEGORY_VIEW, UseSystemTheme)
            .keywords(["theme", "automatic", "light", "dark"]),
        CommandDescriptor::new(
            "Enter or leave full screen",
            CATEGORY_VIEW,
            ToggleFullScreen,
        ),
        CommandDescriptor::new("Settings", CATEGORY_APP, OpenSettings).keywords([
            "preferences",
            "options",
            "configure",
        ]),
        CommandDescriptor::new("Agents", CATEGORY_APP, ShowAgents).keywords([
            "ai",
            "assistant",
            "claude",
            "codex",
            "gemini",
            "cursor",
            "copilot",
            "opencode",
            "mcp",
            "server",
            "skill",
            "install",
            "command line",
            "cli",
            "terminal",
            "tool",
            "innerword",
        ]),
        CommandDescriptor::new("Welcome document", CATEGORY_APP, OpenWelcomeDocument).keywords([
            "help",
            "introduction",
            "getting started",
            "tour",
            "guide",
        ]),
        CommandDescriptor::new("Keyboard shortcuts", CATEGORY_APP, ShowShortcuts).keywords([
            "keys",
            "bindings",
            "help",
            "cheat sheet",
            "change",
            "customize",
            "remap",
            "rebind",
            "keymap",
        ]),
        CommandDescriptor::new("Import keyboard shortcuts", CATEGORY_APP, ImportShortcuts)
            .keywords([
                "keys", "bindings", "keymap", "file", "load", "json", "restore",
            ]),
        CommandDescriptor::new("Export keyboard shortcuts", CATEGORY_APP, ExportShortcuts)
            .keywords([
                "keys", "bindings", "keymap", "file", "save", "json", "backup", "list",
            ]),
        CommandDescriptor::new(
            "Reset all keyboard shortcuts",
            CATEGORY_APP,
            ResetAllShortcuts,
        )
        .keywords([
            "keys", "bindings", "keymap", "defaults", "restore", "original",
        ]),
        CommandDescriptor::new(
            "Undo keyboard shortcuts import or reset",
            CATEGORY_APP,
            UndoShortcutsChange,
        )
        .keywords(["keys", "bindings", "keymap", "revert", "back"]),
        CommandDescriptor::new("Dismiss notifications", CATEGORY_APP, DismissNotifications)
            .keywords(["toast", "message", "clear"]),
        CommandDescriptor::new("About Inner Word", CATEGORY_APP, About).keywords(["version"]),
        CommandDescriptor::new("Quit Inner Word", CATEGORY_APP, Quit).keywords(["exit"]),
    ]
}

/// The commands about pages. None has a key by default: a page is read,
/// not worked in, and the keys a reader needs are WebKit's own.
/// The category of the commands of an open whiteboard.
pub const CATEGORY_WHITEBOARD: &str = "Whiteboard";

/// The commands of an open whiteboard (`workspace/board.rs`): the six Add
/// commands, Mermaid, the shape library. No default keys; the user can give
/// them some.
pub fn board_commands() -> Vec<CommandDescriptor> {
    use crate::workspace::{
        AddArrow, AddDiamond, AddEllipse, AddFrame, AddRectangle, AddText, AddToShapeLibrary,
        InsertFromShapeLibrary, MermaidToDrawing, ToggleShapeLibrary,
    };
    let element = ["draw", "shape", "new element", "whiteboard"];
    vec![
        CommandDescriptor::new("Add text", CATEGORY_WHITEBOARD, AddText).keywords(element),
        CommandDescriptor::new("Add rectangle", CATEGORY_WHITEBOARD, AddRectangle)
            .keywords(element),
        CommandDescriptor::new("Add ellipse", CATEGORY_WHITEBOARD, AddEllipse).keywords(element),
        CommandDescriptor::new("Add diamond", CATEGORY_WHITEBOARD, AddDiamond).keywords(element),
        CommandDescriptor::new("Add arrow", CATEGORY_WHITEBOARD, AddArrow).keywords(element),
        CommandDescriptor::new("Add frame", CATEGORY_WHITEBOARD, AddFrame).keywords(element),
        CommandDescriptor::new("Mermaid to drawing…", CATEGORY_WHITEBOARD, MermaidToDrawing)
            .keywords(["mermaid", "flowchart", "diagram", "sequence"]),
        CommandDescriptor::new(
            "Show or hide the shape library",
            CATEGORY_WHITEBOARD,
            ToggleShapeLibrary,
        )
        .keywords(["library", "shapes", "reuse", "stencil"]),
        CommandDescriptor::new(
            "Add selection to shape library",
            CATEGORY_WHITEBOARD,
            AddToShapeLibrary,
        )
        .keywords(["library", "shapes", "reuse", "stencil"]),
        CommandDescriptor::new(
            "Insert from shape library…",
            CATEGORY_WHITEBOARD,
            InsertFromShapeLibrary,
        )
        .keywords(["library", "shapes", "reuse", "stencil"]),
    ]
}

/// The commands of books: adding them and going on reading from anywhere,
/// and what works on an open one (`workspace/book.rs`).
pub fn book_commands() -> Vec<CommandDescriptor> {
    use crate::workspace::{
        AddBookmark, AddNote, BackInBook, Eraser, ExportBookFile, ExportNotes, FurthestRead,
        GoToPage, HighlightInBook, Highlighter, NextNote, NextPage, Pencil, PreviousNote,
        PreviousPage, ReadBook, ToggleContents, ToggleFinished, UnderlineInBook, WriteOnPage,
    };
    vec![
        CommandDescriptor::new("Import book…", CATEGORY_BOOK, ImportBook).keywords([
            "add", "pdf", "epub", "mobi", "kindle", "fb2", "comic", "cbz",
        ]),
        CommandDescriptor::new("Cancel adding books", CATEGORY_BOOK, CancelAddingBooks)
            .keywords(["stop", "import", "abort"]),
        CommandDescriptor::new(
            "Show the report of the books added last",
            CATEGORY_BOOK,
            ShowBookReport,
        )
        .keywords(["why", "not added", "import", "refused", "show why"]),
        CommandDescriptor::new("Continue reading", CATEGORY_BOOK, ContinueReading).keywords([
            "book",
            "last",
            "resume",
            "where i was",
        ]),
        CommandDescriptor::new("Next page", CATEGORY_BOOK, NextPage)
            .keywords(["turn", "forward", "book"]),
        CommandDescriptor::new("Previous page", CATEGORY_BOOK, PreviousPage)
            .keywords(["turn", "book"]),
        CommandDescriptor::new("Go to page…", CATEGORY_BOOK, GoToPage)
            .keywords(["jump", "percent", "position", "book"]),
        CommandDescriptor::new("Back to where I was", CATEGORY_BOOK, BackInBook).keywords([
            "return",
            "jump",
            "book",
            "undo jump",
        ]),
        CommandDescriptor::new("Go to furthest read", CATEGORY_BOOK, FurthestRead)
            .keywords(["progress", "book", "position"]),
        CommandDescriptor::new("Mark as finished", CATEGORY_BOOK, ToggleFinished).keywords([
            "read",
            "done",
            "book",
            "not finished",
        ]),
        CommandDescriptor::new("Read", CATEGORY_BOOK, ReadBook).keywords([
            "tool",
            "stop drawing",
            "select",
        ]),
        CommandDescriptor::new("Pencil", CATEGORY_BOOK, Pencil)
            .keywords(["draw", "ink", "tool", "pen"]),
        CommandDescriptor::new("Highlighter", CATEGORY_BOOK, Highlighter)
            .keywords(["marker", "tool", "ink"]),
        CommandDescriptor::new("Write on the page", CATEGORY_BOOK, WriteOnPage)
            .keywords(["text", "note", "tool", "type"]),
        CommandDescriptor::new("Eraser", CATEGORY_BOOK, Eraser)
            .keywords(["rub out", "remove", "tool"]),
        CommandDescriptor::new("Highlight selected words", CATEGORY_BOOK, HighlightInBook)
            .keywords(["mark", "book"]),
        CommandDescriptor::new("Underline selected words", CATEGORY_BOOK, UnderlineInBook)
            .keywords(["mark", "book"]),
        CommandDescriptor::new("Add note…", CATEGORY_BOOK, AddNote)
            .keywords(["comment", "write", "book"]),
        CommandDescriptor::new("Add bookmark", CATEGORY_BOOK, AddBookmark).keywords([
            "remove bookmark",
            "ribbon",
            "mark",
        ]),
        CommandDescriptor::new("Next note", CATEGORY_BOOK, NextNote)
            .keywords(["highlight", "bookmark"]),
        CommandDescriptor::new("Previous note", CATEGORY_BOOK, PreviousNote)
            .keywords(["highlight", "bookmark"]),
        CommandDescriptor::new("Contents and notes", CATEGORY_BOOK, ToggleContents).keywords([
            "table of contents",
            "chapters",
            "bookmarks",
            "side list",
        ]),
        CommandDescriptor::new("Export notes…", CATEGORY_BOOK, ExportNotes).keywords([
            "markdown",
            "highlights",
            "save",
        ]),
        CommandDescriptor::new("Export book file…", CATEGORY_BOOK, ExportBookFile)
            .keywords(["pdf", "epub", "original", "save"]),
    ]
}

pub fn page_commands() -> Vec<CommandDescriptor> {
    vec![
        CommandDescriptor::new("Import page…", CATEGORY_PAGES, ImportPage)
            .keywords(["add", "web page", "html", "artifact", "offline", "folder"]),
        CommandDescriptor::new("Cancel adding pages", CATEGORY_PAGES, CancelAddingPages)
            .keywords(["stop", "import", "abort"]),
        CommandDescriptor::new(
            "Show the report of the pages added last",
            CATEGORY_PAGES,
            ShowPageReport,
        )
        .keywords([
            "why",
            "not added",
            "warnings",
            "import",
            "refused",
            "show why",
        ]),
        CommandDescriptor::new("Reload page", CATEGORY_PAGES, ReloadPage)
            .keywords(["refresh", "again", "web page"]),
        CommandDescriptor::new("Copy page address", CATEGORY_PAGES, CopyPageAddress)
            .keywords(["url", "link", "source", "web page"]),
        CommandDescriptor::new(
            "Open page address in browser",
            CATEGORY_PAGES,
            OpenPageAddress,
        )
        .keywords(["url", "link", "source", "safari", "web page"]),
    ]
}

/// The app's own spelling command, listed after the checker's
/// (`innerword_spell::commands`) in their category: the picker for the
/// language of the open document.
pub fn spelling_commands() -> Vec<CommandDescriptor> {
    vec![
        CommandDescriptor::new(
            "Spelling language",
            innerword_spell::CATEGORY_SPELLING,
            ChooseSpellingLanguage,
        )
        .keywords([
            "spell",
            "dictionary",
            "proofing",
            "english",
            "automatic",
            "detect",
            "this document",
        ]),
    ]
}

/// The app's commands for the assistant: the quick chat at the selection
/// and going to, showing and hiding the side chat beside the text. The
/// side chat's own commands (new chat, clear chat, the pickers, the
/// answer's actions) are `innerword_assistant_ui::commands`, in the same
/// category, which is hidden while the assistant is not shown.
pub fn assistant_commands() -> Vec<CommandDescriptor> {
    vec![
        CommandDescriptor::new("Ask the assistant", CATEGORY_ASSISTANT, AskAssistant).keywords([
            "ai",
            "quick chat",
            "question",
            "selection",
            "rewrite",
            "rephrase",
            "synonym",
            "word",
            "sentence",
            "claude",
        ]),
        CommandDescriptor::new("Go to assistant", CATEGORY_ASSISTANT, FocusAssistant).keywords([
            "ai",
            "side chat",
            "focus",
            "open",
            "panel",
            "conversation",
            "claude",
        ]),
        CommandDescriptor::new(
            "Show or hide assistant",
            CATEGORY_ASSISTANT,
            ToggleAssistant,
        )
        .keywords(["ai", "side chat", "toggle", "panel", "close", "claude"]),
    ]
}
