//! Books on the app's side (docs/books-design.md, section 6): what an open
//! book's view is served, and the fake engine's book, on which the tests
//! read.
//!
//! What an open book does (its place, its notes, its commands) is
//! [`crate::workspace`]'s `book.rs`, how books are added its
//! `book_import.rs`. This module is what they stand on:
//!
//! - **The source** ([`LibraryBookSource`]) serves the reader's bundle and
//!   two paths of its own: `book.json`, made from a [`BookCell`] that the
//!   session keeps as things are now, so a load at any time (the first, a
//!   reload after a crash) begins where the reader is, with every note; and
//!   `_book`, the bytes of the book, read from the library in the ranges the
//!   page asks for and never held whole.
//! - **The bridge's messages only post**, as a whiteboard's do: the view's
//!   `message` callback reads the body (`innerword_book_web::bridge::parse`)
//!   and posts it to the view's inbox.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex},
};

use gpui::{App, Global};
use innerword_book::Manifest;
use innerword_book_web::{
    Assets, Opening, Settings, Theme,
    bridge::{By, Layout, Message, Placed, Ready, Status, Tab, Tool},
};
use innerword_library::{
    DocumentId, Library, StoreError,
    store::{FileId, ImageFile},
};
use innerword_ui::theme::ActiveTheme as _;
use innerword_web::{LargeFile, PageSource, ServedFile};
use serde_json::{Value, json, value::RawValue};

use crate::pages::{Answer, AnswerTx, FakePages, FakeView, SharedInbox};

/// The key context of the element of an open book.
pub const BOOK_VIEW: &str = "BookView";

/// The setting of the library that keeps how books are shown, one for every
/// book: `innerword_book_web::Settings` as JSON.
pub const READER_SETTING: &str = "book.reader";

/// What a run without a page engine says over a book.
pub const NOT_SHOWN_IN_THIS_RUN: &str = "Books are not shown in this run.";

/// How long an end of a book's session waits for the page to hand over what
/// it has not posted yet (`collect`): the last turn of a page, a line half
/// drawn, a note half typed.
pub const BOOK_COLLECT_PATIENCE: std::time::Duration = std::time::Duration::from_secs(1);

/// The message of a write that a test lets fail.
pub const FAILED_ON_PURPOSE: &str = "the library is busy";

/// What a book leaves free on the disk, beside itself and its copy among the
/// backups: the texts are saved on the same one.
pub const ROOM_LEFT: u64 = 200 * 1024 * 1024;

// ----- what a test does to the writes ------------------------------------------------

/// What tests do to the writes of open books: let them fail, and hold back
/// the answers of the background ones.
#[derive(Default)]
struct WriteLevers {
    fail: bool,
    held: bool,
    waiting: Vec<AnswerTx<()>>,
}

impl Global for WriteLevers {}

/// From now on every write of a book's place and notes fails as a store
/// error does, until called again with `false` (tests).
pub fn fail_book_writes(cx: &mut App, fail: bool) {
    cx.default_global::<WriteLevers>().fail = fail;
}

/// Whether [`fail_book_writes`] is on.
pub(crate) fn book_writes_fail(cx: &App) -> bool {
    cx.try_global::<WriteLevers>().is_some_and(|it| it.fail)
}

/// From now on the answer of a background write of a book waits, after its
/// write, until [`release_book_writes`] (tests).
pub fn hold_book_writes(cx: &mut App) {
    cx.default_global::<WriteLevers>().held = true;
}

/// Lets the answers held by [`hold_book_writes`] through, and every later
/// one.
pub fn release_book_writes(cx: &mut App) {
    let levers = cx.default_global::<WriteLevers>();
    levers.held = false;
    for waiter in levers.waiting.drain(..) {
        waiter.send(());
    }
}

/// What a background write waits for before its answer is taken: nothing,
/// unless a test holds the answers.
pub(crate) fn book_write_gate(cx: &mut App) -> Option<Answer<()>> {
    if !cx.try_global::<WriteLevers>().is_some_and(|it| it.held) {
        return None;
    }
    let (tx, rx) = crate::pages::answer();
    cx.global_mut::<WriteLevers>().waiting.push(tx);
    Some(rx)
}

