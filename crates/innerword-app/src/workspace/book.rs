//! An open book (docs/books-design.md, section 6): the other kind of open
//! web item beside a page and a whiteboard, shown by the same view with the
//! reader's page in it.
//!
//! - **The place is never lost.** The page says where the reader is after
//!   every turn (`place`), and it is written at once, in the background,
//!   through the saver's second connection. Every end of a session (another
//!   item opened, the book closed, trashed or deleted, the window closed, the
//!   app quit, a reload) first asks the page for what it has not said yet
//!   (`collect`, at most [`books::BOOK_COLLECT_PATIENCE`]) and stores that. A
//!   page whose process ended loads again where the reader was.
//! - **A note is stored when its message is in.** What the library would not
//!   take stays in [`BookWrites`], is tried again every few seconds, and the
//!   status bar says so with the reason; what is still not stored at an end
//!   goes into a file beside the library ([`books::recovered_file_name`]),
//!   and from there into the library when the book is opened again.
//! - **One write at a time**: a batch under way in the background is settled
//!   before the main thread writes, so nothing older can land after it.
//! - **The calls** ([`Workspace::book_call`]) do everything a command asks of
//!   the page: turn, go, the tools, marks, notes, find, zoom.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{
    Action, AnyElement, App, Context, Entity, KeyBinding, Task, WeakEntity, Window, actions, div,
    point, prelude::*, px,
};
use innerword_book::{Manifest, Note, NoteKind, Place, Spot, Written as NoteBody};
use innerword_book_web::{
    Settings as ReaderSettings,
    bridge::{Layout, Message, Placed, Status, Tab, Tool},
    calls::{self, Call, MarkKind, Turn, ZoomTo},
};
use innerword_editor_tools::actions as tools;
use innerword_library::{DocumentId, DocumentKind, percent_read};
use innerword_ui::{
    ContextMenu, ContextMenuItem, Picker, PickerDelegate, PickerEntry, PickerItem, Toast,
    button::Button,
    theme::{ActiveTheme, SPACE_3, SPACE_4, UI_TEXT_SM},
};

use super::{
    EditCommand, Workspace,
    book_writes::{BookWrites, NoteWrite, OneWrite, PlaceWrite, Written},
    page::{PageSession, PageState, WebItem},
    saver::BookWriteOutcome,
    session::RETRY_DELAY,
};
use crate::{
    boards,
    books::{self, BOOK_VIEW, BookCell, SharedCell},
    pages,
};

actions!(
    book,
    [
        /// Open the app's menu of the open book.
        OpenContextMenu,
        /// Read on: the next page or screen.
        NextPage,
        /// The page or screen before.
        PreviousPage,
        /// Go back to where the reader was before the last jump.
        Back,
        /// Go to a page, or to a share of the book.
        GoToPage,
        /// Go to the furthest place that was read.
        FurthestRead,
        /// Mark the book as finished, or as not finished.
        ToggleFinished,
        /// Put the pencil and the others away: a press turns the page.
        Read,
        /// Draw on the page.
        Pencil,
        /// Mark words by drawing over them.
        Highlighter,
        /// Write on the page: a press puts a text there.
        WriteOnPage,
        /// Take away lines and marks by drawing over them.
        Eraser,
        /// Highlight the selected words.
        Highlight,
        /// Underline the selected words.
        Underline,
        /// Write a note at the selected words, or where the reader is.
        AddNote,
        /// Put a bookmark on the page, or take it away.
        AddBookmark,
        /// Go to the next note.
        NextNote,
        /// Go to the previous note.
        PreviousNote,
        /// Show or hide the list beside the book: its contents, the notes,
        /// the bookmarks.
        ToggleContents,
        /// Write the notes into a Markdown file.
        ExportNotes,
        /// Write the book's own file, as it was imported.
        ExportFile,
    ]
);

/// The keys of an open book. The keys that turn pages and choose tools are
/// the page's own (`innerword_book_web::keys`): they are letters, and the
/// page has fields to type in. `shift-f10` and the like come first, so that
/// hints show the key macOS itself uses.
pub fn book_key_bindings() -> Vec<KeyBinding> {
    let book = Some(BOOK_VIEW);
    vec![
        KeyBinding::new("shift-f10", OpenContextMenu, book),
        KeyBinding::new("ctrl-enter", OpenContextMenu, book),
        KeyBinding::new("cmd-[", Back, book),
        KeyBinding::new("cmd-shift-h", Highlight, book),
        KeyBinding::new("cmd-u", Underline, book),
        KeyBinding::new("cmd-d", AddBookmark, book),
        KeyBinding::new("cmd-alt-m", AddNote, book),
        KeyBinding::new("cmd-shift-l", ToggleContents, book),
        KeyBinding::new("cmd-z", innerword_editor::actions::Undo, book),
        KeyBinding::new("cmd-shift-z", innerword_editor::actions::Redo, book),
        KeyBinding::new("cmd-f", tools::Find, book),
        KeyBinding::new("cmd-g", tools::FindNext, book),
        KeyBinding::new("cmd-shift-g", tools::FindPrevious, book),
    ]
}

/// The document commands on a book.
pub const NO_SETTINGS_ON_A_BOOK: &str = "A book is shown as it was made: it has no document \
     settings. How it looks is behind “Aa” in the reader.";
pub const TITLE_OF_A_BOOK: &str = "A book keeps the title it was given: rename it to change it.";
pub const NO_SPELLING_ON_A_BOOK: &str = "A book is not checked for spelling.";
pub const NO_COMMENTS_ON_A_BOOK: &str =
    "A book has no comments: write a note on it instead (“Add note…”).";
pub const NO_VIM_ON_A_BOOK: &str = "Vim mode is for texts; a book has its own keys.";
pub const NO_PAPER_ON_A_BOOK: &str =
    "A book has no paper size here: zoom to its width or to a page.";
pub const NO_VERSIONS_OF_A_BOOK: &str =
    "A book has no versions: its file stays as it came, and notes are kept as you make them.";
pub const NO_PRINT_OF_A_BOOK: &str =
    "A book is not printed from here: export its file and print that.";
/// What the assistant is told about a book: nothing.
pub const NOT_SENT_TO_THE_ASSISTANT: &str = "Books are not sent to the assistant.";
/// What a command of a book says while none is open.
pub const OPEN_A_BOOK_FIRST: &str = "Open a book first.";
/// What the commands say before the page is there.
pub const BOOK_LOADING: &str = "The book is still opening.";
/// What a book shows when its WebContent process ended twice in a row.
pub const BOOK_STOPPED: &str = "This book stopped working. Your place and your notes are kept.";
/// What "Continue reading" says in a library where no book was opened.
pub const NOTHING_READ_YET: &str = "No book was opened yet. Import one with File > Import Book….";
/// What "Back to where I was" says when there is nowhere to go back to.
pub const NOWHERE_TO_GO_BACK: &str = "There is no place to go back to.";
pub const AT_THE_FURTHEST: &str = "This is the furthest you have read.";
pub const NO_NOTES_YET: &str = "There are no notes in this book yet.";
/// Reload when what the page holds could not be stored first.
pub const BOOK_NOT_RELOADED: &str = "Not reloaded: what you wrote could not be saved first. It \
     is kept, and the save is tried again.";
/// How long the page of a book may say nothing before the reader is told.
pub const LOADING_PATIENCE: Duration = Duration::from_secs(20);
/// What a page says when a piece of its file is not in the library, or not
/// whole (`UnreadableError` of the reader's `main.js`).
const FILE_NOT_READ: &str = "The file of this book could not be read.";
/// What the reader can do about it.
pub const IMPORT_IT_AGAIN: &str = "Part of this book's file is missing or damaged in the library. \
     Import the same file again and the book is whole: your place and your notes stay.";
/// The reason in the file that keeps what a closed book could not store.
const CLOSED_BEFORE_SAVED: &str = "the book was closed before it could be saved";

/// Counts the sessions of books, so that an answer that comes late is not
/// taken for one of a session that opened since.
static SESSIONS: AtomicU64 = AtomicU64::new(1);

/// The book half of an open web item.
pub(crate) struct BookState {
    session: u64,
    pub manifest: Arc<Manifest>,
    /// What the page is given when it loads, kept as things are now.
    pub cell: SharedCell,
    /// How it is laid out and how many pages it has, once the page said so.
    layout: Option<Layout>,
    pages: u32,
    place: Place,
    label: String,
    furthest: f64,
    pub finished: bool,
    pub status: Status,
    /// Why the page shows no book, in its words.
    trouble: Option<String>,
    ready: bool,
    ready_waiters: Vec<pages::AnswerTx<()>>,
    loading_since: Instant,
    pub ready_in: Option<Duration>,
    /// The highest rev that was taken of the place, and of each note: a
    /// `collect` can answer before an older message left the inbox.
    place_rev: u64,
    note_revs: HashMap<String, u64>,
    /// What is not stored yet.
    writes: BookWrites,
    /// The batch a background thread is writing.
    in_flight: Option<(u64, BookWrites)>,
    retry: Option<Task<()>>,
    /// Why the last write failed; `None` once one went through.
    failure: Option<String>,
    /// Where what could not be stored was written at an end.
    recovered: Option<(PathBuf, String)>,
    /// How many `collect`s wait for an answer.
    collecting: u32,
    /// The note "Next note" or "Previous note" went to last, until the
    /// reader reads on.
    at_note: Option<String>,
}

impl BookState {
    /// Whether something is not in the library yet.
    pub fn dirty(&self) -> bool {
        !self.writes.is_empty() || self.in_flight.is_some()
    }

    /// Whether its pages stand still (a PDF, a comic, a book with a fixed
    /// layout); before the page said so, by the kind of the file.
    pub fn stands_still(&self) -> bool {
        match self.layout {
            Some(layout) => layout == Layout::Fixed,
            None => matches!(self.manifest.kind.as_str(), "pdf" | "cbz"),
        }
    }

    /// How many notes it has: marks, texts, bookmarks and pencil strokes.
    fn notes(&self) -> usize {
        self.cell.lock().map(|cell| cell.notes.len()).unwrap_or(0)
    }
}

/// A book whose session ended: its view stays out of sight until the page
/// handed over what it had not said yet and that is stored.
pub(crate) struct ClosingBook {
    session: PageSession,
    /// The same book was opened again meanwhile: with the keyboard or not.
    then_open: Option<bool>,
    _task: Option<Task<()>>,
}

fn place_or_start(json: &str, fraction: f64) -> Place {
    Place::from_json(json).unwrap_or_else(|_| Place::at_fraction(fraction))
}

impl Workspace {
    // ----- access ------------------------------------------------------------------

    /// The state of the open book.
    pub(crate) fn book(&self) -> Option<&BookState> {
        match &self.page.as_ref()?.item {
            WebItem::Book(book) => Some(book),
            _ => None,
        }
    }

    /// The id of the open book, if a book is open.
    pub fn open_book_id(&self) -> Option<DocumentId> {
        self.book()?;
        self.page.as_ref().map(|page| page.id)
    }

