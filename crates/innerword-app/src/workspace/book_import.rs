//! Adding books in the app (docs/books-design.md, section 6): File > Import
//! Book…, the library's menus, and files dropped on the sidebar, on an open
//! page or book, or on the text.
//!
//! One gesture (one choice in the panel, one drop) is one piece of work with
//! one summary. A file is read on a thread of its own: told by its bytes
//! what it is, cut into pieces, each stored as it is read through a
//! connection of the thread's own, so that a book of a gigabyte neither
//! fills the memory nor holds up a save. Then its row is written, on the
//! main thread. Nothing of the file is changed or interpreted.
//!
//! - **A file the library has already** (its SHA-256) opens the book that is
//!   there, with its place and its notes; one in the trash comes back.
//! - **A refusal** is a sentence: alone it is the toast, among several books
//!   "Show Why" has them all ([`crate::page_report`]).
//! - **Cancel** stops between two pieces. What was stored of a book that is
//!   not added in the end (cancelled, the disk full, its row not written)
//!   goes again at once ([`NewBookFile`]), or a disk that a book filled
//!   would have nothing left for the next save of a text.
//! - **A book needs its size twice**, once in the library and once in the
//!   copy among the backups, and [`books::ROOM_LEFT`] stays free beside it:
//!   where the disk has less, nothing is stored and the sentence says so.
//! - A note says what is going on after [`NOTE_DELAY`], and behaves
//!   as the note about pages does (`page_import.rs`).

use std::{
    collections::VecDeque,
    fs::File,
    io::Seek,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use gpui::{AsyncWindowContext, Context, Entity, Task, WeakEntity, Window, prelude::*};
use innerword_book::{Manifest, Pieces, Refusal, Stopped, sniff};
use innerword_library::{
    DocumentId, FolderId, StoreError,
    store::{FileId, NewBookFile, free_space},
};
use innerword_ui::{
    ModalPlacement, Toast, ToastLayer,
    toast::{MAX_VISIBLE, ToastId},
};

use super::{
    Workspace,
    page_import::{NOTE_DELAY, SUMMARY_STAYS},
};
use crate::{
    actions::{CancelAddingBooks, ContinueReading, ImportBook, ShowBookReport},
    books,
    live::Handoff,
    pages::{self, Answer, AnswerTx},
};

/// How long the note stays by itself: it is taken away when the work ends.
const NOTE_STAYS: Duration = Duration::from_secs(60 * 60);

/// What came of one file of a gesture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BookOutcome {
    /// Stored, as `id`; `bytes` is how long its file is.
    Added { id: DocumentId, bytes: u64 },
    /// The library had this very file already, as `id`; it came back from
    /// the trash when it was there.
    AlreadyThere { id: DocumentId, from_trash: bool },
    /// Not stored; the sentence says why.
    NotAdded { sentence: String },
    /// Not begun, or stopped halfway: adding books was cancelled.
    Cancelled,
}

/// One file of a gesture, its name (the book's title once it is in the
/// library) and what came of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddedBook {
    pub path: PathBuf,
    pub name: String,
    pub outcome: BookOutcome,
}

/// What one gesture came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BooksReport {
    pub books: Vec<AddedBook>,
    /// What was dropped beside the books and is none.
    pub left_out: Vec<PathBuf>,
    pub cancelled: bool,
}

/// "1 book" / "3 books".
fn books_counted(count: usize) -> String {
    match count {
        1 => "1 book".to_string(),
        count => format!("{count} books"),
    }
}

impl BooksReport {
    fn count(&self, which: impl Fn(&BookOutcome) -> bool) -> usize {
        self.books
            .iter()
            .filter(|book| which(&book.outcome))
            .count()
    }

    /// How many books were added.
    pub fn added(&self) -> usize {
        self.count(|outcome| matches!(outcome, BookOutcome::Added { .. }))
    }

    /// How many the library had already.
    pub fn there_already(&self) -> usize {
        self.count(|outcome| matches!(outcome, BookOutcome::AlreadyThere { .. }))
    }

    /// How many are not in the library.
    pub fn not_added(&self) -> usize {
        self.books.len() - self.added() - self.there_already()
    }