/// How much the disk has left, as a test wants it.
struct PretendedFreeSpace(u64);

impl Global for PretendedFreeSpace {}

/// From now on the disk of every library has `bytes` left when a book is
/// added (tests).
pub fn pretend_free_space(bytes: u64, cx: &mut App) {
    cx.set_global(PretendedFreeSpace(bytes));
}

pub(crate) fn pretended_free_space(cx: &App) -> Option<u64> {
    cx.try_global::<PretendedFreeSpace>().map(|it| it.0)
}

// ----- names and sentences ------------------------------------------------------------

/// The host of a book's origin, `innerword-page://<host>/`: its id and the
/// moment its row was made, never a page's origin or a whiteboard's, for the
/// reasons [`crate::pages::page_host`] gives.
pub fn book_host(id: DocumentId, created_at: i64) -> String {
    format!("book-{}-{created_at}", id.0)
}

/// Why the library did not take something, in a reader's words where there
/// are some.
pub(crate) fn why(error: &StoreError) -> String {
    if error.is_disk_full() {
        "the disk is full".to_string()
    } else if error.is_busy() {
        "another program is writing to the library".to_string()
    } else {
        error.to_string()
    }
}

/// "640 MB" or "2.4 GB".
pub(crate) fn size_in_words(bytes: u64) -> String {
    let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    match gb >= 1.0 {
        true => format!("{gb:.1} GB"),
        false => format!("{} MB", (gb * 1024.0).round()),
    }
}

/// The endings of files that are read in as books when they are dropped,
/// and of the ones that are told apart only to say why they cannot be.
const BOOK_ENDINGS: [&str; 20] = [
    "pdf", "epub", "mobi", "azw", "azw3", "azw4", "prc", "pdb", "fb2", "fbz", "cbz", "kfx", "kf8",
    "tpz", "azw1", "cbr", "cb7", "djvu", "djv", "acsm",
];

/// Whether a file that was dropped is taken as a book, by its name (what it
/// is, its bytes say when it is read). A book that is a folder (an EPUB as
/// Apple's Books keeps it) is one too, and the import says why it cannot be
/// read.
pub fn is_book_input(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let ends = |ending: &str| {
        name.strip_suffix(ending)
            .is_some_and(|rest| rest.len() > 1 && rest.ends_with('.'))
    };
    if path.is_dir() {
        return ends("epub");
    }
    ends("fb2.zip") || BOOK_ENDINGS.iter().any(|ending| ends(ending))
}

/// What a book is called when it names no title of its own: the name of its
/// file without the ending.
pub fn input_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let stem = if is_book_input(path) {
        let stem = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(stem, _)| stem);
        stem.strip_suffix(".fb2").unwrap_or(stem)
    } else {
        &name
    };
    stem.to_string()
}

/// The name of the file in the recovery folder that keeps what a book could
/// not store: `book-12-1731600000000.json`, or `book-12-note-….json` for a
/// single note (`what`).
pub fn recovered_file_name(id: DocumentId, what: &str, now_ms: i64) -> String {
    let what = if what.is_empty() {
        String::new()
    } else {
        format!("{what}-")
    };
    format!("book-{}-{what}{now_ms}.json", id.0)
}

/// When the file `name` ([`recovered_file_name`]) kept what book `id` could
/// not store; `None` for any other file, and for a single note's.
pub(crate) fn recovered_at(id: DocumentId, name: &str) -> Option<i64> {
    name.strip_prefix(&format!("book-{}-", id.0))?
        .strip_suffix(".json")?
        .parse()
        .ok()
}

/// The sentence of pages' engine worded for books, as
/// [`crate::boards::whiteboards_sentence`] words it for whiteboards.
pub fn books_sentence(pages: &str) -> String {
    if pages == crate::pages::NOT_SHOWN_IN_THIS_RUN {
        return NOT_SHOWN_IN_THIS_RUN.to_string();
    }
    pages
        .replacen("Pages need", "Books need", 1)
        .replacen("what pages need to stay offline", "what books need", 1)
        .replacen("what pages need", "what books need", 1)
}

/// What a book says where it cannot be shown: this macOS is too old, or the
/// run has no engine.
pub fn not_shown_sentence(cx: &App) -> String {
    books_sentence(&crate::pages::not_shown_sentence(cx))
}