    fn book_session(&self, id: DocumentId) -> Option<&PageSession> {
        self.page.as_ref().filter(|page| page.id == id).or_else(|| {
            self.closing_books
                .iter()
                .map(|closing| &closing.session)
                .find(|session| session.id == id)
        })
    }

    /// The state of book `id`, open or closing.
    fn book_of(&self, id: DocumentId) -> Option<&BookState> {
        match &self.book_session(id)?.item {
            WebItem::Book(book) => Some(book),
            _ => None,
        }
    }

    fn book_of_mut(&mut self, id: DocumentId) -> Option<&mut BookState> {
        let session = match self.page.as_mut().filter(|page| page.id == id) {
            Some(page) => page,
            None => {
                &mut self
                    .closing_books
                    .iter_mut()
                    .find(|closing| closing.session.id == id)?
                    .session
            }
        };
        match &mut session.item {
            WebItem::Book(book) => Some(book),
            _ => None,
        }
    }

    /// Every book that is closing, its view parked.
    pub fn books_closing(&self) -> Vec<DocumentId> {
        self.closing_books
            .iter()
            .map(|closing| closing.session.id)
            .collect()
    }

    /// The open book and the closing ones.
    fn books_held(&self) -> Vec<DocumentId> {
        self.open_book_id()
            .into_iter()
            .chain(self.books_closing())
            .collect()
    }

    /// Whether the page of the open book is there and shows it.
    pub fn book_ready(&self) -> bool {
        self.book().is_some_and(|book| book.ready)
    }

    /// Where the reader of the open book is.
    pub fn book_place(&self) -> Option<Place> {
        self.book().map(|book| book.place.clone())
    }

    /// Resolves once the open book's page is ready (at once when it is);
    /// `None` when no book is open. Its sender goes without an answer when
    /// the book cannot be shown.
    pub fn book_ready_answer(&mut self) -> Option<pages::Answer<()>> {
        let failed = self
            .page
            .as_ref()
            .is_some_and(|page| matches!(page.state, PageState::Failed(_)));
        let page = self.page.as_mut()?;
        let WebItem::Book(book) = &mut page.item else {
            return None;
        };
        let (tx, rx) = pages::answer();
        if book.ready {
            tx.send(());
        } else if book.trouble.is_none() && !failed {
            book.ready_waiters.push(tx);
        }
        Some(rx)
    }

    // ----- opening -------------------------------------------------------------------

    /// Opens book `id` where the reader left it, closing the open item
    /// (saved first). With `focus` the page takes the keyboard. While the
    /// same book is still closing, it opens once what its page held is
    /// stored.
    pub fn open_book(
        &mut self,
        id: DocumentId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(closing) = self
            .closing_books
            .iter_mut()
            .find(|closing| closing.session.id == id)
        {
            closing.then_open = Some(focus);
            return true;
        }
        if self.open_page_id() != Some(id) && !self.load_book(id, window, cx) {
            return false;
        }
        if focus {
            self.dismiss_modal(window, cx);
            if let Some(focus) = self.page_focus_handle() {
                window.focus(&focus);
            }
        }
        true
    }

    /// Every book still closing but `id` forgets that it was to open again:
    /// another item was opened after it.
    pub(crate) fn forget_reopening_books_but(&mut self, id: DocumentId) {
        for closing in &mut self.closing_books {
            if closing.session.id != id {
                closing.then_open = None;
            }
        }
    }

    fn load_book(&mut self, id: DocumentId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.may_leave_the_text(Some(id), cx) {
            return false;
        }
        let stored = match self.library.read(cx).document(id) {
            Ok(stored) => stored,
            Err(error) => {
                self.toast_error(format!("Could not open the book: {error}"), cx);
                return false;
            }
        };
        let title = super::session_title(&stored.meta.title);
        let manifest = match Manifest::from_json(&stored.content) {
            Ok(manifest) => Arc::new(manifest),
            Err(error) => {
                self.toast_error(format!("Could not open “{title}”: {error}"), cx);
                return false;
            }
        };
        self.take_back_what_was_kept(id, &title, &manifest.sha256, cx);
        let notes = match self.library.read(cx).book_notes(id) {
            Ok(notes) => notes,
            Err(error) => {
                // Opened without its notes the book would look as if they
                // were gone.
                self.toast_error(
                    format!("Could not open “{title}”: its notes could not be read ({error})"),
                    cx,
                );
                return false;
            }
        };
        // Opened now: what "Continue reading" goes by. A library that cannot
        // be written to at this moment still shows the book where it was.
        let opened = self
            .library
            .update(cx, |library, cx| library.book_opened(id, cx));
        let reading = match opened {
            Ok(reading) => Some(reading),
            Err(error) => {
                eprintln!("Inner Word: the book was opened and that is not stored: {error}");
                self.library.read(cx).book_reading(id).ok().flatten()
            }
        };
        let focus = self.leave_for_web_item(window, cx);
        let place = reading.as_ref().map_or_else(Place::start, |reading| {
            place_or_start(&reading.place, reading.fraction)
        });
        let cell: SharedCell = Arc::new(Mutex::new(BookCell {
            manifest: manifest.clone(),
            title: title.clone(),
            place: reading.as_ref().map(|_| place.to_json()),
            furthest: reading
                .as_ref()
                .map(|reading| place_or_start(&reading.furthest_place, reading.furthest).to_json()),
            notes: notes
                .iter()
                .filter_map(|row| {
                    let note = Note::from_row(
                        &row.uid, &row.kind, &row.place, row.sort, &row.data, &row.quote, &row.text,
                    );
                    match note {
                        Ok(note) => Some((row.uid.clone(), note.to_json())),
                        Err(error) => {
                            eprintln!("Inner Word: a note of a book cannot be shown: {error}");
                            None
                        }
                    }
                })
                .collect(),
            settings: books::reader_settings(self.library.read(cx)),
            theme: books::reader_theme(cx),
        }));
        let book = Box::new(BookState {
            session: SESSIONS.fetch_add(1, Ordering::Relaxed),
            manifest,
            cell: cell.clone(),
            layout: None,
            pages: 0,
            label: reading
                .as_ref()
                .map(|reading| reading.label.clone())
                .unwrap_or_default(),
            furthest: reading.as_ref().map_or(0.0, |reading| reading.furthest),
            finished: reading
                .as_ref()
                .is_some_and(|reading| reading.finished_at.is_some()),
            place,
            status: books::quiet_status(0),
            trouble: None,
            ready: false,
            ready_waiters: Vec::new(),
            loading_since: Instant::now(),
            ready_in: None,
            place_rev: 0,
            note_revs: HashMap::new(),
            writes: BookWrites::default(),
            in_flight: None,
            retry: None,
            failure: None,
            recovered: None,
            collecting: 0,
            at_note: None,
        });
        let (inbox, keys, events) = super::page::web_plumbing(pages::PageKeys::for_book());
        let theme = super::page::theme_for(self.settings.theme, cx);
        let host = books::book_host(id, stored.meta.created_at);
        let (seed, state) = match pages::engine(cx) {
            Some(pages::PageEngine::WebKit) => match books::assets(cx) {
                Ok(assets) => {
                    let source: Arc<dyn innerword_web::PageSource> = Arc::new(
                        books::LibraryBookSource::new(assets, self.library.read(cx), cell),
                    );
                    let config = innerword_web::ViewConfig {
                        host,
                        entry: innerword_book_web::ENTRY.to_string(),
                        source,
                        rules_dir: self.web_rules_dir(cx),
                        appearance: theme.0,
                        background: theme.1,
                    };
                    let extras = innerword_web::ViewExtras {
                        bridge: Some(innerword_web::Bridge {
                            name: innerword_book_web::BRIDGE_NAME,
                            max_bytes: innerword_book_web::bridge::MAX_MESSAGE_BYTES,
                        }),
                        one_document: true,
                        csp: Some(innerword_web::BOOK_CONTENT_SECURITY_POLICY),
                        blob_frames: true,
                    };
                    (
                        Some(super::page::ViewSeed::WebKit(config, extras, events)),
                        PageState::Loading,
                    )
                }
                Err(why) => (None, PageState::Failed(why)),
            },
            Some(pages::PageEngine::Fake(fake)) => (
                Some(super::page::ViewSeed::Fake(pages::FakeView::new_book(
                    fake,
                    id,
                    &host,
                    cell,
                    events,
                    inbox.clone(),
                ))),
                PageState::Loading,
            ),
            None => (None, PageState::Failed(books::not_shown_sentence(cx))),
        };
        self.install_web_session(
            super::page::WebSessionParts {
                id,
                title: stored.meta.title.clone(),
                item: WebItem::Book(book),
                seed,
                state,
                focus,
                inbox,
                keys,
                theme,
            },
            window,
            cx,
        );
        self.say_when_it_takes_long(cx);
        true
    }