    /// The books that are in the library now, in order.
    pub fn ids(&self) -> Vec<DocumentId> {
        self.books
            .iter()
            .filter_map(|book| match book.outcome {
                BookOutcome::Added { id, .. } | BookOutcome::AlreadyThere { id, .. } => Some(id),
                _ => None,
            })
            .collect()
    }

    /// Whether the summary leaves something unsaid that "Show Why" says: of
    /// several files one was refused, or some were left out.
    pub fn needs_why(&self) -> bool {
        let refused = self.count(|outcome| matches!(outcome, BookOutcome::NotAdded { .. })) > 0;
        (refused && self.books.len() > 1) || (!self.left_out.is_empty() && !self.books.is_empty())
    }

    /// "3 files were not books and were left out".
    pub fn left_out_sentence(count: usize) -> String {
        match count {
            1 => "1 file was not a book and was left out".to_string(),
            count => format!("{count} files were not books and were left out"),
        }
    }

    /// What the summary toast says.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        let (added, there, not) = (self.added(), self.there_already(), self.not_added());
        if self.cancelled {
            parts.push(match added {
                0 => "Stopped adding books: none was added".to_string(),
                added => format!("Stopped adding books: {} added", books_counted(added)),
            });
        } else if let [book] = self.books.as_slice() {
            let name = &book.name;
            parts.push(match &book.outcome {
                BookOutcome::Added { .. } => format!("Added “{name}”"),
                BookOutcome::AlreadyThere {
                    from_trash: false, ..
                } => format!("“{name}” is in the library already"),
                BookOutcome::AlreadyThere {
                    from_trash: true, ..
                } => format!("“{name}” was in the trash and is back, with your place and notes"),
                BookOutcome::NotAdded { sentence } => sentence.trim_end_matches('.').to_string(),
                BookOutcome::Cancelled => format!("“{name}” was not added"),
            });
        } else if !self.books.is_empty() {
            let mut counts = Vec::new();
            if added > 0 || (there == 0 && not == 0) {
                counts.push(format!("{} added", books_counted(added)));
            }
            if there > 0 {
                counts.push(format!("{there} in the library already"));
            }
            if not > 0 {
                counts.push(format!("{not} not added"));
            }
            parts.push(counts.join(", "));
        }
        if !self.left_out.is_empty() {
            parts.push(Self::left_out_sentence(self.left_out.len()));
        }
        parts.join(". ")
    }
}

/// One choice in the open panel, or one drop.
struct Gesture {
    inputs: Vec<PathBuf>,
    left_out: Vec<PathBuf>,
    folder: Option<FolderId>,
    done: AnswerTx<BooksReport>,
}

/// The gesture that is being worked on.
struct Current {
    inputs: Vec<PathBuf>,
    report: BooksReport,
    folder: Option<FolderId>,
    done: AnswerTx<BooksReport>,
    /// The item that was open when it began: its first book opens only when
    /// nothing else was opened since.
    open_at_start: Option<DocumentId>,
}

/// The book that is being read in now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookProgressNow {
    /// Which one of the gesture, from 1, and of how many.
    pub index: usize,
    pub total: usize,
    pub name: String,
    /// How much of its file was read, in percent.
    pub percent: u8,
}

/// What the workspace keeps about adding books.
#[derive(Default)]
pub(crate) struct AddingBooks {
    queue: VecDeque<Gesture>,
    current: Option<Current>,
    progress: Option<BookProgressNow>,
    running: bool,
    /// Set by Cancel: the thread that reads looks at it between two pieces.
    stop: Arc<AtomicBool>,
    task: Option<Task<()>>,
    note_task: Option<Task<()>>,
    note: Option<ToastId>,
    note_message: String,
    /// The report of the last gesture that ended: what Show Why shows.
    report: Option<BooksReport>,
}

impl Workspace {
    // ----- what is going on -----------------------------------------------------------

    /// Whether books are being added.
    pub fn is_adding_books(&self) -> bool {
        self.adding_books.running
    }

    /// The note about the books that are being added, while it is up.
    pub fn adding_books_note(&self) -> Option<ToastId> {
        self.adding_books.note
    }