/// The look of the app as the reader knows it.
pub(crate) fn reader_theme(cx: &App) -> Theme {
    if cx.theme().colors.appearance.is_dark() {
        Theme::Night
    } else {
        Theme::Paper
    }
}

/// How books are shown, as the library keeps it; the reader's own beginning
/// where nothing was kept or it cannot be read.
pub fn reader_settings(library: &Library) -> Settings {
    library
        .store()
        .setting::<Value>(READER_SETTING)
        .ok()
        .flatten()
        .and_then(|value| Settings::from_json(&value.to_string()).ok())
        .unwrap_or_default()
}

// ----- the bundle ---------------------------------------------------------------------

/// The reader's bundle, looked for once per run.
struct Bundle(Result<Arc<Assets>, String>);
impl Global for Bundle {}

/// The bundle of the page a book is read in (`innerword_book_web::Assets::find`:
/// `Contents/Resources/Reader` in the app bundle, the crate's `dist/`
/// otherwise), found once. `Err` says why there is none.
pub fn assets(cx: &mut App) -> Result<Arc<Assets>, String> {
    if !cx.has_global::<Bundle>() {
        let found = Assets::find().map(Arc::new);
        cx.set_global(Bundle(found));
    }
    cx.global::<Bundle>().0.clone()
}

// ----- what the view's source serves ----------------------------------------------------

/// What an open book's page is given when it loads, as it is now: the
/// session keeps it, the scheme handler reads it on a background queue.
#[derive(Clone, Debug)]
pub struct BookCell {
    pub manifest: Arc<Manifest>,
    /// The title the library shows.
    pub title: String,
    /// Where the reader is, as JSON; `None`: the beginning.
    pub place: Option<String>,
    /// The furthest they read, as JSON.
    pub furthest: Option<String>,
    /// Every note as JSON, by its uid.
    pub notes: BTreeMap<String, String>,
    pub settings: Settings,
    pub theme: Theme,
}

/// A [`BookCell`] shared with a view's source.
pub type SharedCell = Arc<Mutex<BookCell>>;

impl BookCell {
    /// `book.json`.
    pub fn book_json(&self) -> String {
        let notes: Vec<String> = self.notes.values().cloned().collect();
        Opening {
            kind: self.manifest.kind.as_str(),
            title: &self.title,
            authors: &self.manifest.authors,
            name: &self.manifest.name,
            len: self.manifest.len,
            place: self.place.as_deref(),
            furthest: self.furthest.as_deref(),
            notes: &notes,
            settings: &self.settings,
            theme: self.theme,
        }
        .to_json()
    }
}

/// How many pieces of a book the source keeps in memory (a piece is up to
/// 8 MB; a PDF reads the end of its file and the page that is shown in
/// turns).
const PIECES_KEPT: usize = 2;

/// Where the pieces of a book are read from.
enum Pieces {
    /// `images.db` beside the library, through a read-only connection of the
    /// source's own.
    Disk {
        file: ImageFile,
        /// The pieces read last, the newest first.
        kept: Vec<(usize, Arc<[u8]>)>,
    },
    /// A library in memory (tests): every piece, read when the view was made.
    Memory(HashMap<usize, Arc<[u8]>>),
}

/// The files of an open book's view.
pub struct LibraryBookSource {
    assets: Arc<Assets>,
    cell: SharedCell,
    manifest: Arc<Manifest>,
    pieces: Mutex<Pieces>,
}

impl LibraryBookSource {
    /// The source of a book of `library` whose changing parts are in `cell`.
    pub fn new(assets: Arc<Assets>, library: &Library, cell: SharedCell) -> LibraryBookSource {
        let manifest = cell
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .manifest
            .clone();
        let pieces = match library.path() {
            Some(database) => Pieces::Disk {
                file: ImageFile::read_only(database),
                kept: Vec::new(),
            },
            None => Pieces::Memory(
                manifest
                    .parts
                    .iter()
                    .enumerate()
                    .filter_map(|(ix, part)| {
                        let id = FileId::parse(&part.file)?;
                        let bytes = library.store().file_bytes(&id).ok()??;
                        Some((ix, Arc::from(bytes)))
                    })
                    .collect(),
            ),
        };
        LibraryBookSource {
            assets,
            cell,
            manifest,
            pieces: Mutex::new(pieces),
        }
    }