    /// The page of the open book is loading: when it has said nothing after
    /// [`LOADING_PATIENCE`], neither that the book is there nor why not (a
    /// file can be damaged so that it is read for ever), the reader is told.
    fn say_when_it_takes_long(&self, cx: &mut Context<Self>) {
        let Some(book) = self.book() else {
            return;
        };
        let (session, since) = (book.session, book.loading_since);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING_PATIENCE).await;
            this.update(cx, |this, cx| {
                let waits = this.book().is_some_and(|book| {
                    (book.session, book.loading_since) == (session, since)
                        && !book.ready
                        && book.trouble.is_none()
                });
                let shown = |page: &super::page::PageSession| {
                    matches!(page.state, PageState::Loading)
                        .then(|| super::session_title(&page.title))
                };
                if let Some(title) = this.page.as_ref().filter(|_| waits).and_then(shown) {
                    let sentence = format!(
                        "“{title}” is still opening. If nothing comes, its file may be damaged."
                    );
                    this.show_toast(Toast::new(sentence).duration(Duration::from_secs(12)), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// "Continue reading": the book opened last, where the reader left it.
    pub fn continue_reading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.library.read(cx).book_read_last();
        match last {
            Ok(Some(meta)) => {
                self.open_document(meta.id, true, window, cx);
            }
            Ok(None) => self.say_about_page(NOTHING_READ_YET, cx),
            Err(error) => self.toast_error(format!("Could not open the book: {error}"), cx),
        }
    }

    // ----- what the page posts ---------------------------------------------------------

    /// A message of book `id`'s page (the open one, or one that is closing).
    pub(crate) fn on_book_message(
        &mut self,
        id: DocumentId,
        message: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match message {
            // The page's own key for the list of shortcuts.
            Message::Help => {
                if self.open_book_id() == Some(id)
                    && let Some(list) = self.show_shortcuts(window, cx)
                {
                    list.update(cx, |list, cx| list.set_query("On a book", cx));
                }
            }
            message => {
                let ready = matches!(message, Message::Ready(_));
                self.take_book_message(id, message, cx);
                self.write_book(id, cx);
                // A query the strip was given before the page was there.
                let asks = ready
                    && self.open_book_id() == Some(id)
                    && self
                        .page_find(cx)
                        .is_some_and(|(query, _)| !query.is_empty());
                if asks {
                    self.find_in_page(false, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Takes in one message; what is to be stored waits in the session's
    /// writes afterwards.
    fn take_book_message(&mut self, id: DocumentId, message: Message, cx: &mut Context<Self>) {
        if self.book_of(id).is_none() {
            return;
        }
        match message {
            Message::Ready(ready) => {
                let Some(book) = self.book_of_mut(id) else {
                    return;
                };
                book.ready = true;
                book.ready_in = Some(book.loading_since.elapsed());
                book.trouble = None;
                book.layout = Some(ready.layout);
                book.pages = ready.pages;
                // A new load counts its messages from the beginning.
                book.place_rev = 0;
                book.note_revs.clear();
                let waiters = std::mem::take(&mut book.ready_waiters);
                if let Some(page) = self.page.as_mut().filter(|page| page.id == id)
                    && !matches!(page.state, PageState::Crashed { again: true, .. })
                {
                    page.state = PageState::Loaded;
                }
                for waiter in waiters {
                    waiter.send(());
                }
            }
            Message::Place(placed) => self.book_placed(id, placed),
            Message::Note { rev, note } => match Note::from_json(note.get()) {
                Ok(note) => {
                    let Some(book) = self.book_of_mut(id) else {
                        return;
                    };
                    if !newer(&mut book.note_revs, &note.uid, rev) {
                        return;
                    }
                    if let Ok(mut cell) = book.cell.lock() {
                        cell.notes.insert(note.uid.clone(), note.to_json());
                    }
                    book.writes.note(NoteWrite::Put(note));
                }
                Err(error) => self.book_note_unread(id, note.get(), &error.to_string(), cx),
            },
            Message::NoteGone { rev, uid } => {
                let Some(book) = self.book_of_mut(id) else {
                    return;
                };
                if !newer(&mut book.note_revs, &uid, rev) {
                    return;
                }
                if let Ok(mut cell) = book.cell.lock() {
                    cell.notes.remove(&uid);
                }
                book.writes.note(NoteWrite::Delete(uid));
            }
            Message::Settings(settings) => self.keep_reader_settings(id, settings, cx),
            Message::Status(status) => {
                let find = status.find;
                if let Some(book) = self.book_of_mut(id) {
                    book.status = status;
                }
                if let Some(found) = find
                    && let Some(strip) = self
                        .page
                        .as_mut()
                        .filter(|page| page.id == id)
                        .and_then(|page| page.find.as_mut())
                {
                    strip.counted = Some((found.current, found.total));
                }
            }
            Message::Error { code, message } => {
                eprintln!("Inner Word: a book is not shown ({code:?}): {message}");
                // What the reader's program says about it stands behind the
                // sentence, for whoever looks for the fault.
                let message = message
                    .split_once(" (")
                    .map_or(message.as_str(), |(sentence, _)| sentence)
                    .to_string();
                if message == FILE_NOT_READ {
                    self.toast_error(IMPORT_IT_AGAIN, cx);
                }
                if let Some(book) = self.book_of_mut(id) {
                    book.trouble = Some(message);
                    // Whoever waits for the page waits for nothing.
                    book.ready_waiters.clear();
                }
            }
            Message::Help => {}
        }
    }

    fn book_placed(&mut self, id: DocumentId, placed: Placed) {
        let Some(book) = self.book_of_mut(id) else {
            return;
        };
        if placed.rev < book.place_rev {
            return;
        }
        book.place_rev = placed.rev;
        let by_reading = placed.by == innerword_book_web::bridge::By::Reading;
        let place = place_or_start(placed.place.get(), placed.fraction);
        // Read on where a jump went: the place is the same, and it is the
        // furthest one read now.
        let further = by_reading && place.fraction > book.furthest;
        if by_reading {
            book.furthest = book.furthest.max(place.fraction);
            book.at_note = None;
        }
        if let Ok(mut cell) = book.cell.lock() {
            let json = place.to_json();
            let before = cell
                .furthest
                .as_deref()
                .and_then(|json| Place::from_json(json).ok())
                .map_or(0.0, |place| place.fraction);
            if by_reading && (cell.furthest.is_none() || place.fraction >= before) {
                cell.furthest = Some(json.clone());
            }
            cell.place = Some(json);
        }
        // Said again and nothing moved (a load begins with it).
        let said = place == book.place && placed.label == book.label;
        book.place = place.clone();
        book.label = placed.label.clone();
        if !said || further {
            book.writes.at(PlaceWrite {
                place,
                label: placed.label,
                by_reading,
            });
        }
    }

    /// How books are shown was changed in the page: kept for every book.
    fn keep_reader_settings(
        &mut self,
        id: DocumentId,
        settings: ReaderSettings,
        cx: &mut Context<Self>,
    ) {
        if let Some(book) = self.book_of_mut(id)
            && let Ok(mut cell) = book.cell.lock()
        {
            cell.settings = settings.clone();
        }
        let value: serde_json::Value =
            serde_json::from_str(&settings.to_json()).unwrap_or_default();
        let stored = self.library.update(cx, |library, cx| {
            library.set_setting(books::READER_SETTING, &value, cx)
        });
        if let Err(error) = stored {
            self.toast_error(format!("How books look could not be saved: {error}"), cx);
        }
    }

    /// A note the page made that this app cannot read: it is shown there and
    /// cannot be stored as a note, so its text goes into a file.
    fn book_note_unread(&mut self, id: DocumentId, note: &str, why: &str, cx: &mut Context<Self>) {
        eprintln!("Inner Word: a note of book {} cannot be read: {why}", id.0);
        let kept = self.write_beside_the_library(id, "note", note.to_string(), cx);
        let said = match kept {
            Some(path) => format!(
                "A note could not be kept in the library ({why}). A copy is in {}.",
                crate::export::short_path(&path)
            ),
            None => format!("A note could not be kept: {why}."),
        };
        self.toast_error(said, cx);
    }

    // ----- writing ---------------------------------------------------------------------

    /// Starts writing what book `id` has to store, in the background, unless
    /// a batch is under way (its end starts the next). A library without a
    /// file is written to at once.
    fn write_book(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        if !self.saver.is_background() {
            self.save_book_now(id, cx);
            return;
        }
        let fail = books::book_writes_fail(cx);
        let Some(book) = self.book_of_mut(id) else {
            return;
        };
        if book.in_flight.is_some() || book.writes.is_empty() {
            return;
        }
        let writes = std::mem::take(&mut book.writes);
        let session = book.session;
        book.retry = None;
        let seq = self.saver.next_seq();
        let work = self.saver.work_book(seq, id, writes.clone(), fail);
        let Some(work) = work else {
            return;
        };
        if let Some(book) = self.book_of_mut(id) {
            book.in_flight = Some((seq, writes));
        }
        cx.spawn(async move |this, cx| {
            let outcome = cx.background_spawn(async move { work() }).await;
            let gate = cx.update(books::book_write_gate).ok().flatten();
            if let Some(gate) = gate {
                gate.await;
            }
            this.update(cx, |this, cx| {
                this.book_batch_done(id, session, seq, outcome, cx)
            })
            .ok();
        })
        .detach();
    }

    fn book_batch_done(
        &mut self,
        id: DocumentId,
        session: u64,
        seq: u64,
        outcome: BookWriteOutcome,
        cx: &mut Context<Self>,
    ) {
        // A synchronous save meanwhile wrote this batch itself.
        let current = self.book_of(id).is_some_and(|book| {
            book.session == session && book.in_flight.as_ref().map(|(seq, _)| *seq) == Some(seq)
        });
        if !current {
            return;
        }
        if let Some(book) = self.book_of_mut(id) {
            book.in_flight = None;
        }
        match outcome {
            // A save of another item settled the background: again.
            BookWriteOutcome::Superseded(writes) => {
                if let Some(book) = self.book_of_mut(id) {
                    book.writes.after(writes);
                }
            }
            BookWriteOutcome::Done(written) => {
                let reading = written.reading.clone();
                self.library.update(cx, |library, cx| {
                    library.book_saved_elsewhere(id, reading.as_ref(), cx)
                });
                if !self.book_written(id, written, cx) {
                    return;
                }
            }
        }
        self.write_book(id, cx);
        cx.notify();
    }

    /// Takes in what came of a write; whether everything of it was stored.
    /// What was not is kept and tried again.
    fn book_written(&mut self, id: DocumentId, written: Written, cx: &mut Context<Self>) -> bool {
        let Some(book) = self.book_of_mut(id) else {
            return written.failed.is_empty();
        };
        if written.gone {
            // Deleted for good: there is nothing to store it in.
            book.writes = BookWrites::default();
            book.failure = None;
            return true;
        }
        if let Some(reading) = &written.reading {
            book.furthest = book.furthest.max(reading.furthest);
        }
        let Some(why) = written.why else {
            let recovered = book.failure.take().is_some();
            book.recovered = None;
            if recovered && book.writes.is_empty() {
                self.show_toast(Toast::new("Saved").success(), cx);
            }
            return true;
        };
        book.writes.after(written.failed);
        let first = book.failure.replace(why.clone()).is_none();
        if first {
            self.toast_error(
                format!(
                    "Not saved yet. Your place and what you wrote are kept, and the save is \
                     tried again. ({why})"
                ),
                cx,
            );
        }
        let retry = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RETRY_DELAY).await;
            this.update(cx, |this, cx| {
                this.write_book(id, cx);
                cx.notify();
            })
            .ok();
        });
        if let Some(book) = self.book_of_mut(id) {
            book.retry = Some(retry);
        }
        cx.notify();
        false
    }

    /// Stores what the app holds of book `id`, now, on this thread: what its
    /// page posted and nobody took yet, the batch under way, and what
    /// waits. Returns whether everything is in the library.
    fn save_book_now(&mut self, id: DocumentId, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.book_session(id) else {
            return true;
        };
        let inbox = session.inbox.clone();
        for message in pages::take_book_messages(&inbox) {
            self.take_book_message(id, message, cx);
        }
        // The batch under way is written or will not be; written again it
        // does no harm.
        if self
            .book_of(id)
            .is_some_and(|book| book.in_flight.is_some())
        {
            self.saver.settle();
        }
        let Some(book) = self.book_of_mut(id) else {
            return true;
        };
        if let Some((_, writes)) = book.in_flight.take() {
            book.writes.after(writes);
        }
        if book.writes.is_empty() {
            return true;
        }
        book.retry = None;
        let writes = std::mem::take(&mut book.writes);
        let fail = books::book_writes_fail(cx);
        let written = self.write_book_now(id, writes, fail, cx);
        self.book_written(id, written, cx)
    }

    /// The synchronous save of the open and the closing books: part of
    /// [`Workspace::flush`].
    pub(crate) fn flush_books(&mut self, cx: &mut Context<Self>) -> bool {
        let mut saved = true;
        for id in self.books_held() {
            saved &= self.save_book_now(id, cx);
        }
        saved
    }

    /// What books still hold unsaved goes into a file: the window closes or
    /// the app quits (after [`Workspace::flush`]). `false` when something is
    /// in neither: the file could not be written.
    pub(crate) fn recover_books(&mut self, cx: &mut Context<Self>) -> bool {
        let mut kept = true;
        for id in self.books_held() {
            kept &= self.recover_book(id, cx);
        }
        kept
    }

    /// What book `id` could not store goes into a file beside the library.
    /// `false` when it could not be written.
    fn recover_book(&mut self, id: DocumentId, cx: &mut Context<Self>) -> bool {
        let Some(book) = self.book_of(id).filter(|book| !book.writes.is_empty()) else {
            return true;
        };
        let title = self
            .book_session(id)
            .map(|session| super::session_title(&session.title))
            .unwrap_or_default();
        let reason = match &book.failure {
            Some(why) => format!("{CLOSED_BEFORE_SAVED} ({why})"),
            None => CLOSED_BEFORE_SAVED.to_string(),
        };
        let mut kept = book.writes.to_json();
        kept["book"] = serde_json::json!({
            "id": id.0,
            "title": title,
            "sha256": book.manifest.sha256,
        });
        kept["why"] = serde_json::json!(reason);
        let text = serde_json::to_string_pretty(&kept).unwrap_or_default();
        // A quit comes by here twice.
        if book
            .recovered
            .as_ref()
            .is_some_and(|(_, kept)| *kept == text)
        {
            return true;
        }
        let Some(path) = self.write_beside_the_library(id, "", text.clone(), cx) else {
            return false;
        };
        if let Some(book) = self.book_of_mut(id) {
            book.recovered = Some((path.clone(), text));
        }
        let toast = Toast::new(format!(
            "Not saved: {reason}. A copy is in {}.",
            crate::export::short_path(&path)
        ))
        .duration(Duration::from_secs(12))
        .on_action("Show in Finder", move |_, cx| cx.reveal_path(&path));
        self.show_toast(toast, cx);
        true
    }

    /// What an end before could not store of book `id` and put into a file
    /// ([`Self::recover_book`]) goes into the library, and the file goes.
    /// One that cannot be read, or is about another book that had the id,
    /// stays; so does one the library does not take now.
    fn take_back_what_was_kept(
        &mut self,
        id: DocumentId,
        title: &str,
        sha256: &str,
        cx: &mut Context<Self>,
    ) {
        let dir = self.library.read(cx).path().and_then(boards::recovery_dir);
        let Some(files) = dir.and_then(|dir| std::fs::read_dir(dir).ok()) else {
            return;
        };
        let mut files: Vec<(i64, PathBuf)> = files
            .flatten()
            .filter_map(|file| {
                let name = file.file_name();
                Some((books::recovered_at(id, name.to_str()?)?, file.path()))
            })
            .collect();
        if files.is_empty() {
            return;
        }
        files.sort();
        // As it is before any of them: a later file says it newer than an
        // earlier one.
        let library = self.library.read(cx);
        let (Ok(reading), Ok(notes)) = (library.book_reading(id), library.book_notes(id)) else {
            return;
        };
        let fail = books::book_writes_fail(cx);
        let mut taken = false;
        for (then, path) in files {
            let kept = std::fs::read(&path)
                .ok()
                .and_then(|kept| serde_json::from_slice::<serde_json::Value>(&kept).ok())
                .filter(|kept| kept["book"]["sha256"] == sha256);
            let Some(writes) = kept.as_ref().and_then(BookWrites::from_json) else {
                continue;
            };
            let writes = writes.not_newer_there(then, reading.as_ref(), &notes);
            let holds_some = !writes.is_empty();
            if !self.write_book_now(id, writes, fail, cx).failed.is_empty() {
                return;
            }
            taken |= holds_some;
            if let Err(error) = std::fs::remove_file(&path) {
                eprintln!("Inner Word: {} stays: {error}", path.display());
            }
        }
        if taken {
            self.show_toast(
                Toast::new(format!(
                    "What could not be saved of “{title}” when it was closed is in the library now"
                ))
                .success(),
                cx,
            );
        }
    }

    /// Writes `writes` into the library on this thread.
    fn write_book_now(
        &mut self,
        id: DocumentId,
        writes: BookWrites,
        fail: bool,
        cx: &mut Context<Self>,
    ) -> Written {
        self.library.update(cx, |library, cx| {
            writes.write_with(fail, |write| match write {
                OneWrite::Place(place) => library.set_book_place(id, &place, cx).map(Some),
                OneWrite::Put(note) => library.put_book_note(id, &note, cx).map(|_| None),
                OneWrite::Delete(uid) => library.delete_book_note(id, uid, cx).map(|_| None),
            })
        })
    }

    /// Writes `text` into a new file of the folder where things that could
    /// not be saved go; `None` when that failed too, or the library has no
    /// folder.
    fn write_beside_the_library(
        &mut self,
        id: DocumentId,
        what: &str,
        text: String,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let library = self.library.read(cx);
        let now = library.clock().now_ms();
        let dir = library.path().and_then(boards::recovery_dir)?;
        let path = dir.join(books::recovered_file_name(id, what, now));
        match std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, text)) {
            Ok(()) => Some(path),
            Err(error) => {
                eprintln!(
                    "Inner Word: what book {} could not store could not be written to {}: {error}",
                    id.0,
                    path.display()
                );
                None
            }
        }
    }

    /// Where what a book could not store was written, after an end.
    pub fn book_recovered(&self) -> Option<PathBuf> {
        self.book()
            .and_then(|book| Some(book.recovered.as_ref()?.0.clone()))
    }

    // ----- calls ------------------------------------------------------------------------

    /// Runs `call` in the page of book `id` (the open one, or one that is
    /// closing); `None` when it has no view.
    pub(crate) fn book_call(
        &self,
        id: DocumentId,
        call: &Call,
    ) -> Option<pages::Answer<Result<String, String>>> {
        self.book_of(id)?;
        let session = self.book_session(id)?;
        let view = session.view.borrow();
        let view = view.as_ref()?;
        let (tx, rx) = pages::answer();
        view.call(&call.body(), &call.argument(), move |result| {
            tx.send(result)
        });
        Some(rx)
    }

    /// Whether the page of the open book can be asked to do something now;
    /// when not, the reader is told why.
    pub(crate) fn book_answers_or_say(&mut self, cx: &mut Context<Self>) -> bool {
        if self.book_ready() && self.book_is_shown() {
            return true;
        }
        let sentence = self.book_not_ready_sentence(cx);
        self.say_about_page(&sentence, cx);
        false
    }

    /// Whether the open book has a view that shows it, or will.
    pub(crate) fn book_is_shown(&self) -> bool {
        self.book().is_some_and(|book| book.trouble.is_none())
            && self.page.as_ref().is_some_and(|page| {
                page.has_a_view()
                    && !matches!(
                        page.state,
                        PageState::Failed(_) | PageState::Crashed { again: true, .. }
                    )
            })
    }

    fn book_not_ready_sentence(&self, cx: &App) -> String {
        let Some(book) = self.book() else {
            return OPEN_A_BOOK_FIRST.to_string();
        };
        if let Some(trouble) = &book.trouble {
            return trouble.clone();
        }
        match self.page.as_ref().map(|page| &page.state) {
            Some(PageState::Crashed { again: true, .. }) => BOOK_STOPPED.to_string(),
            Some(PageState::Failed(why)) if pages::engine(cx).is_some() => why.clone(),
            Some(PageState::Failed(_)) => books::not_shown_sentence(cx),
            _ => BOOK_LOADING.to_string(),
        }
    }

    /// Asks the open book's page for `call` and hands its answer, read, to
    /// `then`; says why when it cannot be asked.
    fn ask_book<T: serde::de::DeserializeOwned + 'static>(
        &mut self,
        call: Call,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        if !self.book_answers_or_say(cx) {
            return;
        }
        let Some(id) = self.open_book_id() else {
            return;
        };
        let Some(answer) = self.book_call(id, &call) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let Some(Ok(text)) = answer.await else {
                return;
            };
            match calls::answer::<T>(&text) {
                Ok(answer) => {
                    this.update(cx, |this, cx| {
                        if this.open_book_id() == Some(id) {
                            then(this, answer, cx);
                            cx.notify();
                        }
                    })
                    .ok();
                }
                Err(why) => eprintln!("Inner Word: the reader did not {}: {why}", call.name()),
            }
        })
        .detach();
    }