    /// The report of the last gesture of adding books that ended.
    pub fn last_books_report(&self) -> Option<&BooksReport> {
        self.adding_books.report.as_ref()
    }

    /// One part of the `state` line of a scripted run: `idle`, or
    /// `2/3 "Walden" 40%`.
    pub fn describe_adding_books(&self) -> String {
        match &self.adding_books.progress {
            Some(now) if self.adding_books.running => format!(
                "{}/{} {:?} {}%",
                now.index, now.total, now.name, now.percent
            ),
            _ if self.adding_books.running => "starting".to_string(),
            _ => "idle".to_string(),
        }
    }

    // ----- the commands ---------------------------------------------------------------

    /// The handlers of adding books and of "Continue reading", on the
    /// workspace root whatever is open.
    pub(crate) fn adding_books_actions(
        &self,
        mut root: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        root = root
            .on_action(cx.listener(|this, _: &ImportBook, window, cx| {
                let folder = this.panel.read(cx).selected_folder();
                this.choose_books_to_import(folder, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ContinueReading, window, cx| {
                this.continue_reading(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowBookReport, window, cx| {
                this.show_books_report(window, cx);
            }));
        if self.adding_books.running {
            root = root.on_action(cx.listener(|this, _: &CancelAddingBooks, _, cx| {
                this.cancel_adding_books(cx);
            }));
        }
        root
    }

    /// "Import Book…": asks for files (the open panel, or what a test named)
    /// and adds each as a book in `folder`.
    pub fn choose_books_to_import(
        &mut self,
        folder: Option<FolderId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = pages::choose_files(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = chosen.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                // Whatever was chosen as a book is tried: its bytes say what
                // it is, not its name.
                this.import_books(paths, Vec::new(), folder, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Adds the files `paths` as books in `folder`, one after the other;
    /// `left_out` was dropped with them and is counted. Answers with the
    /// gesture's report when it is done; `None` when nothing was given.
    pub fn import_books(
        &mut self,
        paths: Vec<PathBuf>,
        left_out: Vec<PathBuf>,
        folder: Option<FolderId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Answer<BooksReport>> {
        if paths.is_empty() {
            return None;
        }
        let (done, answer) = pages::answer();
        self.adding_books.queue.push_back(Gesture {
            inputs: paths,
            left_out,
            folder,
            done,
        });
        if !self.adding_books.running {
            self.start_adding_books(window, cx);
        }
        cx.notify();
        Some(answer)
    }

    /// "Cancel adding books": the book that is being read in is given up and
    /// none is begun any more. A book already stored stays.
    pub fn cancel_adding_books(&mut self, cx: &mut Context<Self>) {
        if !self.adding_books.running {
            return;
        }
        self.adding_books.stop.store(true, Ordering::Release);
        self.adding_books.task = None;
        if let Some(current) = self.adding_books.current.take() {
            self.end_book_gesture(current, true, cx);
        }
        for gesture in std::mem::take(&mut self.adding_books.queue) {
            gesture.done.send(BooksReport {
                books: gesture.inputs.iter().map(|path| cancelled(path)).collect(),
                left_out: gesture.left_out,
                cancelled: true,
            });
        }
        self.adding_books_ended(cx);
    }

    /// "Show the report of the books added last".
    pub fn show_books_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(report) = self.adding_books.report.clone() else {
            self.show_toast(
                Toast::new("No books were added since Inner Word was opened"),
                cx,
            );
            return;
        };
        self.modal_layer.update(cx, |layer, cx| {
            let view = cx.new(|cx| crate::page_report::PageReport::of_books(&report, cx));
            layer.show_with_placement(view, ModalPlacement::Center, window, cx);
        });
    }

    // ----- the work -------------------------------------------------------------------

    fn start_adding_books(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding_books.running = true;
        self.adding_books.stop = Arc::default();
        self.adding_books.progress = None;
        self.adding_books.note = None;
        self.adding_books.note_message.clear();
        self.adding_books.note_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTE_DELAY).await;
            this.update(cx, |this, cx| this.show_books_note(cx)).ok();
        }));
        self.adding_books.task = Some(cx.spawn_in(window, async move |this, cx| {
            add_all(this, cx).await;
        }));
    }

    fn begin_book_gesture(&mut self) -> Option<Vec<PathBuf>> {
        let gesture = self.adding_books.queue.pop_front()?;
        self.adding_books.current = Some(Current {
            inputs: gesture.inputs.clone(),
            report: BooksReport {
                left_out: gesture.left_out,
                ..BooksReport::default()
            },
            folder: gesture.folder,
            done: gesture.done,
            open_at_start: self.open_item_id(),
        });
        Some(gesture.inputs)
    }

    fn set_books_progress(&mut self, progress: BookProgressNow, cx: &mut Context<Self>) {
        self.adding_books.progress = Some(progress);
        self.refresh_books_note(cx);
        cx.notify();
    }

    /// Writes the row of a book whose pieces are stored, unless the library
    /// has the same file already.
    fn store_book_row(
        &mut self,
        manifest: &Manifest,
        name: &str,
        cx: &mut Context<Self>,
    ) -> (String, BookOutcome) {
        let title = match manifest.title.trim() {
            "" => name.to_string(),
            title => title.to_string(),
        };
        let folder = self
            .adding_books
            .current
            .as_ref()
            .and_then(|current| current.folder);
        let there = self.library.read(cx).book_by_sha256(&manifest.sha256);
        if let Ok(Some(meta)) = there {
            let from_trash = meta.trashed_at.is_some();
            let title = super::session_title(&meta.title);
            if from_trash {
                let restored = self
                    .library
                    .update(cx, |library, cx| library.restore_document(meta.id, cx));
                if let Err(error) = restored {
                    let sentence =
                        format!("“{title}” is in the trash and could not be put back ({error}).");
                    return (title, BookOutcome::NotAdded { sentence });
                }
            }
            self.show_again_if_it_failed(meta.id, cx);
            let outcome = BookOutcome::AlreadyThere {
                id: meta.id,
                from_trash,
            };
            return (title, outcome);
        }
        let json = manifest.to_json();
        let created = self.library.update(cx, |library, cx| {
            match library.create_book(folder, &title, &json, cx) {
                // The folder went meanwhile.
                Err(StoreError::NotFound { .. }) if folder.is_some() => {
                    library.create_book(None, &title, &json, cx)
                }
                created => created,
            }
        });
        let outcome = match created {
            Ok(meta) => BookOutcome::Added {
                id: meta.id,
                bytes: manifest.len,
            },
            Err(error) => BookOutcome::NotAdded {
                sentence: not_stored(&title, &error),
            },
        };
        (title, outcome)
    }

    /// One file is done: noted, and the first book of the gesture opens.
    fn book_done(&mut self, book: AddedBook, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.adding_books.current.as_mut() else {
            return;
        };
        let first = current.report.ids().is_empty();
        let open_at_start = current.open_at_start;
        let id = match book.outcome {
            BookOutcome::Added { id, .. } | BookOutcome::AlreadyThere { id, .. } => Some(id),
            _ => None,
        };
        current.report.books.push(book);
        if let Some(id) = id
            && first
            && self.open_item_id() == open_at_start
        {
            let focus = !self.modal_layer.read(cx).has_modal();
            self.open_document(id, focus, window, cx);
        }
        cx.notify();
    }

    fn end_book_gesture(&mut self, current: Current, stopped: bool, cx: &mut Context<Self>) {
        let mut report = current.report;
        if stopped {
            report.cancelled = true;
            let done = report.books.len();
            report
                .books
                .extend(current.inputs.iter().skip(done).map(|path| cancelled(path)));
        }
        self.take_books_note(cx);
        self.show_books_summary(&report, cx);
        self.adding_books.report = Some(report.clone());
        current.done.send(report);
        self.adding_books.progress = None;
        cx.notify();
    }

    fn adding_books_ended(&mut self, cx: &mut Context<Self>) {
        self.take_books_note(cx);
        self.adding_books.running = false;
        self.adding_books.progress = None;
        self.adding_books.current = None;
        cx.notify();
    }

    // ----- the note -------------------------------------------------------------------

    fn books_note_message(&self) -> String {
        let waiting: usize = self
            .adding_books
            .queue
            .iter()
            .map(|gesture| gesture.inputs.len())
            .sum();
        match &self.adding_books.progress {
            None => "Adding books…".to_string(),
            Some(now) if now.total == 1 && waiting == 0 => {
                format!("Adding “{}”… {} %", now.name, now.percent)
            }
            Some(now) => {
                let total = now.total + waiting;
                format!(
                    "Adding {total} books… ({} of {total}: “{}”)",
                    now.index, now.name
                )
            }
        }
    }

    /// The note with its Cancel, once it is due, while books are being added.
    fn show_books_note(&mut self, cx: &mut Context<Self>) {
        if !self.adding_books.running || self.adding_books.note.is_some() {
            return;
        }
        let message = self.books_note_message();
        let note = Toast::new(message.clone())
            .duration(NOTE_STAYS)
            .action("Cancel", CancelAddingBooks);
        let id = self
            .toast_layer
            .update(cx, |layer, cx| layer.push(note, cx));
        self.adding_books.note = Some(id);
        self.adding_books.note_message = message;
    }

    fn refresh_books_note(&mut self, cx: &mut Context<Self>) {
        let Some(up) = self.adding_books.note else {
            return;
        };
        if self.books_note_message() == self.adding_books.note_message {
            return;
        }
        // Forgotten before it goes, or its going would cancel the work.
        self.adding_books.note = None;
        self.toast_layer
            .update(cx, |layer, cx| layer.dismiss(up, cx));
        self.show_books_note(cx);
    }

    fn take_books_note(&mut self, cx: &mut Context<Self>) {
        self.adding_books.note_task = None;
        if let Some(note) = self.adding_books.note.take() {
            self.toast_layer
                .update(cx, |layer, cx| layer.dismiss(note, cx));
        }
        self.adding_books.note_message.clear();
    }

    /// The one toast that sums a gesture up.
    fn show_books_summary(&mut self, report: &BooksReport, cx: &mut Context<Self>) {
        let message = report.summary();
        if message.is_empty() {
            return;
        }
        let mut toast = Toast::new(message).duration(SUMMARY_STAYS);
        toast = match (report.ids().len(), report.not_added()) {
            (_, 0) if !report.needs_why() => toast.success(),
            (0, _) if !report.cancelled => toast.error(),
            _ => toast,
        };
        if report.needs_why() {
            toast = toast.action("Show Why", ShowBookReport);
        } else if let [id] = report.ids().as_slice()
            && self.open_item_id() != Some(*id)
        {
            let id = *id;
            let workspace = cx.weak_entity();
            toast = toast.on_action("Open", move |window, cx| {
                workspace
                    .update(cx, |this, cx| {
                        this.open_document(id, true, window, cx);
                    })
                    .ok();
            });
        }
        self.show_toast(toast, cx);
    }

    /// "Dismiss notifications" took the note away: the work stops with it.
    pub(crate) fn adding_books_notifications_dismissed(&mut self, cx: &mut Context<Self>) {
        if self.adding_books.note.take().is_some() {
            self.cancel_adding_books(cx);
        }
    }

    /// The notes changed: as for the note about pages
    /// (`Workspace::adding_note_went`), one pushed out by newer notes is
    /// shown again, and one the writer took away stops the work.
    pub(crate) fn adding_books_note_went(
        &mut self,
        layer: Entity<ToastLayer>,
        cx: &mut Context<Self>,
    ) {
        let Some(note) = self.adding_books.note else {
            return;
        };
        let ids = layer.read(cx).ids();
        if ids.contains(&note) {
            return;
        }
        self.adding_books.note = None;
        self.adding_books.note_message.clear();
        if !self.adding_books.running {
            return;
        }
        if ids.len() >= MAX_VISIBLE {
            self.show_books_note(cx);
        } else {
            self.cancel_adding_books(cx);
        }
    }
}

fn cancelled(path: &Path) -> AddedBook {
    AddedBook {
        path: path.to_path_buf(),
        name: books::input_name(path),
        outcome: BookOutcome::Cancelled,
    }
}

fn not_stored(name: &str, error: &StoreError) -> String {
    format!("“{name}” was not added: {}.", books::why(error))
}

fn no_room(name: &str, needs: u64, free: u64) -> String {
    format!(
        "“{name}” was not added: a book is kept twice, the second time among the backups, so this \
         one needs {} of free space, and the disk has {}.",
        books::size_in_words(needs),
        books::size_in_words(free)
    )
}

/// The task: every gesture, one book after the other, until none waits.
async fn add_all(this: WeakEntity<Workspace>, cx: &mut AsyncWindowContext) {
    while let Ok(Some(inputs)) = this.update(cx, |this, _| this.begin_book_gesture()) {
        let total = inputs.len();
        for (ix, path) in inputs.iter().enumerate() {
            let Some(book) = add_one(&this, path, ix + 1, total, cx).await else {
                return;
            };
            if this
                .update_in(cx, |this, window, cx| this.book_done(book, window, cx))
                .is_err()
            {
                return;
            }
        }
        let ended = this.update(cx, |this, cx| {
            if let Some(current) = this.adding_books.current.take() {
                this.end_book_gesture(current, false, cx);
            }
        });
        if ended.is_err() {
            return;
        }
    }
    this.update(cx, |this, cx| this.adding_books_ended(cx)).ok();
}

/// What the thread that reads a file says.
enum Heard {
    /// So much of it was read, in percent.
    Read(u8),
    /// Read to its end: its manifest, and its pieces when nothing stored
    /// them yet (a library in memory). The thread waits for a word that the
    /// book has its row; without one, what it stored goes again.
    Whole(Box<Manifest>, Vec<Vec<u8>>, mpsc::Sender<()>),
    /// Refused, or not stored: the sentence.
    Not(String),
}

/// Adds the file at `path`. `None` when the workspace went away, or the work
/// was cancelled.
async fn add_one(
    this: &WeakEntity<Workspace>,
    path: &Path,
    index: usize,
    total: usize,
    cx: &mut AsyncWindowContext,
) -> Option<AddedBook> {
    let name = books::input_name(path);
    let made = |name: String, outcome| {
        Some(AddedBook {
            path: path.to_path_buf(),
            name,
            outcome,
        })
    };
    let now = |percent| BookProgressNow {
        index,
        total,
        name: name.clone(),
        percent,
    };
    let (database, stop, pretended) = this
        .update(cx, |this, cx| {
            this.set_books_progress(now(0), cx);
            (
                this.library.read(cx).path().map(Path::to_path_buf),
                this.adding_books.stop.clone(),
                books::pretended_free_space(cx),
            )
        })
        .ok()?;
    let heard: Handoff<Heard> = Handoff::new();
    {
        let (heard, path) = (heard.clone(), path.to_path_buf());
        let spawned = std::thread::Builder::new()
            .name("inner-word-book".to_string())
            .spawn(move || {
                let mut stored = database.as_deref().map(NewBookFile::beside);
                let room = || pretended.or_else(|| free_space(database.as_deref()?.parent()?));
                // A file that brings the reading down is refused, or the
                // import would wait for it for ever.
                let reading = std::panic::AssertUnwindSafe(|| {
                    read_book(&path, stored.as_mut(), room, &stop, |percent| {
                        heard.push(Heard::Read(percent)).ok();
                    })
                });
                let end = std::panic::catch_unwind(reading).unwrap_or_else(|_| {
                    let name = books::input_name(&path);
                    End::Not(format!("“{name}” could not be read."))
                });
                match end {
                    End::Whole(manifest, kept) => {
                        let (added, has_its_row) = mpsc::channel();
                        heard.push(Heard::Whole(manifest, kept, added)).ok();
                        // The word can come from nowhere else once the task
                        // that listens has gone.
                        drop(heard);
                        if has_its_row.recv().is_ok()
                            && let Some(stored) = stored
                        {
                            stored.keep();
                        }
                    }
                    // Said once the disk has its room again.
                    End::Not(sentence) => {
                        drop(stored);
                        heard.push(Heard::Not(sentence)).ok();
                    }
                    // Nobody listens any more.
                    End::Cancelled => {}
                }
            });
        if let Err(error) = spawned {
            let sentence = format!("“{name}” could not be read ({error}).");
            return made(name, BookOutcome::NotAdded { sentence });
        }
    }
    loop {
        match heard.next().await? {
            Heard::Read(percent) => {
                this.update(cx, |this, cx| this.set_books_progress(now(percent), cx))
                    .ok()?;
            }
            Heard::Not(sentence) => return made(name, BookOutcome::NotAdded { sentence }),
            Heard::Whole(manifest, pieces, added) => {
                let (title, outcome) = this
                    .update(cx, |this, cx| {
                        let stored = this.library.update(cx, |library, _| {
                            pieces
                                .iter()
                                .try_for_each(|piece| library.put_file(piece).map(|_| ()))
                        });
                        match stored {
                            Ok(()) => this.store_book_row(&manifest, &name, cx),
                            Err(error) => (
                                name.clone(),
                                BookOutcome::NotAdded {
                                    sentence: not_stored(&name, &error),
                                },
                            ),
                        }
                    })
                    .ok()?;
                if !matches!(outcome, BookOutcome::NotAdded { .. }) {
                    added.send(()).ok();
                }
                return made(title, outcome);
            }
        }
    }
}

/// Why the reading of a file stopped at a piece.
enum Stop {
    Cancelled,
    /// The disk has not enough left: how much the book needs, and how much
    /// there is without it.
    NoRoom {
        needs: u64,
        free: u64,
    },
    Store(StoreError),
}

/// How the reading of a file ended.
enum End {
    /// Read whole: its manifest, and its pieces when nothing stored them.
    Whole(Box<Manifest>, Vec<Vec<u8>>),
    /// Refused, or not stored: the sentence.
    Not(String),
    Cancelled,
}

/// Reads the file at `path` as a book: what it is by its bytes, then its
/// pieces, each put into `stored` as it comes, while `room` says that the
/// disk has enough left. On a thread of its own.
fn read_book(
    path: &Path,
    mut stored: Option<&mut NewBookFile>,
    room: impl Fn() -> Option<u64>,
    stop: &AtomicBool,
    mut read: impl FnMut(u8),
) -> End {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let refused = |refusal: Refusal| End::Not(refusal.sentence(&name));
    if path.is_dir() {
        return End::Not(format!(
            "“{name}” is a folder and not a file. A book kept as a folder can be exported from \
             the app it is in, as an EPUB file."
        ));
    }
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) => return refused(error.into()),
    };
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0).max(1);
    let sniffed = match sniff(&mut file) {
        Ok(sniffed) => sniffed,
        Err(refusal) => return refused(refusal),
    };
    if let Err(error) = file.rewind() {
        return refused(error.into());
    }
    let mut kept = Vec::new();
    let mut before = 0;
    let pieces = Pieces::read(file, |piece| {
        if stop.load(Ordering::Acquire) {
            return Err(Stop::Cancelled);
        }
        match &mut stored {
            Some(stored) => {
                let there = match FileId::parse(piece.file) {
                    Some(id) => stored.is_there(&id).map_err(Stop::Store)?,
                    None => false,
                };
                // Nothing is needed for a piece the library has: a file that
                // is added a second time.
                let needs = 2 * len.saturating_sub(before) + books::ROOM_LEFT;
                if !there && let Some(free) = room().filter(|free| *free < needs) {
                    // Said of the whole book: what is stored of it goes again.
                    return Err(Stop::NoRoom {
                        needs: needs + 2 * before.min(len),
                        free: free + before,
                    });
                }
                stored.put(piece.bytes).map_err(Stop::Store)?;
            }
            None => kept.push(piece.bytes.to_vec()),
        }
        before = piece.read;
        read((piece.read.min(len) * 100 / len) as u8);
        Ok(())
    });
    match pieces {
        Ok(pieces) => End::Whole(Box::new(Manifest::new(&name, sniffed, pieces)), kept),
        Err(Stopped::Refused(refusal)) => refused(refusal),
        Err(Stopped::ByCaller(Stop::Cancelled)) => End::Cancelled,
        Err(Stopped::ByCaller(Stop::NoRoom { needs, free })) => {
            End::Not(no_room(&name, needs, free))
        }
        Err(Stopped::ByCaller(Stop::Store(error))) => End::Not(not_stored(&name, &error)),
    }
}