    /// The bytes of the piece `ix`.
    fn piece(&self, ix: usize) -> Option<Arc<[u8]>> {
        let id = FileId::parse(&self.manifest.parts.get(ix)?.file)?;
        match &mut *self.pieces.lock().ok()? {
            Pieces::Memory(pieces) => pieces.get(&ix).cloned(),
            Pieces::Disk { file, kept } => {
                if let Some(at) = kept.iter().position(|(kept, _)| *kept == ix) {
                    let found = kept.remove(at);
                    kept.insert(0, found.clone());
                    return Some(found.1);
                }
                let bytes: Arc<[u8]> = Arc::from(file.file_bytes(&id).ok()??);
                kept.insert(0, (ix, bytes.clone()));
                kept.truncate(PIECES_KEPT);
                Some(bytes)
            }
        }
    }

    /// The `len` bytes of the book from `from` on.
    fn range(&self, from: u64, len: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            let (ix, at) = self.manifest.part_of(from + out.len() as u64)?;
            let piece = self.piece(ix)?;
            let rest = piece.get(at as usize..)?;
            if rest.is_empty() {
                return None;
            }
            let take = rest.len().min(len - out.len());
            out.extend_from_slice(&rest[..take]);
        }
        Some(out)
    }
}

impl PageSource for LibraryBookSource {
    fn file(&self, path: &str) -> Option<ServedFile> {
        let path = path.trim_start_matches('/');
        if path == innerword_book_web::BOOK_JSON {
            let text = self.cell.lock().ok()?.book_json();
            return Some(ServedFile {
                media_type: "application/json".to_string(),
                bytes: Arc::from(text.into_bytes()),
            });
        }
        let media_type = self.assets.get(path)?.media_type.clone();
        Some(ServedFile {
            media_type,
            bytes: Arc::from(self.assets.read(path)?.ok()?),
        })
    }

    fn large_file(&self, path: &str) -> Option<LargeFile> {
        (path.trim_start_matches('/') == innerword_book_web::BOOK_PATH).then(|| LargeFile {
            media_type: self.manifest.kind.media_type().to_string(),
            bytes: self.manifest.len,
        })
    }

    fn read_part(&self, path: &str, from: u64, len: usize) -> Option<Vec<u8>> {
        if path.trim_start_matches('/') != innerword_book_web::BOOK_PATH {
            return None;
        }
        self.range(from, len)
    }
}

// ----- the fake engine's book ------------------------------------------------------------

/// What answers a call of the fake page.
type Done = Box<dyn FnOnce(Result<String, String>)>;

/// The book a fake view shows: how many pages it has, where it is, and what
/// it was asked. It answers the calls as the real page does, as far as the
/// app can tell the two apart.
#[derive(Default)]
pub struct FakeBook {
    /// The book of the open view.
    pub(crate) open: Option<DocumentId>,
    /// `(book, the book.json it was served)` of every load, in order.
    opened: Vec<(DocumentId, String)>,
    ready: bool,
    flowing: bool,
    pages: u32,
    page: u32,
    back: Vec<u32>,
    status: Option<Status>,
    rev: u64,
    made: u32,
    /// What was not posted yet: only `collect` hands it over.
    unposted: Vec<String>,
    calls: Vec<String>,
    collects: usize,
    collects_held: bool,
    waiting_collects: Vec<(Done, String)>,
    pub(crate) parked: bool,
    /// What a find looks in.
    words: String,
}

/// What a page says about itself before it said anything.
pub(crate) fn quiet_status(rev: u64) -> Status {
    Status {
        rev,
        tool: Tool::Read,
        pointer_down: false,
        editing: false,
        can_undo: false,
        can_redo: false,
        back: None,
        selection: false,
        zoom: 100,
        find: None,
        side: None,
    }
}

fn raw(text: String) -> Box<RawValue> {
    RawValue::from_string(text).unwrap_or_else(|_| RawValue::NULL.to_owned())
}