    /// [`Self::ask_book`] for a call whose answer says nothing.
    pub(crate) fn tell_book(&mut self, call: Call, cx: &mut Context<Self>) {
        self.ask_book(call, cx, |_, _: serde_json::Value, _| {});
    }

    /// Asks book `id`'s page for what it has not said yet (at most
    /// [`books::BOOK_COLLECT_PATIENCE`]), takes it in and stores everything;
    /// the task resolves to whether it is all in the library.
    pub fn collect_book(&mut self, id: DocumentId, cx: &mut Context<Self>) -> Task<bool> {
        let answer = self.book_call(id, &Call::Collect);
        let session = self.book_of(id).map(|book| book.session);
        if let Some(book) = self.book_of_mut(id) {
            book.collecting += 1;
        }
        cx.spawn(async move |this, cx| {
            let answer = match answer {
                Some(answer) => {
                    let timer = cx.background_executor().timer(books::BOOK_COLLECT_PATIENCE);
                    crate::pages::within(answer, timer).await.flatten()
                }
                None => None,
            };
            this.update(cx, |this, cx| {
                if this.book_of(id).map(|book| book.session) != session {
                    return true;
                }
                this.take_collected_from_book(id, answer, cx);
                if let Some(book) = this.book_of_mut(id) {
                    book.collecting = book.collecting.saturating_sub(1);
                }
                let saved = this.save_book_now(id, cx);
                cx.notify();
                saved
            })
            .unwrap_or(false)
        })
    }

    fn take_collected_from_book(
        &mut self,
        id: DocumentId,
        answer: Option<Result<String, String>>,
        cx: &mut Context<Self>,
    ) {
        let text = match answer {
            Some(Ok(text)) => text,
            Some(Err(error)) => {
                eprintln!("Inner Word: a book did not say where it is: {error}");
                return;
            }
            None => return,
        };
        // What was posted before the answer is older than what is in it.
        if let Some(inbox) = self.book_session(id).map(|session| session.inbox.clone()) {
            for message in pages::take_book_messages(&inbox) {
                self.take_book_message(id, message, cx);
            }
        }
        match calls::collected(&text) {
            Ok(collected) => {
                for message in collected.messages {
                    self.take_book_message(id, message, cx);
                }
                for unread in collected.unread {
                    eprintln!("Inner Word: a message of a book was dropped: {unread}");
                }
            }
            Err(error) => eprintln!("Inner Word: {error}"),
        }
    }

    // ----- the end of a session --------------------------------------------------------