impl FakeBook {
    fn load(&mut self, id: DocumentId, book_json: String) {
        let place = serde_json::from_str::<Value>(&book_json)
            .ok()
            .and_then(|book| book["place"]["page"].as_u64());
        self.page = place.unwrap_or(0) as u32;
        self.opened.push((id, book_json));
        self.open = Some(id);
        self.ready = false;
        self.parked = false;
        self.back.clear();
        self.unposted.clear();
        self.status = Some(quiet_status(self.rev));
    }

    /// A new load of the same view.
    pub(crate) fn reload(&mut self, book_json: String) {
        if let Some(id) = self.open {
            self.load(id, book_json);
        }
    }

    fn status(&mut self) -> &mut Status {
        self.status.get_or_insert_with(|| quiet_status(0))
    }

    fn place_json(&self) -> (String, f64, String) {
        let pages = self.pages.max(1);
        let fraction = f64::from(self.page) / f64::from(pages);
        if self.flowing {
            let place = json!({
                "cfi": format!("epubcfi(/6/{}!/4/2)", 2 * self.page + 2),
                "fraction": fraction,
            });
            return (
                place.to_string(),
                fraction,
                format!("Chapter {}", self.page + 1),
            );
        }
        (
            json!({ "page": self.page, "y": 0.0, "fraction": fraction }).to_string(),
            fraction,
            format!("Page {} of {pages}", self.page + 1),
        )
    }

    fn placed(&mut self, by: By) -> Message {
        self.rev += 1;
        let (place, fraction, label) = self.place_json();
        Message::Place(Placed {
            rev: self.rev,
            place: raw(place),
            fraction,
            label,
            by,
        })
    }

    fn status_message(&mut self) -> Message {
        let (rev, back) = (
            self.rev,
            self.back.last().map(|at| format!("page {}", at + 1)),
        );
        let status = self.status();
        status.rev = rev;
        status.back = back;
        Message::Status(status.clone())
    }

    /// A note as the page makes one, of `kind`, where the reader is.
    fn note(&mut self, kind: &str, data: Value, quote: &str, text: &str) -> (String, Message) {
        self.made += 1;
        self.rev += 1;
        let uid = format!("{:032x}", self.made);
        let (place, fraction, _) = self.place_json();
        let note = json!({
            "uid": uid,
            "kind": kind,
            "place": serde_json::from_str::<Value>(&place).unwrap_or_default(),
            "sort": fraction,
            "data": data,
            "quote": quote,
            "text": text,
        });
        let message = Message::Note {
            rev: self.rev,
            note: raw(note.to_string()),
        };
        (uid, message)
    }
}

impl FakePages {
    /// Posts `message` as the open book's page would.
    pub fn post_book(&self, message: Message) {
        let events = self.state.borrow().events.clone();
        if let Some(events) = events {
            events.message(message.to_json());
        }
    }

    fn post_book_status(&self) {
        let status = self.book.borrow_mut().status_message();
        self.post_book(status);
    }

    /// The page of the open book is there: it has `pages` pages that stand
    /// still, or flows (`pages` then are its chapters), and says where it
    /// opened.
    pub fn book_ready(&self, layout: Layout, pages: u32) {
        let ready = {
            let mut book = self.book.borrow_mut();
            book.ready = true;
            book.flowing = layout == Layout::Flowing;
            book.pages = pages;
            Message::Ready(Ready {
                layout,
                pages: if layout == Layout::Fixed { pages } else { 0 },
                title: String::new(),
                authors: Vec::new(),
            })
        };
        self.post_book(ready);
        let placed = self.book.borrow_mut().placed(By::Reading);
        self.post_book(placed);
        self.post_book_status();
    }

    /// `(book, the book.json it was served)` of every load of a book.
    pub fn books_opened(&self) -> Vec<(DocumentId, String)> {
        self.book.borrow().opened.clone()
    }

    /// The reader reads on to `page` (from 0), which the page posts.
    pub fn read_to(&self, page: u32) {
        let placed = {
            let mut book = self.book.borrow_mut();
            book.page = page;
            book.placed(By::Reading)
        };
        self.post_book(placed);
    }

    /// The reader reads on to `page` and the page has not posted it yet: only
    /// a collect brings it.
    pub fn read_to_unposted(&self, page: u32) {
        let mut book = self.book.borrow_mut();
        book.page = page;
        let placed = book.placed(By::Reading).to_json();
        book.unposted.push(placed);
    }

    /// A line is drawn on the page that is shown; answers its uid. With
    /// `posted` false only a collect brings it.
    pub fn draw_in_book(&self, posted: bool) -> String {
        let data =
            json!({ "color": "red", "width": 0.004, "points": [[0.1, 0.2, 0.5], [0.3, 0.4, 0.5]] });
        self.note_in_book("ink", data, "", "", posted)
    }

    /// A note of any kind is made where the reader is; answers its uid.
    pub fn note_in_book(
        &self,
        kind: &str,
        data: Value,
        quote: &str,
        text: &str,
        posted: bool,
    ) -> String {
        let (uid, message) = self.book.borrow_mut().note(kind, data, quote, text);
        if posted {
            self.post_book(message);
        } else {
            self.book.borrow_mut().unposted.push(message.to_json());
        }
        uid
    }

    /// The note `uid` is deleted in the page.
    pub fn delete_in_book(&self, uid: &str) {
        let rev = {
            let mut book = self.book.borrow_mut();
            book.rev += 1;
            book.rev
        };
        self.post_book(Message::NoteGone {
            rev,
            uid: uid.to_string(),
        });
    }

    /// Changes what the page says about itself and posts it.
    pub fn set_book_status(&self, change: impl FnOnce(&mut Status)) {
        change(self.book.borrow_mut().status());
        self.post_book_status();
    }

    /// The words a find of the open book looks in.
    pub fn set_book_words(&self, words: &str) {
        self.book.borrow_mut().words = words.to_string();
    }

    /// Every call made into the page of a book, `collect` left out: its name
    /// and its argument.
    pub fn book_calls(&self) -> Vec<String> {
        self.book.borrow().calls.clone()
    }

    /// Forgets the calls made so far.
    pub fn forget_book_calls(&self) {
        self.book.borrow_mut().calls.clear();
    }

    /// How often a book's page was asked for what it had not posted.
    pub fn book_collects(&self) -> usize {
        self.book.borrow().collects
    }

    /// From now on the answer of a book's `collect` waits for
    /// [`FakePages::release_book_collects`].
    pub fn hold_book_collects(&self) {
        self.book.borrow_mut().collects_held = true;
    }

    /// Answers the collects that wait, and every later one at once.
    pub fn release_book_collects(&self) {
        let waiting = {
            let mut book = self.book.borrow_mut();
            book.collects_held = false;
            std::mem::take(&mut book.waiting_collects)
        };
        for (done, answer) in waiting {
            done(Ok(answer));
        }
    }

    /// Whether the view of a book that is closing was parked out of sight.
    pub fn book_parked(&self) -> bool {
        self.book.borrow().parked
    }
}

impl FakeView {
    /// A view of the book `id`: it loads what `cell` holds now, as the real
    /// view fetches `book.json`.
    pub fn new_book(
        pages: Rc<FakePages>,
        id: DocumentId,
        host: &str,
        cell: SharedCell,
        events: Rc<dyn innerword_web::PageEvents>,
        inbox: SharedInbox,
    ) -> FakeView {
        let mut view = FakeView::new(
            pages.clone(),
            id,
            host,
            innerword_book_web::ENTRY,
            "",
            events,
            inbox,
        );
        let json = cell.lock().map(|cell| cell.book_json()).unwrap_or_default();
        pages.book.borrow_mut().load(id, json);
        view.book = Some(id);
        view.book_cell = Some(cell);
        view
    }