    /// The session of a book ends (another item opened, the book closed,
    /// trashed or deleted): its view is parked and asked for what it has not
    /// said yet, and goes once that is stored.
    pub(crate) fn end_book_session(
        &mut self,
        mut session: PageSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = session.id;
        session.uncover();
        let can_answer = matches!(&session.item, WebItem::Book(book) if book.ready)
            && session.view.borrow().is_some()
            && !matches!(session.state, PageState::Crashed { again: true, .. });
        if can_answer && let Some(view) = session.view.borrow().as_ref() {
            view.park();
        }
        self.closing_books.push(ClosingBook {
            session,
            then_open: None,
            _task: None,
        });
        // What is known goes now; the page has the last turn at most.
        let saved = self.save_book_now(id, cx);
        if !can_answer {
            if !saved {
                self.recover_book(id, cx);
            }
            self.closing_books
                .retain(|closing| closing.session.id != id);
            return;
        }
        let collect = self.collect_book(id, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            collect.await;
            this.update_in(cx, |this, window, cx| {
                this.closing_book_done(id, window, cx)
            })
            .ok();
        });
        if let Some(closing) = self
            .closing_books
            .iter_mut()
            .find(|closing| closing.session.id == id)
        {
            closing._task = Some(task);
        }
    }

    /// What the closing book `id`'s page held is stored: its view goes, and
    /// the book opens again when it was asked for meanwhile.
    fn closing_book_done(&mut self, id: DocumentId, window: &mut Window, cx: &mut Context<Self>) {
        self.recover_book(id, cx);
        let Some(index) = self
            .closing_books
            .iter()
            .position(|closing| closing.session.id == id)
        else {
            return;
        };
        let closing = self.closing_books.remove(index);
        let then_open = closing.then_open;
        drop(closing);
        if let Some(focus) = then_open {
            self.open_document(id, focus, window, cx);
        }
        cx.notify();
    }

    /// Ends every closing book at once with what the app holds (a close of
    /// the window or a quit whose patience ran out).
    pub(crate) fn finish_closing_books_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for id in self.books_closing() {
            self.save_book_now(id, cx);
            if let Some(closing) = self
                .closing_books
                .iter_mut()
                .find(|closing| closing.session.id == id)
            {
                closing.then_open = None;
            }
            self.closing_book_done(id, window, cx);
        }
    }

    /// Whether a page of a book may know something the app does not (the
    /// last turn, a note half typed): an end asks it first.
    pub fn book_holds_more(&self) -> bool {
        !self.closing_books.is_empty() || (self.book_ready() && self.book_is_shown())
    }

    /// The WebContent process of the open book ended: everything it said is
    /// stored, and the view loads again where the reader was.
    pub(crate) fn book_crashed(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.open_book_id() else {
            return;
        };
        self.save_book_now(id, cx);
        if let Some(book) = self.book_of_mut(id) {
            book.ready = false;
            book.loading_since = Instant::now();
            book.status = books::quiet_status(0);
        }
    }

    /// The file of book `id` was imported again, which put every piece of it
    /// in its place: a page that could not show it tries again.
    pub(crate) fn show_again_if_it_failed(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        if self.book().is_some_and(|book| book.trouble.is_some()) && self.open_book_id() == Some(id)
        {
            self.reload_book(cx);
        }
    }

    /// "Reload book": what the page holds is stored, then it loads again.
    pub(crate) fn reload_book(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.open_book_id() else {
            return;
        };
        let collect = self.collect_book(id, cx);
        cx.spawn(async move |this, cx| {
            let saved = collect.await;
            this.update(cx, |this, cx| {
                if !saved && this.book_of(id).is_some_and(BookState::dirty) {
                    this.toast_error(BOOK_NOT_RELOADED, cx);
                    return;
                }
                let Some(page) = this.page.as_mut().filter(|page| page.id == id) else {
                    return;
                };
                if let WebItem::Book(book) = &mut page.item {
                    book.ready = false;
                    book.trouble = None;
                    book.loading_since = Instant::now();
                    book.status = books::quiet_status(0);
                }
                page.find = None;
                page.state = PageState::Loading;
                if let Some(view) = page.view.borrow().as_ref() {
                    view.set_hidden(false);
                    view.reload();
                }
                this.say_when_it_takes_long(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The look of the app changed: the reader's follows (its page asks the
    /// system for nothing).
    pub(crate) fn tell_the_book_its_theme(&mut self, cx: &mut Context<Self>) {
        let theme = books::reader_theme(cx);
        let Some(id) = self.open_book_id() else {
            return;
        };
        let changed = self.book().is_some_and(|book| {
            book.cell
                .lock()
                .is_ok_and(|mut cell| std::mem::replace(&mut cell.theme, theme) != theme)
        });
        if changed {
            drop(self.book_call(id, &Call::Theme(theme)));
        }
    }

    /// The open book was renamed: what its page would load with says so too.
    pub(crate) fn book_renamed(&mut self) {
        if let (Some(page), Some(book)) = (self.page.as_ref(), self.book())
            && let Ok(mut cell) = book.cell.lock()
        {
            cell.title = super::session_title(&page.title);
        }
    }

    // ----- commands --------------------------------------------------------------------

    /// The Edit menu on a book with the keyboard: Undo and Redo take back
    /// notes, unless something is being typed in the page; the others are
    /// the view's (Copy takes the selected words).
    pub(crate) fn edit_on_book(&mut self, command: EditCommand, window: &Window) -> bool {
        let (Some(id), Some(page)) = (self.open_book_id(), self.page.as_ref()) else {
            return false;
        };
        if !page.focus.is_focused(window) {
            return false;
        }
        let typing = self.book().is_some_and(|book| book.status.editing);
        let web = match command {
            EditCommand::Undo if !typing => {
                drop(self.book_call(id, &Call::Undo));
                return true;
            }
            EditCommand::Redo if !typing => {
                drop(self.book_call(id, &Call::Redo));
                return true;
            }
            EditCommand::Undo => innerword_web::EditCommand::Undo,
            EditCommand::Redo => innerword_web::EditCommand::Redo,
            EditCommand::Copy => innerword_web::EditCommand::Copy,
            EditCommand::Cut => innerword_web::EditCommand::Cut,
            EditCommand::Paste => innerword_web::EditCommand::Paste,
            EditCommand::SelectAll => innerword_web::EditCommand::SelectAll,
        };
        if let Some(view) = page.view.borrow().as_ref() {
            view.edit(web);
        }
        true
    }

    /// The zoom of the open book's page, in percent.
    pub fn book_zoom(&self) -> Option<u32> {
        self.book().map(|book| book.status.zoom)
    }

    /// Zooms the pages of the open book, or the size of its text.
    pub(crate) fn zoom_book(&mut self, to: ZoomTo, cx: &mut Context<Self>) {
        self.tell_book(Call::Zoom(to), cx);
    }

    /// Finds the strip's query in the open book.
    pub(crate) fn find_in_book(
        &mut self,
        query: String,
        backwards: bool,
        case: bool,
        cx: &mut Context<Self>,
    ) {
        if query.is_empty() {
            if let Some(id) = self.open_book_id() {
                drop(self.book_call(
                    id,
                    &Call::Find {
                        query,
                        backwards: false,
                        case,
                    },
                ));
            }
            return;
        }
        let call = Call::Find {
            query: query.clone(),
            backwards,
            case,
        };
        self.ask_book(call, cx, move |this, answer: calls::FindAnswer, cx| {
            if let Some(find) = this.page.as_mut().and_then(|page| page.find.as_mut())
                && find.field.read(cx).text() == query
            {
                find.found = Some(answer.found);
                find.counted = Some((answer.current, answer.total));
            }
        });
    }

    /// Goes to a place of the open book, which can be gone back from.
    pub fn go_in_book(&mut self, place: &Place, cx: &mut Context<Self>) {
        self.tell_book(
            Call::Go {
                place: place.to_json(),
            },
            cx,
        );
    }

    fn book_furthest(&mut self, cx: &mut Context<Self>) {
        self.ask_book(Call::Furthest, cx, |this, answer: calls::Went, cx| {
            if !answer.went {
                this.say_about_page(AT_THE_FURTHEST, cx);
            }
        });
    }

    fn book_back(&mut self, cx: &mut Context<Self>) {
        self.ask_book(Call::Back, cx, |this, answer: calls::Went, cx| {
            if !answer.went {
                this.say_about_page(NOWHERE_TO_GO_BACK, cx);
            }
        });
    }

    /// Chooses a tool of the page, which says itself why one cannot be had.
    fn choose_book_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.book_answers_or_say(cx) {
            return;
        }
        self.give_the_book_the_keyboard(window, cx);
        self.tell_book(Call::Tool(tool), cx);
    }

    /// The open book takes the keyboard (a dialog over it closes).
    fn give_the_book_the_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_modal(window, cx);
        if let Some(focus) = self.page_focus_handle() {
            window.focus(&focus);
        }
    }

    /// "Mark as finished", or as not finished.
    pub fn toggle_book_finished(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let finished = self
            .library
            .read(cx)
            .book_progress(id)
            .is_some_and(|progress| progress.finished);
        let stored = self.library.update(cx, |library, cx| {
            // A book nobody opened has no reading yet to say it in.
            if library.book_reading(id)?.is_none() {
                library.book_opened(id, cx)?;
            }
            library.set_book_finished(id, !finished, cx)
        });
        match stored {
            Ok(_) => {
                if let Some(book) = self.book_of_mut(id) {
                    book.finished = !finished;
                }
                let said = if finished {
                    "Marked as not finished."
                } else {
                    "Marked as finished."
                };
                self.show_toast(Toast::new(said).duration(Duration::from_secs(4)), cx);
            }
            Err(error) => self.toast_error(format!("Could not save it: {error}"), cx),
        }
    }

    /// Goes to the next note of the open book, or the one before; past the
    /// last one it begins again. Pencil strokes of one page are one stop.
    fn step_to_note(&mut self, forward: bool, cx: &mut Context<Self>) {
        if !self.book_answers_or_say(cx) {
            return;
        }
        let Some(book) = self.book() else {
            return;
        };
        let stops = book
            .cell
            .lock()
            .map(|cell| note_stops(cell.notes.values().map(String::as_str)))
            .unwrap_or_default();
        let Some(uid) = next_stop(
            &stops,
            book.at_note.as_deref(),
            book.place.fraction,
            forward,
        ) else {
            self.say_about_page(NO_NOTES_YET, cx);
            return;
        };
        if let Some(id) = self.open_book_id()
            && let Some(book) = self.book_of_mut(id)
        {
            book.at_note = Some(uid.clone());
        }
        self.tell_book(Call::GotoNote { uid }, cx);
    }

    /// "Contents and notes": the list beside the book comes, or goes.
    fn toggle_book_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.book_answers_or_say(cx) {
            return;
        }
        let open = self.book().is_some_and(|book| book.status.side.is_some());
        self.give_the_book_the_keyboard(window, cx);
        let tab = (!open).then_some(Tab::Contents);
        self.tell_book(Call::Side(tab), cx);
    }

    // ----- go to page --------------------------------------------------------------------

    /// "Go to page…": a small picker that takes a page, or a share of the
    /// book, and has the furthest place read and the two ends.
    pub fn show_go_to_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.book_answers_or_say(cx) {
            return;
        }
        let Some(book) = self.book() else {
            return;
        };
        let delegate = GoToPageDelegate {
            workspace: cx.weak_entity(),
            pages: if book.stands_still() { book.pages } else { 0 },
            label: book.label.clone(),
            furthest: (book.furthest > book.place.fraction).then_some(book.furthest),
            rows: Vec::new(),
        };
        self.modal_layer.update(cx, |layer, cx| {
            layer.toggle(window, cx, |window, cx| {
                Picker::modal(delegate, window, cx)
                    .width(px(super::MODAL_WIDTH))
                    .max_visible_rows(6)
            });
        });
    }

    // ----- what the window shows ---------------------------------------------------------

    /// Where the reader is, as the status bar says it: "Page 132 of 400 ·
    /// 33 %", or the chapter in a book whose text flows.
    pub fn book_place_label(&self) -> Option<String> {
        let book = self.book()?;
        let percent = percent_read(book.place.fraction);
        Some(if book.label.is_empty() {
            percent
        } else {
            format!("{} \u{b7} {percent}", book.label)
        })
    }

    /// The save state of the open book: only what needs saying (a write that
    /// failed), because what is read and written is stored as it happens.
    pub fn book_save_label(&self) -> Option<(String, bool)> {
        let book = self.book()?;
        Some(match &book.failure {
            Some(why) => (format!("Not saved, trying again: {why}"), true),
            None if book.dirty() || book.collecting > 0 => ("Saving…".to_string(), false),
            None => ("Saved".to_string(), false),
        })
    }

    /// The items of the status bar's menu about where the reader is.
    pub(crate) fn book_place_items(&self) -> Vec<ContextMenuItem> {
        let Some(book) = self.book() else {
            return Vec::new();
        };
        let shown = book.ready && self.book_is_shown();
        let back = match &book.status.back {
            Some(label) => format!("Back to {label}"),
            None => "Back to Where I Was".to_string(),
        };
        vec![
            ContextMenuItem::action(back, Back).disabled(!shown || book.status.back.is_none()),
            ContextMenuItem::action("Go to Page…", GoToPage).disabled(!shown),
            ContextMenuItem::action(
                format!("Furthest Read \u{b7} {}", percent_read(book.furthest)),
                FurthestRead,
            )
            .disabled(!shown || book.furthest <= book.place.fraction),
            ContextMenuItem::separator(),
            ContextMenuItem::action("Mark as Finished", ToggleFinished).checked(book.finished),
        ]
    }

    /// Everything a book can be asked, for the title's menu, `ctrl-enter`
    /// and the page's right-click menu.
    pub(crate) fn book_menu_items(&self) -> Vec<ContextMenuItem> {
        let mut items = vec![
            ContextMenuItem::action("Highlight", Highlight),
            ContextMenuItem::action("Underline", Underline),
            ContextMenuItem::action("Add Note…", AddNote),
            ContextMenuItem::action("Bookmark", AddBookmark),
            ContextMenuItem::separator(),
            ContextMenuItem::submenu("Tool", self.book_tool_items()),
            ContextMenuItem::action("Contents and Notes", ToggleContents)
                .checked(self.book().is_some_and(|book| book.status.side.is_some())),
            ContextMenuItem::action("Next Note", NextNote),
            ContextMenuItem::action("Previous Note", PreviousNote),
            ContextMenuItem::action("Find in Book…", tools::Find),
            ContextMenuItem::separator(),
        ];
        items.extend(self.book_place_items());
        items.push(ContextMenuItem::separator());
        items.push(ContextMenuItem::action("Export Notes…", ExportNotes));
        items.push(ContextMenuItem::action("Export Book File…", ExportFile));
        items.push(ContextMenuItem::action(
            "Reload Book",
            crate::actions::ReloadPage,
        ));
        items
    }

    /// The app's items of WebKit's own right-click menu in the page.
    pub(crate) fn book_page_menu(&self, cx: &App) -> Vec<pages::PageMenuItem> {
        let shown = self.book_is_shown();
        let still = self.book().is_some_and(BookState::stands_still);
        let item = |title: &str, action: Box<dyn Action>, first: bool| pages::PageMenuItem {
            title: title.to_string(),
            key: pages::key_at_book(action.as_ref(), cx),
            enabled: shown && (still || action.name() != Pencil.name()),
            separator_before: first,
            action,
        };
        vec![
            item("Highlight", Box::new(Highlight), true),
            item("Underline", Box::new(Underline), false),
            item("Add Note…", Box::new(AddNote), false),
            item("Bookmark", Box::new(AddBookmark), false),
            item("Read", Box::new(Read), true),
            item("Pencil", Box::new(Pencil), false),
            item("Highlighter", Box::new(Highlighter), false),
            item("Write on the Page", Box::new(WriteOnPage), false),
            item("Eraser", Box::new(Eraser), false),
            item("Next Page", Box::new(NextPage), true),
            item("Previous Page", Box::new(PreviousPage), false),
            item("Back to Where I Was", Box::new(Back), false),
            item("Go to Page…", Box::new(GoToPage), false),
            item("Go to Furthest Read", Box::new(FurthestRead), false),
            item("Mark as Finished or Not", Box::new(ToggleFinished), false),
            item("Contents and Notes", Box::new(ToggleContents), true),
            item("Next Note", Box::new(NextNote), false),
            item("Previous Note", Box::new(PreviousNote), false),
            item("Find in Book…", Box::new(tools::Find), false),
            item("Export Notes…", Box::new(ExportNotes), true),
            item("Export Book File…", Box::new(ExportFile), false),
            item("Reload Book", Box::new(crate::actions::ReloadPage), false),
        ]
    }

    fn book_tool_items(&self) -> Vec<ContextMenuItem> {
        let tool = self.book().map(|book| book.status.tool);
        let still = self.book().is_some_and(BookState::stands_still);
        vec![
            ContextMenuItem::action("Read", Read).checked(tool == Some(Tool::Read)),
            ContextMenuItem::action("Pencil", Pencil)
                .checked(tool == Some(Tool::Pencil))
                .disabled(!still),
            ContextMenuItem::action("Highlighter", Highlighter)
                .checked(tool == Some(Tool::Highlighter)),
            ContextMenuItem::action("Write on the Page", WriteOnPage)
                .checked(tool == Some(Tool::Write)),
            ContextMenuItem::action("Eraser", Eraser).checked(tool == Some(Tool::Eraser)),
        ]
    }

    /// `ctrl-enter` on a book: its menu at the top left of the page.
    pub(crate) fn open_book_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.page.as_ref() else {
            return;
        };
        let origin = page
            .bounds
            .get()
            .map(|bounds| bounds.origin + point(px(8.), px(8.)))
            .unwrap_or_default();
        let focus = page.focus.clone();
        let mut items = vec![
            ContextMenuItem::action("Copy", innerword_editor::actions::Copy),
            ContextMenuItem::action("Undo", innerword_editor::actions::Undo)
                .disabled(!self.book().is_some_and(|book| book.status.can_undo)),
            ContextMenuItem::action("Redo", innerword_editor::actions::Redo)
                .disabled(!self.book().is_some_and(|book| book.status.can_redo)),
            ContextMenuItem::separator(),
        ];
        items.extend(self.book_menu_items());
        ContextMenu::open_for(&focus, origin, items, window, cx);
    }

    /// The native web view of the open book (scripted runs: `book:press:`).
    pub fn book_native_view(&self) -> Option<*mut std::ffi::c_void> {
        let page = self.page.as_ref().filter(|page| page.is_book())?;
        let view = page.view.borrow();
        view.as_ref()?.as_webkit().map(|web| web.native_view())
    }

    /// One line about the open book, for the `state` step, or `none`:
    /// `id=12 kind=pdf state=loaded page=132/400 fraction=0.33 furthest=0.41
    /// tool=read notes=7 dirty=no back=no finished=no focus=book closing=no`.
    pub fn describe_book(&self, window: &Window, cx: &App) -> String {
        let (Some(page), Some(book)) = (self.page.as_ref(), self.book()) else {
            return "none".to_string();
        };
        let state = match &page.state {
            PageState::Failed(why) => format!("failed:{why:?}"),
            PageState::Crashed { again: true, .. } => "stopped".to_string(),
            _ if book.trouble.is_some() => {
                format!("trouble:{:?}", book.trouble.as_deref().unwrap_or_default())
            }
            _ if book.ready => "loaded".to_string(),
            PageState::Crashed { .. } => "crashed".to_string(),
            _ => "loading".to_string(),
        };
        let at = match (&book.place.spot, book.pages) {
            (Spot::Page { page, .. }, pages) if pages > 0 => format!("page={}/{pages}", page + 1),
            _ => format!("place={:?}", book.label),
        };
        let yes = |is: bool| if is { "yes" } else { "no" };
        let focus = if page.focus.is_focused(window) {
            "book"
        } else if page.focus.contains_focused(window, cx) {
            "find"
        } else {
            "elsewhere"
        };
        let find = match &page.find {
            Some(find) => format!(
                " find={:?}:{}",
                find.field.read(cx).text(),
                match (find.found, find.counted) {
                    (Some(true), Some((current, total))) => format!("{current}/{total}"),
                    (Some(true), None) => "found".to_string(),
                    (Some(false), _) => "not-found".to_string(),
                    (None, _) => "unasked".to_string(),
                }
            ),
            None => String::new(),
        };
        format!(
            "id={} kind={} state={state} {at} fraction={:.4} furthest={:.4} tool={} notes={} \
             dirty={} back={} finished={} side={} zoom={}%{find} overlay={} focus={focus} \
             closing={}",
            page.id.0,
            book.manifest.kind.as_str(),
            book.place.fraction,
            book.furthest,
            tool_name(book.status.tool),
            book.notes(),
            yes(book.dirty()),
            book.status.back.as_deref().unwrap_or("no"),
            yes(book.finished),
            match book.status.side {
                Some(Tab::Contents) => "contents",
                Some(Tab::Notes) => "notes",
                Some(Tab::Bookmarks) => "bookmarks",
                None => "none",
            },
            book.status.zoom,
            page.overlay.describe(),
            yes(!self.closing_books.is_empty()),
        )
    }

    /// The notes of the open book as Markdown, as the app holds them.
    pub fn book_notes_text(&self) -> String {
        let (Some(page), Some(book)) = (self.page.as_ref(), self.book()) else {
            return String::new();
        };
        let mut notes: Vec<Note> = book
            .cell
            .lock()
            .map(|cell| {
                cell.notes
                    .values()
                    .filter_map(|json| Note::from_json(json).ok())
                    .collect()
            })
            .unwrap_or_default();
        notes.sort_by(|a, b| a.sort.total_cmp(&b.sort));
        innerword_book::notes_as_markdown(
            &super::session_title(&page.title),
            &book.manifest.authors,
            &notes,
        )
    }

    /// What stands where the book would be when it is not shown (no engine,
    /// a page that failed) or the fake engine shows it: why, its place, its
    /// notes.
    pub(crate) fn render_book_stand_in(
        &self,
        why: Option<String>,
        reload: bool,
        cx: &App,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let title = self
            .page
            .as_ref()
            .map(|page| super::session_title(&page.title))
            .unwrap_or_default();
        let place = self
            .book_place_label()
            .map(|label| format!("You are at: {label}"));
        let line = move |text: String| {
            div()
                .text_size(UI_TEXT_SM)
                .text_color(colors.muted)
                .whitespace_normal()
                .child(text)
        };
        div()
            .id("book-stand-in")
            .debug_selector(|| "book-stand-in".into())
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w(px(640.))
                    .max_w_full()
                    .py(SPACE_4)
                    .px(SPACE_4)
                    .flex()
                    .flex_col()
                    .gap(SPACE_3)
                    .children(why.map(|why| {
                        div()
                            .text_size(UI_TEXT_SM)
                            .text_color(colors.faint)
                            .child(why)
                    }))
                    .when(reload, |el| {
                        el.child(
                            Button::new("book-reload", "Reload").on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(crate::actions::ReloadPage), cx);
                            }),
                        )
                    })
                    .child(div().text_color(colors.ink).child(title))
                    .children(place.map(line))
                    .child(line(self.book_notes_text().chars().take(20_000).collect())),
            )
            .into_any_element()
    }

    /// The handlers of an open book on the workspace root, so that its
    /// commands work wherever the keyboard is in the window; and the commands
    /// of a text, which say what a book is instead.
    pub(crate) fn book_actions(
        &self,
        root: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use crate::actions::*;
        use innerword_comments as comments;
        fn say<A: Action>(
            root: gpui::Stateful<gpui::Div>,
            sentence: &'static str,
            cx: &mut Context<Workspace>,
        ) -> gpui::Stateful<gpui::Div> {
            root.capture_action(cx.listener(move |this, _: &A, _, cx| {
                cx.stop_propagation();
                this.say_about_page(sentence, cx);
            }))
        }
        fn tell<A: Action>(
            root: gpui::Stateful<gpui::Div>,
            call: Call,
            cx: &mut Context<Workspace>,
        ) -> gpui::Stateful<gpui::Div> {
            root.on_action(cx.listener(move |this, _: &A, _, cx| this.tell_book(call.clone(), cx)))
        }
        fn choose<A: Action>(
            root: gpui::Stateful<gpui::Div>,
            tool: Tool,
            cx: &mut Context<Workspace>,
        ) -> gpui::Stateful<gpui::Div> {
            root.on_action(
                cx.listener(move |this, _: &A, window, cx| this.choose_book_tool(tool, window, cx)),
            )
        }
        let mark = |kind| Call::Mark { kind, color: None };
        let mut root = root
            .on_action(cx.listener(|this, _: &Back, _, cx| this.book_back(cx)))
            .on_action(cx.listener(|this, _: &FurthestRead, _, cx| this.book_furthest(cx)))
            .on_action(
                cx.listener(|this, _: &GoToPage, window, cx| this.show_go_to_page(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleFinished, _, cx| {
                if let Some(id) = this.open_book_id() {
                    this.toggle_book_finished(id, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextNote, _, cx| this.step_to_note(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousNote, _, cx| this.step_to_note(false, cx)))
            .on_action(
                cx.listener(|this, _: &ToggleContents, window, cx| {
                    this.toggle_book_side(window, cx)
                }),
            )
            // A field opens in the page: it has the keyboard then.
            .on_action(cx.listener(|this, _: &AddNote, window, cx| {
                if this.book_answers_or_say(cx) {
                    this.give_the_book_the_keyboard(window, cx);
                    this.tell_book(Call::NoteHere, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ExportNotes, window, cx| {
                if let Some(id) = this.open_book_id() {
                    this.export_book_notes(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ExportFile, window, cx| {
                if let Some(id) = this.open_book_id() {
                    this.export_book_file(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenContextMenu, window, cx| {
                this.give_the_book_the_keyboard(window, cx);
                this.open_book_menu(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReloadPage, _, cx| this.reload_book(cx)))
            .on_action(cx.listener(|this, _: &SaveNow, _, cx| {
                if let Some(id) = this.open_book_id() {
                    this.collect_book(id, cx).detach();
                }
            }))
            // Duplicate while a book is open: its page is asked first, so that a
            // copy of it has the last turn and the last line too.
            .capture_action(
                cx.listener(|this, _: &innerword_library::Duplicate, _, cx| {
                    let Some(id) = this.open_book_id().filter(|_| this.book_holds_more()) else {
                        return;
                    };
                    cx.stop_propagation();
                    let collect = this.collect_book(id, cx);
                    let panel = this.panel.clone();
                    cx.spawn(async move |_, cx| {
                        collect.await;
                        panel
                            .update(cx, |panel, cx| panel.duplicate_selected(cx))
                            .ok();
                    })
                    .detach();
                }),
            )
            .on_action(cx.listener(|this, _: &tools::Find, window, cx| {
                this.open_find_strip(None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &tools::FindAndReplace, window, cx| {
                this.open_find_strip(None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &tools::FindNext, window, cx| {
                this.find_in_page(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &tools::FindPrevious, window, cx| {
                this.find_in_page(true, window, cx)
            }));
        root = tell::<NextPage>(root, Call::Turn(Turn::Next), cx);
        root = tell::<PreviousPage>(root, Call::Turn(Turn::Previous), cx);
        root = tell::<Highlight>(root, mark(MarkKind::Highlight), cx);
        root = tell::<Underline>(root, mark(MarkKind::Underline), cx);
        root = tell::<AddBookmark>(root, Call::Bookmark, cx);
        root = choose::<Read>(root, Tool::Read, cx);
        root = choose::<Pencil>(root, Tool::Pencil, cx);
        root = choose::<Highlighter>(root, Tool::Highlighter, cx);
        root = choose::<WriteOnPage>(root, Tool::Write, cx);
        root = choose::<Eraser>(root, Tool::Eraser, cx);
        root = say::<OpenDocumentSettings>(root, NO_SETTINGS_ON_A_BOOK, cx);
        root = say::<TogglePageView>(root, NO_SETTINGS_ON_A_BOOK, cx);
        root = say::<TogglePageOrientation>(root, NO_SETTINGS_ON_A_BOOK, cx);
        root = say::<IncreaseBodyTextSize>(root, NO_SETTINGS_ON_A_BOOK, cx);
        root = say::<DecreaseBodyTextSize>(root, NO_SETTINGS_ON_A_BOOK, cx);
        root = say::<IncreaseLineHeight>(root, NO_SETTINGS_ON_A_BOOK, cx);
        root = say::<DecreaseLineHeight>(root, NO_SETTINGS_ON_A_BOOK, cx);
        root = say::<UseTitleFromText>(root, TITLE_OF_A_BOOK, cx);
        root = say::<ChooseSpellingLanguage>(root, NO_SPELLING_ON_A_BOOK, cx);
        root = say::<comments::AddComment>(root, NO_COMMENTS_ON_A_BOOK, cx);
        root = say::<comments::NextComment>(root, NO_COMMENTS_ON_A_BOOK, cx);
        root = say::<comments::PreviousComment>(root, NO_COMMENTS_ON_A_BOOK, cx);
        root = say::<comments::FocusComments>(root, NO_COMMENTS_ON_A_BOOK, cx);
        root = say::<comments::ToggleComments>(root, NO_COMMENTS_ON_A_BOOK, cx);
        root = say::<comments::ToggleShowResolved>(root, NO_COMMENTS_ON_A_BOOK, cx);
        root = say::<ToggleVimMode>(root, NO_VIM_ON_A_BOOK, cx);
        root = say::<innerword_vim_mode::ToggleVimMode>(root, NO_VIM_ON_A_BOOK, cx);
        root = say::<crate::zoom::LifeSize>(root, NO_PAPER_ON_A_BOOK, cx);
        root = say::<crate::zoom::Automatic>(root, NO_PAPER_ON_A_BOOK, cx);
        root = say::<ShowVersionHistory>(root, NO_VERSIONS_OF_A_BOOK, cx);
        root = say::<Print>(root, NO_PRINT_OF_A_BOOK, cx);
        root = say::<ExportPdf>(root, NO_PRINT_OF_A_BOOK, cx);
        root = say::<CopyPageAddress>(root, "A book has no address.", cx);
        root = say::<OpenPageAddress>(root, "A book has no address.", cx);
        if !self.assistant.shown {
            return root;
        }
        say::<AskAssistant>(root, NOT_SENT_TO_THE_ASSISTANT, cx)
    }

    /// The names of the actions the palette leaves out while a book is open:
    /// what acts on a text, and what would only say what a book is.
    pub(crate) fn commands_not_for_the_open_book(&self, cx: &App) -> Vec<&'static str> {
        use crate::{actions::*, zoom};
        use innerword_spell::actions as spell;
        let mut names: Vec<&'static str> = self
            .text_commands
            .iter()
            .map(|action| action.name())
            .collect();
        let only_say: [&dyn Action; 23] = [
            &spell::NextMisspelling,
            &spell::PreviousMisspelling,
            &spell::ShowSuggestions,
            &spell::LearnSpelling,
            &spell::UnlearnSpelling,
            &spell::IgnoreSpelling,
            &OpenDocumentSettings,
            &TogglePageView,
            &TogglePageOrientation,
            &IncreaseBodyTextSize,
            &DecreaseBodyTextSize,
            &IncreaseLineHeight,
            &DecreaseLineHeight,
            &UseTitleFromText,
            &ChooseSpellingLanguage,
            &zoom::LifeSize,
            &zoom::Automatic,
            &CopyPageAddress,
            &OpenPageAddress,
            &ToggleVimMode,
            &AskAssistant,
            &ShowVersionHistory,
            &Print,
        ];
        names.extend(only_say.iter().map(|action| action.name()));
        names.push(ExportPdf.name());
        names.extend(
            crate::commands::all(cx)
                .iter()
                .filter(|command| command.category.as_ref() == innerword_comments::CATEGORY)
                .map(|command| command.action_name()),
        );
        let find: [&dyn Action; 4] = [
            &tools::Find,
            &tools::FindAndReplace,
            &tools::FindNext,
            &tools::FindPrevious,
        ];
        names.retain(|name| !find.iter().any(|action| action.name() == *name));
        if !self.book_is_shown() {
            // Its page is not there: what acts in it can do nothing.
            names.extend(Self::commands_in_the_page_of_a_book());
        } else if !self.book().is_some_and(BookState::stands_still) {
            names.push(Pencil.name());
        }
        names
    }

    /// The commands that act in the page of a book.
    fn commands_in_the_page_of_a_book() -> Vec<&'static str> {
        let in_the_page: [&dyn Action; 17] = [
            &NextPage,
            &PreviousPage,
            &Back,
            &GoToPage,
            &FurthestRead,
            &Read,
            &Pencil,
            &Highlighter,
            &WriteOnPage,
            &Eraser,
            &Highlight,
            &Underline,
            &AddNote,
            &AddBookmark,
            &NextNote,
            &PreviousNote,
            &ToggleContents,
        ];
        in_the_page.iter().map(|action| action.name()).collect()
    }

    /// The commands only a book has, which the palette leaves out while none
    /// is open.
    pub(crate) fn book_only_commands() -> Vec<&'static str> {
        let mut names = Self::commands_in_the_page_of_a_book();
        names.extend([ToggleFinished.name(), ExportNotes.name(), ExportFile.name()]);
        names
    }

    /// The palette's title of a command while a book is open, where its own
    /// title names a text or a page.
    pub(crate) fn book_title_of(command: &mut innerword_ui::CommandDescriptor, finished: bool) {
        let title = match command.action_name() {
            name if name == crate::actions::RenameDocument.name() => "Rename book",
            name if name == crate::actions::FocusEditor.name() => "Go to book",
            name if name == crate::actions::ReloadPage.name() => "Reload book",
            name if name == ToggleFinished.name() && finished => "Mark as not finished",
            _ => return,
        };
        let old = std::mem::replace(&mut command.title, title.into());
        command.keywords.push(old);
    }

    /// Whether the item `id` is a book, by the library's row.
    pub(crate) fn is_book(&self, id: DocumentId, cx: &App) -> bool {
        self.kind_of(id, cx) == Some(DocumentKind::Book)
    }
}

/// Whether `rev` is not older than what was taken of the note `uid`; it is
/// the newest then.
fn newer(revs: &mut HashMap<String, u64>, uid: &str, rev: u64) -> bool {
    match revs.get_mut(uid) {
        Some(known) if *known > rev => false,
        Some(known) => {
            *known = rev;
            true
        }
        None => {
            revs.insert(uid.to_string(), rev);
            true
        }
    }
}

fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Read => "read",
        Tool::Pencil => "pencil",
        Tool::Highlighter => "highlighter",
        Tool::Write => "write",
        Tool::Eraser => "eraser",
    }
}

/// Where "Next note" stops: the notes in the book's order (their sort and
/// their uid), the pencil strokes of one page as one.
fn note_stops<'a>(notes: impl Iterator<Item = &'a str>) -> Vec<(f64, String)> {
    let mut notes: Vec<Note> = notes
        .filter_map(|json| Note::from_json(json).ok())
        .collect();
    notes.sort_by(|a, b| a.sort.total_cmp(&b.sort));
    let mut drawn_on: Option<u32> = None;
    notes
        .into_iter()
        .filter(|note| {
            if note.kind() != NoteKind::Ink {
                return true;
            }
            debug_assert!(matches!(note.written, NoteBody::Ink(_)));
            let page = note.place.page();
            let again = page.is_some() && page == drawn_on;
            drawn_on = page;
            !again
        })
        .map(|note| (note.sort, note.uid))
        .collect()
}

/// The stop after `at` (the note gone to last), or after the place
/// `fraction`; the first one after the last.
fn next_stop(
    stops: &[(f64, String)],
    at: Option<&str>,
    fraction: f64,
    forward: bool,
) -> Option<String> {
    let count = stops.len();
    if count == 0 {
        return None;
    }
    let from = at.and_then(|uid| stops.iter().position(|(_, stop)| stop == uid));
    let next = match (from, forward) {
        (Some(ix), true) => (ix + 1) % count,
        (Some(ix), false) => (ix + count - 1) % count,
        (None, true) => stops
            .iter()
            .position(|(sort, _)| *sort > fraction)
            .unwrap_or(0),
        (None, false) => stops
            .iter()
            .rposition(|(sort, _)| *sort < fraction)
            .unwrap_or(count - 1),
    };
    Some(stops[next].1.clone())
}

/// Posts a message of the reader's page through the inbox.
pub(crate) fn post_book_message(inbox: &pages::SharedInbox, body: String) {
    match innerword_book_web::bridge::parse(&body) {
        Ok(message) => pages::post(inbox, pages::PageEvent::Book(message)),
        Err(error) => eprintln!("Inner Word: a message of a book was dropped: {error}"),
    }
}

// ----- go to page ------------------------------------------------------------------------

/// Somewhere "Go to page…" can go.
#[derive(Clone, Debug, PartialEq)]
enum Destination {
    /// A page, from 0.
    Page(u32),
    /// A share of the book, 0 to 1.
    Share(f64),
    Furthest,
}

/// What `query` names in a book of `pages` pages (0: its text flows and a
/// number is a percentage).
fn destination(query: &str, pages: u32) -> Option<Destination> {
    let query = query.trim();
    let (number, percent) = match query.strip_suffix('%') {
        Some(number) => (number.trim(), true),
        None => (query, pages == 0),
    };
    if percent {
        let share: f64 = number.replace(',', ".").parse().ok()?;
        return (0.0..=100.0)
            .contains(&share)
            .then_some(Destination::Share(share / 100.0));
    }
    let page: u32 = number.parse().ok()?;
    (1..=pages)
        .contains(&page)
        .then(|| Destination::Page(page - 1))
}

/// The picker of "Go to page…".
pub struct GoToPageDelegate {
    workspace: WeakEntity<Workspace>,
    /// How many pages the book has; 0 when its text flows.
    pages: u32,
    /// Where the reader is, in words.
    label: String,
    furthest: Option<f64>,
    rows: Vec<(String, String, Destination)>,
}

/// The picker of "Go to page…" as a modal view.
pub type GoToPagePicker = Picker<GoToPageDelegate>;

impl PickerDelegate for GoToPageDelegate {
    fn update_matches(&mut self, query: &str, _: &mut Window, _: &mut Context<Picker<Self>>) {
        self.rows.clear();
        if query.trim().is_empty() {
            if let Some(furthest) = self.furthest {
                self.rows.push((
                    "Furthest read".to_string(),
                    percent_read(furthest),
                    Destination::Furthest,
                ));
            }
            self.rows.push((
                "Beginning of the book".to_string(),
                String::new(),
                Destination::Share(0.0),
            ));
            self.rows.push((
                "End of the book".to_string(),
                String::new(),
                match self.pages {
                    0 => Destination::Share(1.0),
                    pages => Destination::Page(pages - 1),
                },
            ));
            return;
        }
        if let Some(to) = destination(query, self.pages) {
            let title = match &to {
                Destination::Page(page) => format!("Page {} of {}", page + 1, self.pages),
                Destination::Share(share) => {
                    format!("{} % of the book", (share * 1000.0).round() / 10.0)
                }
                Destination::Furthest => String::new(),
            };
            self.rows.push((title, String::new(), to));
        }
    }

    fn entry_count(&self) -> usize {
        self.rows.len()
    }

    fn entry(&self, ix: usize, _: &App) -> PickerEntry {
        let (title, detail, _) = &self.rows[ix];
        PickerItem::new(title.clone()).detail(detail.clone()).into()
    }

    fn placeholder(&self) -> gpui::SharedString {
        match self.pages {
            0 => format!(
                "Go to a share of the book, 0 to 100 % (now: {})",
                self.label
            )
            .into(),
            pages => format!("Go to a page, 1 to {pages}, or a share such as 33 %").into(),
        }
    }

    fn empty_text(&self, _: &str) -> gpui::SharedString {
        match self.pages {
            0 => "Type a number from 0 to 100".into(),
            pages => format!("Type a page from 1 to {pages}, or a share such as 33 %").into(),
        }
    }

    fn confirm(
        &mut self,
        ix: usize,
        _secondary: bool,
        window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) -> bool {
        let Some((_, _, to)) = self.rows.get(ix).cloned() else {
            return false;
        };
        let pages = self.pages;
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.give_the_book_the_keyboard(window, cx);
                match to {
                    Destination::Page(page) => {
                        let place = Place {
                            spot: Spot::Page { page, y: 0.0 },
                            fraction: f64::from(page) / f64::from(pages.max(1)),
                        };
                        workspace.go_in_book(&place, cx);
                    }
                    Destination::Share(share) => {
                        workspace.go_in_book(&Place::at_fraction(share), cx)
                    }
                    Destination::Furthest => workspace.book_furthest(cx),
                }
            })
            .ok();
        true
    }
}

impl Workspace {
    /// The open "Go to page…" picker, for tests.
    pub fn go_to_page_picker(&self, cx: &App) -> Option<Entity<GoToPagePicker>> {
        self.modal_layer.read(cx).active::<GoToPagePicker>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_a_page_and_a_percent_a_share() {
        assert_eq!(destination("132", 400), Some(Destination::Page(131)));
        assert_eq!(destination(" 1 ", 400), Some(Destination::Page(0)));
        assert_eq!(destination("400", 400), Some(Destination::Page(399)));
        assert_eq!(destination("401", 400), None);
        assert_eq!(destination("0", 400), None);
        assert_eq!(destination("33%", 400), Some(Destination::Share(0.33)));
        assert_eq!(destination("50", 0), Some(Destination::Share(0.5)));
        assert_eq!(destination("12,5 %", 0), Some(Destination::Share(0.125)));
        assert_eq!(destination("101", 0), None);
        assert_eq!(destination("NaN", 0), None);
        assert_eq!(destination("preface", 400), None);
    }

    #[test]
    fn the_notes_are_gone_through_in_the_order_of_the_book_and_around() {
        let note = |uid: u32, kind: &str, page: u32, data: &str| {
            format!(
                r#"{{"uid":"{uid:032x}","kind":"{kind}","place":{{"page":{page},"y":0,"fraction":{f}}},"sort":{f},"data":{data},"quote":"","text":""}}"#,
                f = f64::from(page) / 10.0
            )
        };
        let ink = r#"{"color":"red","width":0.004,"points":[[0.1,0.2,0.5]]}"#;
        let notes = [
            note(1, "ink", 2, ink),
            note(2, "ink", 2, ink),
            note(3, "bookmark", 7, "{}"),
            note(4, "ink", 5, ink),
        ];
        let stops = note_stops(notes.iter().map(String::as_str));
        let uid = |n: u32| format!("{n:032x}");
        assert_eq!(
            stops.iter().map(|(_, uid)| uid.clone()).collect::<Vec<_>>(),
            [uid(1), uid(4), uid(3)],
            "two strokes of one page are one stop"
        );
        assert_eq!(next_stop(&stops, None, 0.3, true), Some(uid(4)));
        assert_eq!(next_stop(&stops, None, 0.3, false), Some(uid(1)));
        assert_eq!(next_stop(&stops, Some(&uid(3)), 0.3, true), Some(uid(1)));
        assert_eq!(next_stop(&stops, Some(&uid(1)), 0.3, false), Some(uid(3)));
        assert_eq!(next_stop(&[], None, 0.3, true), None);
    }
}