    /// Runs the call `body` of the reader's page on the fake book.
    pub(crate) fn call_book(&self, body: &str, argument: &str, done: Done) {
        let pages = self.pages.clone();
        let name = body.split('"').nth(1).unwrap_or_default().to_string();
        let argument: Value = serde_json::from_str(argument).unwrap_or(Value::Null);
        let refused = |done: Done| {
            done(Ok(
                json!({ "ok": false, "why": "no book is open" }).to_string()
            ))
        };
        if name == "collect" {
            let mut book = pages.book.borrow_mut();
            book.collects += 1;
            let messages = std::mem::take(&mut book.unposted);
            let answer = format!(r#"{{"ok":true,"messages":[{}]}}"#, messages.join(","));
            if book.collects_held {
                book.waiting_collects.push((done, answer));
                return;
            }
            drop(book);
            done(Ok(answer));
            return;
        }
        {
            let mut book = pages.book.borrow_mut();
            book.calls.push(format!("{name} {argument}"));
            if !book.ready && name != "theme" {
                drop(book);
                refused(done);
                return;
            }
        }
        let mut posts: Vec<Message> = Vec::new();
        let answer = {
            let mut book = pages.book.borrow_mut();
            let last = book.pages.saturating_sub(1);
            match name.as_str() {
                "turn" => {
                    let on = argument["by"].as_i64() == Some(1) || argument["to"] == "right";
                    let at = book.page;
                    book.page = if on {
                        (at + 1).min(last)
                    } else {
                        at.saturating_sub(1)
                    };
                    posts.push(book.placed(By::Reading));
                    json!({ "ok": true })
                }
                "go" => {
                    let at = book.page;
                    book.back.push(at);
                    let pages = f64::from(book.pages);
                    let fraction = argument["place"]["fraction"].as_f64().unwrap_or(0.0);
                    let to = argument["place"]["page"]
                        .as_u64()
                        .map_or((fraction * pages) as u32, |page| page as u32);
                    book.page = to.min(last);
                    posts.push(book.placed(By::Jump));
                    json!({ "ok": true })
                }
                "back" => {
                    let from = book.back.pop();
                    if let Some(page) = from {
                        book.page = page;
                        posts.push(book.placed(By::Reading));
                    }
                    json!({ "ok": true, "went": from.is_some() })
                }
                "furthest" => json!({ "ok": true, "went": true }),
                "tool" => {
                    if argument["name"] == "pencil" && book.flowing {
                        let tool = book.status().tool;
                        json!({ "ok": true, "tool": tool, "why": "Drawing needs pages that stand still." })
                    } else {
                        if let Ok(tool) = serde_json::from_value(argument["name"].clone()) {
                            book.status().tool = tool;
                        }
                        json!({ "ok": true, "tool": argument["name"] })
                    }
                }
                "bookmark" => {
                    posts.push(book.note("bookmark", json!({}), "", "").1);
                    json!({ "ok": true, "bookmarked": true })
                }
                "mark" => {
                    if book.status().selection {
                        let kind = argument["kind"].as_str().unwrap_or("highlight").to_string();
                        let data = json!({ "color": "yellow", "boxes": [{ "page": book.page, "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.02 }] });
                        let (uid, note) = book.note(&kind, data, "the selected words", "");
                        posts.push(note);
                        json!({ "ok": true, "marked": true, "uid": uid })
                    } else {
                        json!({ "ok": true, "marked": false })
                    }
                }
                "undo" | "redo" => json!({ "ok": true, "changed": 1 }),
                "zoom" => {
                    let now = book.status().zoom;
                    let percent = match argument["to"].as_str() {
                        Some("in") => now + 10,
                        Some("out") => now.saturating_sub(10),
                        Some(_) => 100,
                        None => argument["percent"].as_u64().unwrap_or(100) as u32,
                    };
                    book.status().zoom = percent;
                    json!({ "ok": true, "percent": percent })
                }
                "find" => {
                    let query = argument["query"].as_str().unwrap_or_default().to_string();
                    let (words, query) = if argument["case"] == true {
                        (book.words.clone(), query)
                    } else {
                        (book.words.to_lowercase(), query.to_lowercase())
                    };
                    let total = if query.is_empty() {
                        0
                    } else {
                        words.matches(&query).count()
                    };
                    json!({ "ok": true, "found": total > 0, "current": total.min(1), "total": total })
                }
                "side" => {
                    book.status().side =
                        serde_json::from_value::<Option<Tab>>(argument["tab"].clone())
                            .unwrap_or_default();
                    json!({ "ok": true })
                }
                _ => json!({ "ok": true }),
            }
        };
        for message in posts {
            pages.post_book(message);
        }
        pages.post_book_status();
        done(Ok(answer.to_string()));
    }
}
