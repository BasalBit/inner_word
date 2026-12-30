//! Books in the assembled app (`docs/books-design.md`, section 6), on the
//! fake page engine: no test makes a `WKWebView`. The fake's book has pages
//! and a place, posts what a reader does, and hands over what it had not
//! posted when it is asked (`collect`), as the real page does.
//!
//! Most of it is about one promise: where the reader is and what they wrote
//! is in the library, whatever ends the reading. The books are made here;
//! the library is one on disk, whose writes go through the background
//! connection, except where a test says otherwise.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, px};
use innerword_app::{
    actions::{
        CancelAddingBooks, ContinueReading, DismissNotifications, Export, ImportBook, OpenSettings,
        Print, ReloadPage, SaveNow, ShowBookReport,
    },
    automation::describe_state,
    books,
    page_report::PageReport,
    pages::{self, FakePages},
    palette::CommandPalette,
    workspace::{
        ADDING_NOTE_DELAY, AddBookmark, AddNote, BOOK_LOADING, BOOK_NOT_RELOADED, BOOK_STOPPED,
        BackInBook, BookExportChoice, BookOutcome, BooksReport, Eraser, ExportBookFile,
        ExportNotes, FurthestRead, GoToPage, HighlightInBook, IMPORT_IT_AGAIN, LOADING_PATIENCE,
        NO_COMMENTS_ON_A_BOOK, NO_NOTES_YET, NO_PRINT_OF_A_BOOK, NO_SETTINGS_ON_A_BOOK,
        NOT_SENT_TO_THE_ASSISTANT, NOTHING_READ_YET, NOWHERE_TO_GO_BACK, NextNote, NextPage,
        Pencil, PreviousNote, PreviousPage, RETRY_DELAY, ReadBook, ToggleContents, ToggleFinished,
        UnderlineInBook, WriteOnPage,
    },
};
use innerword_book::{Manifest, Pieces, Place, sniff};
use innerword_book_web::bridge::{Layout, Message, Tab, Tool};
use innerword_library::{BookNote, BookReading, DocumentKind, LibraryPanelEvent};
use innerword_ui::ContextMenu;
use serde_json::{Value, json, value::RawValue};

use super::*;

// ----- helpers --------------------------------------------------------------------------

/// A file that is a PDF by its bytes; `tag` makes it another one.
pub(super) fn pdf(tag: &str) -> Vec<u8> {
    format!("%PDF-1.4\n% {tag}\n1 0 obj << /Type /Catalog >> endobj\ntrailer <<>>\n%%EOF\n")
        .into_bytes()
}

/// A book whose text flows, with a title and an author of its own.
fn fb2(title: &str, author: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\"><description>\
         <title-info><author><first-name>{author}</first-name></author>\
         <book-title>{title}</book-title><lang>en</lang></title-info></description>\
         <body><section><p>It was morning.</p></section></body></FictionBook>"
    )
    .into_bytes()
}

/// Stores `bytes` as a book called `name`, as an import does.
pub(super) fn add_book(
    library: &Entity<Library>,
    name: &str,
    bytes: &[u8],
    cx: &mut TestAppContext,
) -> DocumentId {
    let sniffed = sniff(&mut std::io::Cursor::new(bytes)).expect("a book");
    library.update(cx, |library, cx| {
        let pieces = Pieces::read(bytes, |piece| library.put_file(piece.bytes).map(|_| ()))
            .expect("the pieces are stored");
        let manifest = Manifest::new(name, sniffed, pieces);
        library
            .create_book(None, &manifest.title, &manifest.to_json(), cx)
            .expect("the book is stored")
            .id
    })
}

/// The app with a text "Notes" and a book "Walden", a PDF of 400 pages.
struct Desk {
    fake: Rc<FakePages>,
    library: Entity<Library>,
    workspace: Entity<Workspace>,
    text: DocumentId,
    book: DocumentId,
    dir: tempfile::TempDir,
}

fn library_on_disk(cx: &mut TestAppContext) -> (tempfile::TempDir, Entity<Library>) {
    let dir = tempfile::tempdir().unwrap();
    let library = cx.new(|_| Library::open(dir.path().join("library.db")).unwrap());
    library.update(cx, |library, cx| {
        library
            .set_setting(innerword_app::settings::keys::WELCOME_CREATED, &true, cx)
            .unwrap();
    });
    (dir, library)
}

/// The desk with the text open.
fn desk(cx: &mut TestAppContext) -> (Desk, &mut VisualTestContext) {
    init(cx);
    let fake = cx.update(pages::use_fake);
    let (dir, library) = library_on_disk(cx);
    let text = add_document(&library, None, &simple_document("Notes", "Words."), cx);
    // Added after the launch, which opens an item of the library by itself.
    let (workspace, vcx) = open_workspace(&library, cx);
    let book = add_book(&library, "Walden.pdf", &pdf("walden"), vcx);
    let desk = Desk {
        fake,
        library,
        workspace,
        text,
        book,
        dir,
    };
    desk.open(text, vcx);
    (desk, vcx)
}

/// The desk with the book open, its page there.
fn reading(cx: &mut TestAppContext) -> (Desk, &mut VisualTestContext) {
    let (desk, vcx) = desk(cx);
    desk.open(desk.book, vcx);
    desk.fake.book_ready(Layout::Fixed, 400);
    vcx.run_until_parked();
    assert!(desk.workspace.read_with(vcx, |w, _| w.book_ready()));
    (desk, vcx)
}

impl Desk {
    fn open(&self, id: DocumentId, cx: &mut VisualTestContext) {
        self.workspace.update_in(cx, |w, window, cx| {
            w.open_document(id, true, window, cx);
        });
        cx.run_until_parked();
    }

    /// What the library has of where the reader of the book is.
    fn stored(&self, cx: &mut TestAppContext) -> BookReading {
        self.library.read_with(cx, |library, _| {
            library
                .book_reading(self.book)
                .unwrap()
                .expect("the book was opened")
        })
    }

    /// The page the library has the reader on, from 0.
    fn stored_page(&self, cx: &mut TestAppContext) -> Option<u64> {
        let place: Value = serde_json::from_str(&self.stored(cx).place).unwrap();
        place["page"].as_u64()
    }

    fn notes(&self, cx: &mut TestAppContext) -> Vec<BookNote> {
        self.library
            .read_with(cx, |library, _| library.book_notes(self.book).unwrap())
    }

    fn note_uids(&self, cx: &mut TestAppContext) -> Vec<String> {
        let mut uids: Vec<String> = self.notes(cx).into_iter().map(|note| note.uid).collect();
        uids.sort();
        uids
    }

    fn open_book(&self, cx: &mut VisualTestContext) -> Option<DocumentId> {
        self.workspace.read_with(cx, |w, _| w.open_book_id())
    }

    fn state(&self, cx: &mut VisualTestContext) -> String {
        let line = self.workspace.update_in(cx, |workspace, window, cx| {
            describe_state(workspace, window, cx)
        });
        let from = line.find("book=[").expect("the state line has the book");
        line[from..].to_string()
    }

    fn toasts(&self, cx: &mut VisualTestContext) -> Vec<String> {
        toasts(&self.workspace, cx)
    }

    /// The `book.json` the page was served last.
    fn served(&self) -> Value {
        serde_json::from_str(&self.fake.books_opened().last().unwrap().1).unwrap()
    }

    /// The files that keep what a book could not store.
    fn recovered(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.dir.path().join("Recovered")) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
            .collect()
    }
}

fn toasts(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |w, cx| {
        w.toast_layer()
            .read(cx)
            .toasts()
            .map(|toast| toast.message.to_string())
            .collect()
    })
}

fn writes_fail(fail: bool, cx: &mut TestAppContext) {
    cx.update(|cx| books::fail_book_writes(cx, fail));
}

fn dispatch(action: impl gpui::Action, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
    cx.run_until_parked();
}

fn available(action: &dyn gpui::Action, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| window.is_action_available(action, cx))
}

/// The open context menu's labels.
fn menu(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        ContextMenu::current(window, cx)
            .map(|menu| menu.read(cx).labels())
            .unwrap_or_default()
    })
}

/// Clicks the item `label` of the open menu where it was drawn.
fn click_item(label: &str, cx: &mut VisualTestContext) {
    let at = cx.update(|window, cx| {
        let menu = ContextMenu::current(window, cx).expect("a menu is open");
        let menu = menu.read(cx);
        let ix = menu
            .labels()
            .iter()
            .position(|item| item == label)
            .unwrap_or_else(|| panic!("no item {label:?} in {:?}", menu.labels()));
        menu.item_bounds(ix).expect("the menu was drawn").center()
    });
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
        .center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn dismiss_menu(cx: &mut VisualTestContext) {
    cx.update(ContextMenu::dismiss);
    cx.run_until_parked();
}

// ----- opening, and the place while somebody reads ------------------------------------------

#[gpui::test]
fn a_book_opens_where_it_was_left(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    assert_eq!(desk.served()["place"]["fraction"], 0.0, "its beginning");
    desk.fake.read_to(132);
    vcx.run_until_parked();
    desk.open(desk.text, vcx);
    desk.open(desk.book, vcx);
    let served = desk.served();
    assert_eq!(served["place"]["page"], 132, "{served}");
    assert_eq!(served["furthest"]["page"], 132, "{served}");
    // Before the page is there the window knows where it will be.
    assert_eq!(
        desk.workspace.read_with(vcx, |w, _| w.book_place_label()),
        Some("Page 133 of 400 \u{b7} 33 %".to_string())
    );
    desk.fake.book_ready(Layout::Fixed, 400);
    vcx.run_until_parked();
    let state = desk.state(vcx);
    for part in [
        "kind=pdf",
        "state=loaded",
        "page=133/400",
        "fraction=0.3300",
        "dirty=no",
        "focus=book",
    ] {
        assert!(state.contains(part), "{part} in {state}");
    }
}

#[gpui::test]
fn every_turn_of_a_page_is_in_the_library_while_reading(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    for page in [3, 4, 5] {
        desk.fake.read_to(page);
        vcx.run_until_parked();
        assert_eq!(desk.stored_page(vcx), Some(u64::from(page)));
    }
    let stored = desk.stored(vcx);
    assert_eq!(stored.label, "Page 6 of 400");
    assert_eq!(desk.fake.book_collects(), 0, "nobody had to ask for it");
    // The library's row says how far.
    let progress = desk
        .library
        .read_with(vcx, |library, _| library.book_progress(desk.book))
        .unwrap();
    assert_eq!(progress.percent(), "1 %");
}

#[gpui::test]
fn a_library_in_memory_keeps_the_place_too(cx: &mut TestAppContext) {
    init(cx);
    let fake = cx.update(pages::use_fake);
    let library = library(cx);
    let book = add_book(&library, "Walden.pdf", &pdf("walden"), cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    workspace.update_in(vcx, |w, window, cx| {
        w.open_document(book, true, window, cx);
    });
    vcx.run_until_parked();
    fake.book_ready(Layout::Fixed, 10);
    fake.read_to(4);
    fake.draw_in_book(true);
    vcx.run_until_parked();
    library.read_with(vcx, |library, _| {
        assert_eq!(library.book_reading(book).unwrap().unwrap().fraction, 0.4);
        assert_eq!(library.book_notes(book).unwrap().len(), 1);
    });
}

#[gpui::test]
fn going_somewhere_is_not_reading_and_can_be_gone_back_from(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to(100);
    vcx.run_until_parked();
    desk.workspace.update(vcx, |w, cx| {
        w.go_in_book(
            &Place::from_json(r#"{"page":300,"y":0,"fraction":0.75}"#).unwrap(),
            cx,
        )
    });
    vcx.run_until_parked();
    let stored = desk.stored(vcx);
    assert_eq!((stored.fraction, stored.furthest), (0.75, 0.25));
    let state = desk.state(vcx);
    assert!(state.contains("back=page 101"), "{state}");
    dispatch(BackInBook, vcx);
    assert_eq!(desk.stored_page(vcx), Some(100));
    assert!(desk.state(vcx).contains("back=no"));
    // There is nowhere to go back to now, and the command says so.
    dispatch(BackInBook, vcx);
    assert!(desk.toasts(vcx).iter().any(|t| t == NOWHERE_TO_GO_BACK));
}

#[gpui::test]
fn reading_on_where_a_jump_went_is_the_furthest_one_read(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.workspace.update(vcx, |w, cx| {
        w.go_in_book(
            &Place::from_json(r#"{"page":200,"y":0,"fraction":0.5}"#).unwrap(),
            cx,
        )
    });
    vcx.run_until_parked();
    assert_eq!(desk.stored(vcx).furthest, 0.0);
    // The page says that the reader stayed there: the same place, read.
    desk.fake.read_to(200);
    vcx.run_until_parked();
    assert_eq!(desk.stored(vcx).furthest, 0.5);
}

#[gpui::test]
fn the_app_starts_with_the_book_that_was_open_where_it_was(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to(77);
    vcx.run_until_parked();
    vcx.simulate_keystrokes("cmd-w");
    vcx.run_until_parked();
    let (workspace, vcx) = open_workspace(&desk.library, cx);
    assert_eq!(
        workspace.read_with(vcx, |w, _| w.open_book_id()),
        Some(desk.book)
    );
    assert_eq!(desk.served()["place"]["page"], 77);
}

// ----- every end of reading ---------------------------------------------------------------

/// The last turn of a page and a line the page has not posted, then `end`:
/// both are in the library afterwards.
fn what_the_page_holds_is_stored_by(end: &str, cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to(10);
    vcx.run_until_parked();
    desk.fake.read_to_unposted(11);
    let line = desk.fake.draw_in_book(false);
    vcx.run_until_parked();
    assert_eq!(desk.stored_page(vcx), Some(10), "{end}: not said yet");
    match end {
        "another item" => desk.open(desk.text, vcx),
        "another book" => {
            let other = add_book(&desk.library, "Emma.pdf", &pdf("emma"), vcx);
            desk.open(other, vcx);
        }
        "cmd-w" => vcx.simulate_keystrokes("cmd-w"),
        "close button" => assert!(!vcx.simulate_close(), "the window waits for the page"),
        "Quit" => dispatch(innerword_app::Quit, vcx),
        "quit::request" => vcx.update(|_, cx| innerword_app::quit::request(cx)),
        "trash" => desk
            .library
            .update(vcx, |l, cx| l.trash_document(desk.book, cx).unwrap()),
        "reload" => dispatch(ReloadPage, vcx),
        "save now" => dispatch(SaveNow, vcx),
        other => panic!("no way {other}"),
    }
    vcx.run_until_parked();
    assert!(desk.fake.book_collects() >= 1, "{end}: the page was asked");
    assert_eq!(desk.stored_page(vcx), Some(11), "{end}");
    assert_eq!(desk.note_uids(vcx), [line], "{end}");
    assert!(desk.recovered().is_empty(), "{end}");
}

#[gpui::test]
fn opening_another_item_keeps_the_place_and_the_notes(cx: &mut TestAppContext) {
    what_the_page_holds_is_stored_by("another item", cx);
}

#[gpui::test]
fn opening_another_book_keeps_the_place_and_the_notes(cx: &mut TestAppContext) {
    what_the_page_holds_is_stored_by("another book", cx);
}

#[gpui::test]
fn closing_the_window_with_its_key_keeps_the_place_and_the_notes(cx: &mut TestAppContext) {
    what_the_page_holds_is_stored_by("cmd-w", cx);
}

#[gpui::test]
fn the_close_button_keeps_the_place_and_the_notes(cx: &mut TestAppContext) {
    what_the_page_holds_is_stored_by("close button", cx);
}

#[gpui::test]
fn quitting_keeps_the_place_and_the_notes(cx: &mut TestAppContext) {
    what_the_page_holds_is_stored_by("Quit", cx);
}

#[gpui::test]
fn a_signal_keeps_the_place_and_the_notes(cx: &mut TestAppContext) {
    // What the task that hears SIGTERM calls.
    what_the_page_holds_is_stored_by("quit::request", cx);
}

#[gpui::test]
fn the_trash_keeps_the_place_and_the_notes(cx: &mut TestAppContext) {
    what_the_page_holds_is_stored_by("trash", cx);
}

#[gpui::test]
fn a_reload_keeps_the_place_and_the_notes(cx: &mut TestAppContext) {
    what_the_page_holds_is_stored_by("reload", cx);
}

#[gpui::test]
fn save_now_asks_the_page_too(cx: &mut TestAppContext) {
    what_the_page_holds_is_stored_by("save now", cx);
}

/// A book that is closing, its page slow to answer, while `end` ends all.
fn a_closing_book_is_stored_by(end: &str, cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.hold_book_collects();
    desk.fake.read_to_unposted(55);
    desk.open(desk.text, vcx);
    assert!(desk.fake.book_parked(), "its view is out of sight");
    assert_eq!(
        desk.workspace.read_with(vcx, |w, _| w.books_closing()),
        [desk.book]
    );
    match end {
        "cmd-w" => vcx.simulate_keystrokes("cmd-w"),
        "close button" => assert!(!vcx.simulate_close(), "the window waits"),
        "Quit" => dispatch(innerword_app::Quit, vcx),
        other => panic!("no way {other}"),
    }
    vcx.run_until_parked();
    assert_ne!(desk.stored_page(vcx), Some(55), "not yet");
    desk.fake.release_book_collects();
    for _ in 0..10 {
        vcx.executor().advance_clock(Duration::from_millis(20));
        vcx.run_until_parked();
    }
    assert_eq!(desk.stored_page(vcx), Some(55), "{end}");
}

#[gpui::test]
fn the_window_waits_for_a_closing_book(cx: &mut TestAppContext) {
    a_closing_book_is_stored_by("cmd-w", cx);
}

#[gpui::test]
fn the_close_button_waits_for_a_closing_book(cx: &mut TestAppContext) {
    a_closing_book_is_stored_by("close button", cx);
}

#[gpui::test]
fn quitting_waits_for_a_closing_book(cx: &mut TestAppContext) {
    a_closing_book_is_stored_by("Quit", cx);
}

#[gpui::test]
fn a_quit_nobody_announced_stores_what_was_posted(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    // The answers of the background are on their way for ever, and what the
    // page posts last nobody has taken yet.
    vcx.update(|_, cx| books::hold_book_writes(cx));
    desk.fake.read_to(20);
    vcx.run_until_parked();
    desk.fake.read_to(21);
    let line = desk.fake.draw_in_book(true);
    cx.quit();
    cx.run_until_parked();
    assert_eq!(desk.stored_page(cx), Some(21));
    assert_eq!(desk.note_uids(cx), [line]);
}

#[gpui::test]
fn a_page_that_does_not_answer_holds_a_quit_for_a_second_at_most(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to(30);
    vcx.run_until_parked();
    desk.fake.hold_book_collects();
    vcx.simulate_keystrokes("cmd-w");
    vcx.run_until_parked();
    assert_eq!(vcx.windows().len(), 1, "the window waits");
    vcx.executor()
        .advance_clock(books::BOOK_COLLECT_PATIENCE + Duration::from_millis(100));
    vcx.run_until_parked();
    assert!(cx.windows().is_empty(), "and goes then");
    assert_eq!(desk.stored_page(cx), Some(30));
}

#[gpui::test]
fn a_crash_of_the_page_loses_nothing_and_loads_the_book_where_it_was(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    vcx.update(|_, cx| books::hold_book_writes(cx));
    desk.fake.read_to(140);
    let line = desk.fake.draw_in_book(true);
    // The process ends right behind the last message.
    desk.fake.crash();
    vcx.run_until_parked();
    assert_eq!(desk.fake.reloads(), 1);
    assert_eq!(desk.stored_page(vcx), Some(140));
    assert_eq!(desk.note_uids(vcx), std::slice::from_ref(&line));
    let served = desk.served();
    assert_eq!(served["place"]["page"], 140, "{served}");
    assert_eq!(served["notes"][0]["uid"], line, "{served}");
    vcx.update(|_, cx| books::release_book_writes(cx));
    // A second one says so, and the place is known still.
    desk.fake.crash();
    vcx.run_until_parked();
    assert!(desk.state(vcx).contains("state=stopped"));
    assert_eq!(
        desk.workspace.read_with(vcx, |w, _| w.book_place_label()),
        Some("Page 141 of 400 \u{b7} 35 %".to_string())
    );
    dispatch(NextPage, vcx);
    assert!(desk.toasts(vcx).iter().any(|t| t == BOOK_STOPPED));
    dispatch(ReloadPage, vcx);
    assert_eq!(desk.fake.reloads(), 2);
}

#[gpui::test]
fn a_book_opened_again_while_it_closes_waits_for_what_its_page_held(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.hold_book_collects();
    desk.fake.read_to_unposted(60);
    desk.open(desk.text, vcx);
    desk.open(desk.book, vcx);
    assert_eq!(desk.fake.books_opened().len(), 1, "no second view yet");
    desk.fake.release_book_collects();
    vcx.run_until_parked();
    assert_eq!(desk.open_book(vcx), Some(desk.book));
    assert_eq!(desk.served()["place"]["page"], 60);
}

#[gpui::test]
fn an_item_opened_after_the_book_was_asked_for_again_stays(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    let other = add_document(&desk.library, None, &simple_document("Other", "x"), vcx);
    desk.fake.hold_book_collects();
    desk.open(desk.text, vcx);
    desk.open(desk.book, vcx);
    desk.open(other, vcx);
    desk.fake.release_book_collects();
    vcx.run_until_parked();
    assert_eq!(desk.open_book(vcx), None);
    assert_eq!(
        desk.workspace.read_with(vcx, |w, _| w.open_document_id()),
        Some(other)
    );
}

#[gpui::test]
fn a_copy_of_the_open_book_has_the_last_turn_and_the_last_line(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to_unposted(77);
    desk.fake.draw_in_book(false);
    vcx.simulate_keystrokes("cmd-0");
    desk.workspace
        .read_with(vcx, |w, _| w.panel().clone())
        .update(vcx, |panel, cx| {
            panel.select(
                Some(innerword_library::LibraryItem::Document(desk.book)),
                cx,
            )
        });
    dispatch(innerword_library::Duplicate, vcx);
    let copies: Vec<DocumentId> = desk.library.read_with(vcx, |library, _| {
        let documents = library.documents_in_folder(None).unwrap();
        documents
            .iter()
            .filter(|item| item.kind == DocumentKind::Book && item.id != desk.book)
            .map(|item| item.id)
            .collect()
    });
    assert_eq!(copies.len(), 1);
    let (reading, notes) = desk.library.read_with(vcx, |library, _| {
        (
            library.book_reading(copies[0]).unwrap().unwrap(),
            library.book_notes(copies[0]).unwrap(),
        )
    });
    assert!(reading.place.contains("77"), "{}", reading.place);
    assert_eq!(notes.len(), 1);
    assert_ne!(notes[0].uid, desk.note_uids(vcx)[0], "a note of its own");
}

#[gpui::test]
fn a_book_deleted_for_good_while_it_is_open_goes_without_a_word(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to_unposted(5);
    desk.library.update(vcx, |library, cx| {
        library.trash_document(desk.book, cx).unwrap();
        library.purge_document(desk.book, cx).unwrap();
    });
    vcx.run_until_parked();
    assert_eq!(desk.open_book(vcx), None);
    assert!(
        !desk.toasts(vcx).iter().any(|t| t.contains("Not saved")),
        "{:?}",
        desk.toasts(vcx)
    );
    assert!(desk.recovered().is_empty());
}

#[gpui::test]
fn a_flush_beside_a_background_write_writes_the_newer_place_last(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    vcx.update(|_, cx| books::hold_book_writes(cx));
    desk.fake.read_to(8);
    vcx.run_until_parked();
    desk.fake.read_to(9);
    vcx.run_until_parked();
    assert!(desk.state(vcx).contains("dirty=yes"), "{}", desk.state(vcx));
    assert!(desk.workspace.update(vcx, |w, cx| w.flush(cx)));
    assert_eq!(desk.stored_page(vcx), Some(9));
    // The answer of the older write changes nothing any more.
    vcx.update(|_, cx| books::release_book_writes(cx));
    vcx.run_until_parked();
    assert_eq!(desk.stored_page(vcx), Some(9));
    assert!(desk.state(vcx).contains("dirty=no"));
}

// ----- notes ------------------------------------------------------------------------------

#[gpui::test]
fn notes_of_every_kind_are_stored_as_they_are_made(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to(40);
    let boxes = json!({ "color": "yellow", "boxes": [{ "page": 40, "x": 0.1, "y": 0.2, "w": 0.3, "h": 0.02 }] });
    desk.fake.draw_in_book(true);
    desk.fake
        .note_in_book("highlight", boxes.clone(), "to live deliberately", "", true);
    desk.fake
        .note_in_book("underline", boxes, "the woods", "", true);
    desk.fake.note_in_book(
        "text",
        json!({ "color": "yellow", "box": { "page": 40, "x": 0.5, "y": 0.5, "w": 0.2, "h": 0.1 } }),
        "",
        "Why here?",
        true,
    );
    let bookmark = desk.fake.note_in_book("bookmark", json!({}), "", "", true);
    vcx.run_until_parked();
    let notes = desk.notes(vcx);
    let mut kinds: Vec<&str> = notes.iter().map(|note| note.kind.as_str()).collect();
    kinds.sort();
    assert_eq!(kinds, ["bookmark", "highlight", "ink", "text", "underline"]);
    assert!(
        notes
            .iter()
            .any(|note| note.quote == "to live deliberately")
    );
    assert!(notes.iter().any(|note| note.text == "Why here?"));
    assert!(desk.state(vcx).contains("notes=5"));
    // One is deleted, and the next load has the four that are left.
    desk.fake.delete_in_book(&bookmark);
    vcx.run_until_parked();
    assert_eq!(desk.notes(vcx).len(), 4);
    desk.open(desk.text, vcx);
    desk.open(desk.book, vcx);
    assert_eq!(desk.served()["notes"].as_array().unwrap().len(), 4);
}

#[gpui::test]
fn what_cannot_be_stored_is_kept_said_once_and_tried_again(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    writes_fail(true, vcx);
    desk.fake.read_to(12);
    let first = desk.fake.draw_in_book(true);
    vcx.run_until_parked();
    let second = desk.fake.draw_in_book(true);
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(RETRY_DELAY + Duration::from_millis(100));
    vcx.run_until_parked();
    assert!(desk.notes(vcx).is_empty());
    let said = desk
        .toasts(vcx)
        .iter()
        .filter(|toast| toast.starts_with("Not saved yet."))
        .count();
    assert_eq!(said, 1, "{:?}", desk.toasts(vcx));
    let (label, wrong) = desk
        .workspace
        .read_with(vcx, |w, _| w.book_save_label())
        .unwrap();
    assert!(
        wrong && label.starts_with("Not saved, trying again"),
        "{label}"
    );
    assert!(desk.state(vcx).contains("dirty=yes"));
    // The library comes back.
    writes_fail(false, vcx);
    vcx.executor()
        .advance_clock(RETRY_DELAY + Duration::from_millis(100));
    vcx.run_until_parked();
    assert_eq!(desk.note_uids(vcx), [first, second]);
    assert_eq!(desk.stored_page(vcx), Some(12));
    assert!(desk.toasts(vcx).iter().any(|toast| toast == "Saved"));
    assert_eq!(
        desk.workspace.read_with(vcx, |w, _| w.book_save_label()),
        Some(("Saved".to_string(), false))
    );
}

/// The writes fail until the end: what was read and written is in a file
/// beside the library, and the reader is told.
fn what_cannot_be_stored_goes_into_a_file_by(end: &str, cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    writes_fail(true, vcx);
    desk.fake.read_to(13);
    let line = desk.fake.draw_in_book(true);
    vcx.run_until_parked();
    assert!(desk.recovered().is_empty(), "it is tried again meanwhile");
    let late = desk.fake.draw_in_book(false);
    match end {
        "another item" => desk.open(desk.text, vcx),
        "cmd-w" => vcx.simulate_keystrokes("cmd-w"),
        "Quit" => dispatch(innerword_app::Quit, vcx),
        other => panic!("no way {other}"),
    }
    cx.run_until_parked();
    let files = desk.recovered();
    assert_eq!(files.len(), 1, "{end}: {files:?}");
    let kept: Value = serde_json::from_str(&files[0]).unwrap();
    assert_eq!(kept["book"]["title"], "Walden");
    assert_eq!(kept["places"][0]["place"]["page"], 13);
    let uids: Vec<&str> = kept["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|note| note["uid"].as_str().unwrap())
        .collect();
    assert_eq!(uids, [line.as_str(), late.as_str()], "{end}");
    if end == "another item" {
        let said = toasts(
            &desk.workspace,
            &mut VisualTestContext::from_window(cx.windows()[0], cx),
        );
        assert!(said.iter().any(|t| t.contains("A copy is in")), "{said:?}");
    }
}

#[gpui::test]
fn what_cannot_be_stored_goes_into_a_file_when_another_item_opens(cx: &mut TestAppContext) {
    what_cannot_be_stored_goes_into_a_file_by("another item", cx);
}

#[gpui::test]
fn what_cannot_be_stored_goes_into_a_file_when_the_window_closes(cx: &mut TestAppContext) {
    what_cannot_be_stored_goes_into_a_file_by("cmd-w", cx);
}

#[gpui::test]
fn what_cannot_be_stored_goes_into_a_file_when_the_app_quits(cx: &mut TestAppContext) {
    what_cannot_be_stored_goes_into_a_file_by("Quit", cx);
}

#[gpui::test]
fn what_went_into_a_file_is_in_the_book_when_it_is_opened_again(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to(5);
    let gone = desk.fake.draw_in_book(true);
    let kept = desk.fake.draw_in_book(true);
    vcx.run_until_parked();
    writes_fail(true, vcx);
    desk.fake.read_to(13);
    let line = desk.fake.draw_in_book(true);
    desk.fake.delete_in_book(&gone);
    vcx.run_until_parked();
    desk.open(desk.text, vcx);
    assert_eq!(desk.recovered().len(), 1);
    // A file of another book that had this id, and one nobody can read.
    let dir = desk.dir.path().join("Recovered");
    let file: Value = serde_json::from_str(&desk.recovered()[0]).unwrap();
    let mut other = file.clone();
    other["book"]["sha256"] = json!("0".repeat(64));
    let other_file = dir.join(format!("book-{}-1.json", desk.book.0));
    std::fs::write(&other_file, other.to_string()).unwrap();
    let broken = dir.join(format!("book-{}-2.json", desk.book.0));
    std::fs::write(&broken, "{\"places\": [").unwrap();
    writes_fail(false, vcx);
    desk.open(desk.book, vcx);
    let mut wanted = vec![kept, line];
    wanted.sort();
    assert_eq!(
        desk.note_uids(vcx),
        wanted,
        "drawn, and the deleted one gone"
    );
    assert_eq!(desk.served()["place"]["page"], 13);
    assert_eq!(desk.recovered().len(), 2);
    assert!(other_file.exists() && broken.exists());
    let said = "What could not be saved of “Walden” when it was closed is in the library now";
    assert!(desk.toasts(vcx).iter().any(|toast| toast == said));
    // A library that still takes nothing: the file stays.
    writes_fail(true, vcx);
    let next = desk.fake.draw_in_book(true);
    vcx.run_until_parked();
    desk.open(desk.text, vcx);
    assert_eq!(desk.recovered().len(), 3);
    desk.open(desk.book, vcx);
    assert_eq!(desk.note_uids(vcx), wanted);
    assert!(desk.recovered().iter().any(|file| file.contains(&next)));
}

#[gpui::test]
fn a_book_is_not_loaded_again_over_what_could_not_be_stored(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    writes_fail(true, vcx);
    let line = desk.fake.draw_in_book(true);
    vcx.run_until_parked();
    dispatch(ReloadPage, vcx);
    assert_eq!(desk.fake.reloads(), 0);
    assert!(desk.toasts(vcx).iter().any(|t| t == BOOK_NOT_RELOADED));
    writes_fail(false, vcx);
    dispatch(ReloadPage, vcx);
    assert_eq!(desk.fake.reloads(), 1);
    assert_eq!(desk.note_uids(vcx), [line]);
}

#[gpui::test]
fn a_note_that_cannot_be_read_goes_into_a_file_and_is_said(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    let note = RawValue::from_string(r#"{"kind":"scent","text":"roses"}"#.into()).unwrap();
    desk.fake.post_book(Message::Note { rev: 50, note });
    vcx.run_until_parked();
    let files = desk.recovered();
    assert_eq!(files.len(), 1);
    assert!(files[0].contains("roses"));
    assert!(
        desk.toasts(vcx)
            .iter()
            .any(|toast| toast.starts_with("A note could not be kept in the library")),
        "{:?}",
        desk.toasts(vcx)
    );
}

#[gpui::test]
fn next_note_goes_through_the_notes_and_begins_again(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    dispatch(NextNote, vcx);
    assert!(desk.toasts(vcx).iter().any(|t| t == NO_NOTES_YET));
    desk.fake.read_to(10);
    let first = desk.fake.note_in_book("bookmark", json!({}), "", "", true);
    desk.fake.read_to(20);
    // Two lines on one page are one stop.
    let line = desk.fake.draw_in_book(true);
    desk.fake.draw_in_book(true);
    desk.fake.read_to(30);
    let last = desk.fake.note_in_book("bookmark", json!({}), "", "", true);
    desk.fake.read_to(0);
    vcx.run_until_parked();
    desk.fake.forget_book_calls();
    for _ in 0..4 {
        dispatch(NextNote, vcx);
    }
    dispatch(PreviousNote, vcx);
    let gone: Vec<String> = desk
        .fake
        .book_calls()
        .iter()
        .map(|call| {
            let (name, argument) = call.split_once(' ').unwrap();
            assert_eq!(name, "goto_note");
            serde_json::from_str::<Value>(argument).unwrap()["uid"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(
        gone,
        [first.clone(), line, last.clone(), first, last],
        "forward, round, and back"
    );
}

// ----- the keyboard -----------------------------------------------------------------------

#[gpui::test]
fn the_keys_of_a_book_reach_its_page(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.forget_book_calls();
    for (key, call) in [
        ("cmd-shift-h", r#"mark {"kind":"highlight"}"#),
        ("cmd-u", r#"mark {"kind":"underline"}"#),
        ("cmd-d", "bookmark"),
        ("cmd-alt-m", "note_here"),
        ("cmd-shift-l", "side"),
        ("cmd-[", "back"),
        ("cmd-z", "undo"),
        ("cmd-shift-z", "redo"),
        ("cmd-=", "zoom"),
        ("cmd--", "zoom"),
    ] {
        desk.fake.forget_book_calls();
        vcx.simulate_keystrokes(key);
        vcx.run_until_parked();
        let calls = desk.fake.book_calls();
        assert!(
            calls.len() == 1 && calls[0].starts_with(call),
            "{key}: {calls:?}"
        );
    }
    // What is typed is the page's: the tools, the turns, a note's letters.
    for key in [
        "p", "h", "e", "v", "space", "right", "left", "escape", "enter", "1", "[",
    ] {
        assert!(!desk.fake.press(key), "{key} stays in the page");
    }
    assert!(desk.fake.press("ctrl-enter"), "the menu is the app's");
}

#[gpui::test]
fn undo_is_the_words_own_while_a_note_is_typed(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.set_book_status(|status| status.editing = true);
    vcx.run_until_parked();
    desk.fake.forget_book_calls();
    vcx.simulate_keystrokes("cmd-z");
    vcx.run_until_parked();
    assert!(desk.fake.book_calls().is_empty(), "no note is taken back");
}

#[gpui::test]
fn go_to_page_takes_a_page_or_a_share(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    dispatch(GoToPage, vcx);
    vcx.simulate_input("133");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(desk.stored_page(vcx), Some(132));
    assert_eq!(desk.stored(vcx).furthest, 0.0, "looked at, not read");
    dispatch(GoToPage, vcx);
    vcx.simulate_input("50 %");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(desk.stored_page(vcx), Some(200));
    // A page it does not have is no row, and nothing moves.
    dispatch(GoToPage, vcx);
    vcx.simulate_input("401");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(desk.stored_page(vcx), Some(200));
}

#[gpui::test]
fn find_in_a_book_counts_and_goes_on(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.set_book_words("the woods, the pond, The beans");
    vcx.simulate_keystrokes("cmd-f");
    vcx.run_until_parked();
    vcx.simulate_input("the");
    vcx.run_until_parked();
    assert!(
        desk.state(vcx).contains("find=\"the\":1/3"),
        "{}",
        desk.state(vcx)
    );
    desk.fake.forget_book_calls();
    vcx.simulate_keystrokes("cmd-g");
    vcx.run_until_parked();
    assert!(
        desk.fake.book_calls()[0].starts_with("find "),
        "{:?}",
        desk.fake.book_calls()
    );
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(
        desk.state(vcx).contains("focus=book"),
        "{}",
        desk.state(vcx)
    );
}

#[gpui::test]
fn the_palette_offers_what_a_book_can_do(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    let titles = |vcx: &mut VisualTestContext| {
        vcx.simulate_keystrokes("cmd-shift-p");
        vcx.run_until_parked();
        let titles = desk.workspace.read_with(vcx, |w, cx| {
            w.modal_layer()
                .read(cx)
                .active::<CommandPalette>()
                .expect("the palette is open")
                .read(cx)
                .delegate
                .listed_titles()
        });
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        titles
    };
    let on_a_book = [
        "Next page",
        "Previous page",
        "Go to page…",
        "Back to where I was",
        "Go to furthest read",
        "Mark as finished",
        "Read",
        "Pencil",
        "Highlighter",
        "Write on the page",
        "Eraser",
        "Highlight selected words",
        "Underline selected words",
        "Add note…",
        "Add bookmark",
        "Next note",
        "Previous note",
        "Contents and notes",
        "Export notes…",
        "Export book file…",
    ];
    let have = titles(vcx);
    for wanted in on_a_book.iter().chain(&[
        "Find",
        "Zoom in",
        "Rename book",
        "Go to book",
        "Reload book",
        "Export",
        "Import book…",
        "Continue reading",
    ]) {
        assert!(have.iter().any(|t| t == wanted), "{wanted}: {have:?}");
    }
    for gone in [
        "Bold",
        "Print",
        "Version history",
        "Document settings",
        "Add comment",
        "Zoom to life size",
        "Rename document",
    ] {
        assert!(!have.iter().any(|t| t == gone), "{gone}: {have:?}");
    }
    // A book whose text flows has no pencil.
    let flowing = add_book(&desk.library, "a.fb2", &fb2("Emma", "Jane Austen"), vcx);
    desk.open(flowing, vcx);
    desk.fake.book_ready(Layout::Flowing, 5);
    vcx.run_until_parked();
    let have = titles(vcx);
    assert!(!have.iter().any(|t| t == "Pencil"), "{have:?}");
    assert!(have.iter().any(|t| t == "Highlighter"), "{have:?}");
    // On a text none of them is offered, and going on reading is.
    desk.open(desk.text, vcx);
    let have = titles(vcx);
    for gone in on_a_book {
        assert!(!have.iter().any(|t| t == gone), "{gone}: {have:?}");
    }
    assert!(have.iter().any(|t| t == "Continue reading"));
}

#[gpui::test]
fn commands_that_do_not_apply_say_what_a_book_is(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    dispatch(Print, vcx);
    dispatch(innerword_comments::AddComment, vcx);
    dispatch(innerword_app::actions::TogglePageView, vcx);
    let said = desk.toasts(vcx);
    for sentence in [
        NO_PRINT_OF_A_BOOK,
        NO_COMMENTS_ON_A_BOOK,
        NO_SETTINGS_ON_A_BOOK,
    ] {
        assert!(said.iter().any(|t| t == sentence), "{sentence}: {said:?}");
    }
    // Before the page is there its commands say that.
    desk.open(desk.text, vcx);
    desk.open(desk.book, vcx);
    dispatch(NextPage, vcx);
    assert!(desk.toasts(vcx).iter().any(|t| t == BOOK_LOADING));
}

#[gpui::test]
fn a_book_is_not_sent_to_the_assistant(cx: &mut TestAppContext) {
    init(cx);
    let backend = std::sync::Arc::new(innerword_assistant::FakeBackend::new());
    cx.update(|cx| innerword_app::assistant::set_backend(backend, cx));
    let fake = cx.update(pages::use_fake);
    let library = library(cx);
    let book = add_book(&library, "Walden.pdf", &pdf("walden"), cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    workspace.update_in(vcx, |w, window, cx| {
        w.open_document(book, true, window, cx);
    });
    vcx.run_until_parked();
    fake.book_ready(Layout::Fixed, 10);
    vcx.run_until_parked();
    assert!(workspace.read_with(vcx, |w, _| w.assistant_shown()));
    for key in ["cmd-j", "cmd-3"] {
        vcx.simulate_keystrokes(key);
        vcx.run_until_parked();
        assert_eq!(
            toasts(&workspace, vcx).last().map(String::as_str),
            Some(NOT_SENT_TO_THE_ASSISTANT),
            "{key}"
        );
        dispatch(DismissNotifications, vcx);
    }
    assert!(vcx.debug_bounds("status-assistant").is_none());
    assert!(!workspace.read_with(vcx, |w, _| w.has_right_panel()));
}

// ----- the pointer --------------------------------------------------------------------------

#[gpui::test]
fn the_status_bar_says_where_the_reader_is_and_its_menu_goes_places(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to(132);
    desk.workspace.update(vcx, |w, cx| {
        w.go_in_book(
            &Place::from_json(r#"{"page":4,"y":0,"fraction":0.01}"#).unwrap(),
            cx,
        )
    });
    vcx.run_until_parked();
    click("status-book", vcx);
    let items = menu(vcx);
    assert_eq!(
        items,
        [
            "Back to page 133",
            "Go to Page…",
            "Furthest Read \u{b7} 33 %",
            "-",
            "Mark as Finished"
        ]
    );
    click_item("Back to page 133", vcx);
    assert_eq!(desk.stored_page(vcx), Some(132));
    click("status-book", vcx);
    click_item("Mark as Finished", vcx);
    assert!(desk.stored(vcx).finished_at.is_some());
    assert!(desk.state(vcx).contains("finished=yes"));
    dispatch(ToggleFinished, vcx);
    assert!(desk.stored(vcx).finished_at.is_none());
}

#[gpui::test]
fn the_menus_of_a_book_have_everything_it_can_do(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    let wanted = [
        "Highlight",
        "Underline",
        "Add Note…",
        "Bookmark",
        "Contents and Notes",
        "Next Note",
        "Previous Note",
        "Find in Book…",
        "Go to Page…",
        "Export Notes…",
        "Export Book File…",
        "Reload Book",
    ];
    // The title's menu.
    click("title-chevron", vcx);
    let title = menu(vcx);
    for item in wanted.iter().chain(&["Rename…", "Tool"]) {
        assert!(
            title.iter().any(|l| l.starts_with(item)),
            "{item}: {title:?}"
        );
    }
    assert!(
        !title
            .iter()
            .any(|l| l == "Print…" || l == "Version History…")
    );
    dismiss_menu(vcx);
    // The menu from the keyboard.
    vcx.simulate_keystrokes("ctrl-enter");
    vcx.run_until_parked();
    let keyboard = menu(vcx);
    for item in wanted {
        assert!(keyboard.iter().any(|l| l == item), "{item}: {keyboard:?}");
    }
    dismiss_menu(vcx);
    // The right-click menu in the page is WebKit's with the app's items: the
    // tools and the turns too, and each runs its command.
    let page = desk.fake.menu_titles();
    for item in wanted.iter().chain(&[
        "Pencil",
        "Highlighter",
        "Write on the Page",
        "Eraser",
        "Next Page",
    ]) {
        assert!(
            page.iter().any(|t| t.split('\t').next() == Some(*item)),
            "{item}: {page:?}"
        );
    }
    let pencil = page.iter().position(|t| t.starts_with("Pencil")).unwrap() as u32 + 1;
    desk.fake.choose_in_menu(pencil);
    vcx.run_until_parked();
    assert!(
        desk.state(vcx).contains("tool=pencil"),
        "{}",
        desk.state(vcx)
    );
}

#[gpui::test]
fn the_menu_bar_has_the_books_commands(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    let on_a_book: [&dyn gpui::Action; 15] = [
        &HighlightInBook,
        &UnderlineInBook,
        &AddNote,
        &AddBookmark,
        &Pencil,
        &WriteOnPage,
        &Eraser,
        &ReadBook,
        &NextPage,
        &PreviousPage,
        &FurthestRead,
        &ToggleContents,
        &ExportNotes,
        &ExportBookFile,
        &ToggleFinished,
    ];
    let everything: Vec<&'static str> =
        innerword_app::menus::menu_actions(&innerword_app::menus::app_menus())
            .iter()
            .map(|(_, action)| action.name())
            .collect();
    for action in on_a_book {
        assert!(everything.contains(&action.name()), "{}", action.name());
        assert!(available(action, vcx), "{} is enabled", action.name());
    }
    assert!(everything.contains(&gpui::Action::name(&ImportBook)));
    assert!(everything.contains(&gpui::Action::name(&ContinueReading)));
    // Over a text they are grey.
    desk.open(desk.text, vcx);
    for action in on_a_book {
        assert!(!available(action, vcx), "{} is grey", action.name());
    }
    assert!(available(&ContinueReading, vcx));
}

/// The middle of the library's row of `id`.
fn row_of(desk: &Desk, id: DocumentId, cx: &mut VisualTestContext) -> Point<Pixels> {
    use innerword_library::{HEADER_HEIGHT, LibraryItem, ROOT_ROW_HEIGHT, ROW_HEIGHT};
    let ix = desk.workspace.read_with(cx, |w, cx| {
        w.panel()
            .read(cx)
            .visible_items()
            .iter()
            .position(|row| *row == LibraryItem::Document(id))
            .expect("the book has a row")
    });
    let sidebar = cx.debug_bounds("sidebar").expect("the sidebar is drawn");
    gpui::point(
        sidebar.left() + px(120.),
        sidebar.top()
            + innerword_ui::theme::TITLEBAR_HEIGHT
            + HEADER_HEIGHT
            + ROOT_ROW_HEIGHT
            + px(4.)
            + ROW_HEIGHT * ix as f32
            + ROW_HEIGHT / 2.,
    )
}

#[gpui::test]
fn the_row_of_a_book_has_its_menu(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    let at = row_of(&desk, desk.book, vcx);
    let right_click = |vcx: &mut VisualTestContext| {
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        vcx.run_until_parked();
    };
    right_click(vcx);
    let items = menu(vcx);
    for item in ["Mark as Finished", "Export Notes…", "Export Book File…"] {
        assert!(items.iter().any(|l| l == item), "{item}: {items:?}");
    }
    assert!(!items.iter().any(|l| l == "Version History…"), "{items:?}");
    click_item("Mark as Finished", vcx);
    let finished = |vcx: &mut VisualTestContext| {
        desk.library
            .read_with(vcx, |l, _| l.book_progress(desk.book))
            .is_some_and(|progress| progress.finished)
    };
    assert!(finished(vcx));
    right_click(vcx);
    click_item("Mark as Not Finished", vcx);
    assert!(!finished(vcx));
}

// ----- the side list, the look, the theme -----------------------------------------------------

#[gpui::test]
fn the_side_list_opens_and_closes_with_its_command(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    dispatch(ToggleContents, vcx);
    assert!(desk.state(vcx).contains("side=contents"));
    desk.fake
        .set_book_status(|status| status.side = Some(Tab::Notes));
    vcx.run_until_parked();
    dispatch(ToggleContents, vcx);
    assert!(desk.state(vcx).contains("side=none"));
}

#[gpui::test]
fn how_books_look_is_kept_for_every_book(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    let mut changed = innerword_book_web::Settings::default();
    let mut value: Value = serde_json::from_str(&changed.to_json()).unwrap();
    assert!(value.is_object());
    // Whatever the page posts comes back to the next book.
    if let Some(size) = value.get_mut("size") {
        *size = json!(130);
    }
    changed = innerword_book_web::Settings::from_json(&value.to_string()).unwrap();
    desk.fake.post_book(Message::Settings(changed.clone()));
    vcx.run_until_parked();
    let other = add_book(&desk.library, "Emma.pdf", &pdf("emma"), vcx);
    desk.open(other, vcx);
    let served: Value = desk.served()["settings"].clone();
    let wanted: Value = serde_json::from_str(&changed.to_json()).unwrap();
    assert_eq!(served, wanted);
}

#[gpui::test]
fn the_theme_of_the_app_reaches_the_page(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.forget_book_calls();
    let before = desk.served()["theme"].clone();
    let other = match before.as_str() {
        Some("night") => innerword_ui::ThemeMode::Light,
        _ => innerword_ui::ThemeMode::Dark,
    };
    desk.workspace.update(vcx, |w, cx| w.set_theme(other, cx));
    vcx.run_until_parked();
    let calls = desk.fake.book_calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].starts_with("theme"), "{calls:?}");
}

// ----- adding books ---------------------------------------------------------------------------

/// Writes `files` into a new folder.
fn files_of(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in files {
        std::fs::write(dir.path().join(name), bytes).unwrap();
    }
    dir
}

/// Lets the app work until no book is being added any more.
pub(super) fn wait_until_added(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let started = Instant::now();
    loop {
        cx.run_until_parked();
        if !workspace.read_with(cx, |w, _| w.is_adding_books()) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the books were not added"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.run_until_parked();
}

fn import(desk: &Desk, paths: Vec<PathBuf>, cx: &mut VisualTestContext) -> BooksReport {
    cx.update(|_, cx| pages::choose_beforehand(paths, cx));
    dispatch(ImportBook, cx);
    wait_until_added(&desk.workspace, cx);
    desk.workspace
        .read_with(cx, |w, _| w.last_books_report().cloned())
        .expect("a gesture ended")
}

fn last_note(desk: &Desk, cx: &mut VisualTestContext) -> (String, Option<String>) {
    desk.workspace.read_with(cx, |w, cx| {
        w.toast_layer()
            .read(cx)
            .toasts()
            .last()
            .map(|toast| {
                (
                    toast.message.to_string(),
                    toast.action_label().map(ToString::to_string),
                )
            })
            .expect("a note")
    })
}

fn title_of(desk: &Desk, id: DocumentId, cx: &mut VisualTestContext) -> String {
    desk.library
        .read_with(cx, |l, _| l.document_meta(id).unwrap().title)
}

#[gpui::test]
fn import_book_keeps_the_file_as_it_is_and_opens_the_first(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    // More than one piece of 8 MB.
    let mut large = pdf("large");
    large.resize(9 * 1024 * 1024, b' ');
    let input = files_of(&[
        ("The Odyssey.pdf", &large),
        ("emma.fb2", &fb2("Emma", "Jane Austen")),
    ]);
    let report = import(
        &desk,
        vec![
            input.path().join("The Odyssey.pdf"),
            input.path().join("emma.fb2"),
        ],
        vcx,
    );
    assert_eq!(report.added(), 2, "{report:?}");
    let ids = report.ids();
    assert_eq!(title_of(&desk, ids[0], vcx), "The Odyssey");
    assert_eq!(title_of(&desk, ids[1], vcx), "Emma", "the book's own title");
    assert_eq!(desk.open_book(vcx), Some(ids[0]), "the first one opens");
    assert_eq!(last_note(&desk, vcx), ("2 books added".to_string(), None));
    // The bytes are the file's.
    let manifest = desk.library.read_with(vcx, |l, _| {
        let stored = l.document(ids[0]).unwrap();
        assert_eq!(stored.meta.kind, DocumentKind::Book);
        Manifest::from_json(&stored.content).unwrap()
    });
    assert_eq!(manifest.parts.len(), 2);
    let mut back = Vec::new();
    desk.library.read_with(vcx, |l, _| {
        innerword_book::write_out(
            &manifest,
            |hex| {
                let id = innerword_library::store::FileId::parse(hex).unwrap();
                Ok(l.store().file_bytes(&id).unwrap())
            },
            &mut back,
        )
        .unwrap()
    });
    assert_eq!(back, large);
}

#[gpui::test]
fn the_same_file_twice_opens_the_book_that_is_there(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to(44);
    desk.fake.draw_in_book(true);
    vcx.run_until_parked();
    desk.open(desk.text, vcx);
    let input = files_of(&[("Another name.pdf", &pdf("walden"))]);
    let file = input.path().join("Another name.pdf");
    let report = import(&desk, vec![file.clone()], vcx);
    assert_eq!(report.added(), 0);
    assert_eq!(report.ids(), [desk.book]);
    assert_eq!(desk.open_book(vcx), Some(desk.book));
    assert_eq!(desk.served()["place"]["page"], 44);
    assert_eq!(
        last_note(&desk, vcx).0,
        "“Walden” is in the library already"
    );
    // From the trash it comes back, with the place and the notes.
    desk.library
        .update(vcx, |l, cx| l.trash_document(desk.book, cx).unwrap());
    vcx.run_until_parked();
    assert_eq!(desk.open_book(vcx), None);
    let report = import(&desk, vec![file], vcx);
    assert!(
        matches!(
            report.books[0].outcome,
            BookOutcome::AlreadyThere {
                from_trash: true,
                ..
            }
        ),
        "{report:?}"
    );
    assert_eq!(desk.open_book(vcx), Some(desk.book));
    assert_eq!(desk.served()["place"]["page"], 44);
    assert_eq!(desk.notes(vcx).len(), 1);
}

#[gpui::test]
fn what_cannot_be_a_book_is_refused_with_a_sentence(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    let books_before = desk.library.read_with(vcx, |l, _| l.books().unwrap().len());
    let input = files_of(&[
        ("letter.pdf", b"Dear Ann,"),
        ("nothing.epub", b""),
        ("comic.cbr", b"Rar!\x1a\x07\x00rest"),
        ("good.pdf", &pdf("good")),
    ]);
    std::fs::create_dir(input.path().join("Folder.epub")).unwrap();
    let at = |name: &str| input.path().join(name);
    // Alone the sentence is the note.
    let report = import(&desk, vec![at("letter.pdf")], vcx);
    assert_eq!(report.not_added(), 1);
    assert_eq!(
        last_note(&desk, vcx).0,
        "“letter.pdf” is not a book that can be read here: PDF, EPUB, MOBI, AZW3, FB2 and CBZ can"
    );
    assert_eq!(desk.open_book(vcx), None);
    // Several: the good one is there, the others are behind Show Why.
    let report = import(
        &desk,
        vec![
            at("nothing.epub"),
            at("comic.cbr"),
            at("Folder.epub"),
            at("good.pdf"),
            at("gone.pdf"),
        ],
        vcx,
    );
    assert_eq!((report.added(), report.not_added()), (1, 4), "{report:?}");
    assert_eq!(
        last_note(&desk, vcx),
        (
            "1 book added, 4 not added".to_string(),
            Some("Show Why".to_string())
        )
    );
    let sentences: Vec<&str> = report
        .books
        .iter()
        .filter_map(|book| match &book.outcome {
            BookOutcome::NotAdded { sentence } => Some(sentence.as_str()),
            _ => None,
        })
        .collect();
    assert!(sentences[0].contains("is empty"), "{sentences:?}");
    assert!(sentences[1].contains("RAR archive"), "{sentences:?}");
    assert!(sentences[2].contains("is a folder"), "{sentences:?}");
    assert!(sentences[3].contains("could not be read"), "{sentences:?}");
    dispatch(ShowBookReport, vcx);
    assert!(desk.workspace.read_with(vcx, |w, cx| {
        w.modal_layer().read(cx).is_open::<PageReport>()
    }));
    let books_after = desk.library.read_with(vcx, |l, _| l.books().unwrap().len());
    assert_eq!(books_after, books_before + 1);
}

#[gpui::test]
fn files_dropped_on_the_sidebar_and_on_the_text_are_added(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    let folder = desk
        .library
        .update(vcx, |l, cx| l.create_folder(None, "Shelf", cx).unwrap().id);
    let input = files_of(&[
        ("one.pdf", &pdf("one")),
        ("readme.txt", b"no book"),
        ("two.fb2", &fb2("Two", "Ann")),
        ("three.pdf", &pdf("three")),
    ]);
    let at = |name: &str| input.path().join(name);
    let panel = desk.workspace.read_with(vcx, |w, _| w.panel().clone());
    let paths = vec![at("one.pdf"), at("readme.txt")];
    panel.update(vcx, |_, cx| {
        cx.emit(LibraryPanelEvent::DropPaths {
            paths,
            folder: Some(folder),
        })
    });
    vcx.run_until_parked();
    wait_until_added(&desk.workspace, vcx);
    let report = desk
        .workspace
        .read_with(vcx, |w, _| w.last_books_report().cloned())
        .expect("the drop was taken as books");
    let one = report.ids()[0];
    let meta = desk
        .library
        .read_with(vcx, |l, _| l.document_meta(one).unwrap());
    assert_eq!((meta.title.as_str(), meta.folder_id), ("one", Some(folder)));
    assert_eq!(report.left_out, [at("readme.txt")]);
    // On an open book.
    assert_eq!(desk.open_book(vcx), Some(one));
    desk.workspace.update_in(vcx, |w, window, cx| {
        w.files_dropped_on_page(vec![at("two.fb2")], window, cx);
    });
    vcx.run_until_parked();
    wait_until_added(&desk.workspace, vcx);
    let titles = |vcx: &mut VisualTestContext| {
        desk.library.read_with(vcx, |l, _| {
            let mut titles: Vec<String> = l
                .books()
                .unwrap()
                .into_iter()
                .map(|b| b.meta.title)
                .collect();
            titles.sort();
            titles
        })
    };
    assert_eq!(titles(vcx), ["Two", "Walden", "one"]);
    // On the text: a book is no picture, and the text is as it was.
    desk.open(desk.text, vcx);
    let editor = desk.workspace.read_with(vcx, |w, _| w.editor().clone());
    let before = editor_text(&desk.workspace, vcx);
    editor.update_in(vcx, |editor, window, cx| {
        editor.drop_files(
            &[at("three.pdf")],
            gpui::point(px(500.), px(200.)),
            window,
            cx,
        );
    });
    for _ in 0..3 {
        vcx.executor().advance_clock(Duration::from_millis(1));
        vcx.run_until_parked();
    }
    wait_until_added(&desk.workspace, vcx);
    assert_eq!(titles(vcx), ["Two", "Walden", "one", "three"]);
    desk.open(desk.text, vcx);
    assert_eq!(editor_text(&desk.workspace, vcx), before);
}

/// A file whose reading waits until the test lets it go on.
struct SlowFile(PathBuf);

impl SlowFile {
    fn new(dir: &Path) -> SlowFile {
        let path = dir.join("slow.pdf");
        let made = std::process::Command::new("/usr/bin/mkfifo")
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success());
        SlowFile(path)
    }
}

impl Drop for SlowFile {
    /// Whoever still waits to open it is let go.
    fn drop(&mut self) {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.0)
            .ok();
    }
}

#[gpui::test]
fn adding_books_can_be_cancelled_from_its_note_and_the_palette(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    let input = files_of(&[("good.pdf", &pdf("good"))]);
    let slow = SlowFile::new(input.path());
    let good = input.path().join("good.pdf");
    let begin = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| pages::choose_beforehand(vec![slow.0.clone(), good.clone()], cx));
        dispatch(ImportBook, vcx);
        assert!(desk.workspace.read_with(vcx, |w, _| w.is_adding_books()));
    };
    begin(vcx);
    assert_eq!(
        desk.workspace.read_with(vcx, |w, _| w.adding_books_note()),
        None,
        "no note for what is done at once"
    );
    vcx.executor()
        .advance_clock(ADDING_NOTE_DELAY + Duration::from_millis(10));
    vcx.run_until_parked();
    let (note, button) = last_note(&desk, vcx);
    assert!(note.starts_with("Adding 2 books…"), "{note}");
    assert_eq!(button.as_deref(), Some("Cancel"));
    // The app is not held up: a text can be written in meanwhile.
    type_text(&desk.workspace, "Still here. ", vcx);
    assert!(editor_text(&desk.workspace, vcx).contains("Still here."));
    dispatch(CancelAddingBooks, vcx);
    assert!(!desk.workspace.read_with(vcx, |w, _| w.is_adding_books()));
    let report = desk
        .workspace
        .read_with(vcx, |w, _| w.last_books_report().cloned())
        .unwrap();
    assert!(report.cancelled);
    assert_eq!(report.added(), 0);
    assert_eq!(
        last_note(&desk, vcx).0,
        "Stopped adding books: none was added"
    );
    assert!(!available(&CancelAddingBooks, vcx));
    // A note that is clicked away cancels too.
    begin(vcx);
    vcx.executor()
        .advance_clock(ADDING_NOTE_DELAY + Duration::from_millis(10));
    vcx.run_until_parked();
    dispatch(DismissNotifications, vcx);
    assert!(!desk.workspace.read_with(vcx, |w, _| w.is_adding_books()));
}

/// The pieces of books the library on disk has stored.
fn pieces_stored(desk: &Desk) -> i64 {
    let images = rusqlite::Connection::open(desk.dir.path().join("images.db")).unwrap();
    images.busy_timeout(Duration::from_secs(5)).unwrap();
    images
        .query_row("SELECT count(*) FROM files", [], |row| row.get(0))
        .unwrap()
}

/// Waits, without letting the app work, until so many pieces are stored.
fn wait_for_pieces(desk: &Desk, count: i64) {
    let started = Instant::now();
    while pieces_stored(desk) != count {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "{} pieces are stored, not {count}",
            pieces_stored(desk)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A file of three pieces.
fn large_pdf(tag: &str) -> Vec<u8> {
    let mut bytes = pdf(tag);
    bytes.resize(8 * 1024 * 1024, b' ');
    bytes.resize(16 * 1024 * 1024, b'2');
    bytes.resize(17 * 1024 * 1024, b'3');
    bytes
}

#[gpui::test]
fn a_book_that_is_cancelled_leaves_nothing_behind(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    let input = files_of(&[("large.pdf", &large_pdf("large"))]);
    let file = input.path().join("large.pdf");
    let before = pieces_stored(&desk);
    vcx.update(|_, cx| pages::choose_beforehand(vec![file.clone()], cx));
    dispatch(ImportBook, vcx);
    // All of it is there, and its row is not written yet.
    wait_for_pieces(&desk, before + 3);
    dispatch(CancelAddingBooks, vcx);
    // The same file again, at once: it does not lose what the first one takes away.
    let report = import(&desk, vec![file.clone()], vcx);
    assert_eq!(report.added(), 1, "{report:?}");
    wait_for_pieces(&desk, before + 3);
    desk.library.read_with(vcx, |l, _| {
        let book = l.document(report.ids()[0]).unwrap();
        for part in Manifest::from_json(&book.content).unwrap().parts {
            let id = innerword_library::store::FileId::parse(&part.file).unwrap();
            assert!(l.store().file_bytes(&id).unwrap().is_some());
        }
    });
    let other = files_of(&[("other.pdf", &large_pdf("other"))]);
    vcx.update(|_, cx| pages::choose_beforehand(vec![other.path().join("other.pdf")], cx));
    dispatch(ImportBook, vcx);
    // Its two later pieces are the ones that are there already.
    wait_for_pieces(&desk, before + 4);
    dispatch(CancelAddingBooks, vcx);
    vcx.run_until_parked();
    wait_for_pieces(&desk, before + 3);
}

#[gpui::test]
fn a_book_whose_row_is_not_written_leaves_nothing_behind(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    let input = files_of(&[("large.pdf", &large_pdf("large"))]);
    let before = pieces_stored(&desk);
    vcx.update(|_, cx| {
        pages::choose_beforehand(vec![input.path().join("large.pdf")], cx);
    });
    dispatch(ImportBook, vcx);
    wait_for_pieces(&desk, before + 3);
    // One of them is lost before the row is written, which refuses the book.
    rusqlite::Connection::open(desk.dir.path().join("images.db"))
        .unwrap()
        .execute(
            "DELETE FROM files WHERE rowid = (SELECT max(rowid) FROM files)",
            [],
        )
        .unwrap();
    wait_until_added(&desk.workspace, vcx);
    let (note, _) = last_note(&desk, vcx);
    assert!(note.starts_with("“large” was not added: "), "{note}");
    wait_for_pieces(&desk, before);
}

#[gpui::test]
fn a_book_the_disk_has_no_room_for_is_not_begun(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    let input = files_of(&[("large.pdf", &large_pdf("large"))]);
    let file = input.path().join("large.pdf");
    let before = pieces_stored(&desk);
    // Room for the book and not for its copy among the backups.
    vcx.update(|_, cx| books::pretend_free_space(220 * 1024 * 1024, cx));
    let report = import(&desk, vec![file.clone()], vcx);
    assert_eq!(report.not_added(), 1);
    assert_eq!(
        last_note(&desk, vcx).0,
        "“large.pdf” was not added: a book is kept twice, the second time among the backups, so \
         this one needs 234 MB of free space, and the disk has 220 MB"
    );
    assert_eq!(pieces_stored(&desk), before);
    vcx.update(|_, cx| books::pretend_free_space(240 * 1024 * 1024, cx));
    assert_eq!(import(&desk, vec![file.clone()], vcx).added(), 1);
    // A file the library has needs nothing.
    vcx.update(|_, cx| books::pretend_free_space(0, cx));
    assert_eq!(import(&desk, vec![file], vcx).there_already(), 1);
}

#[gpui::test]
fn an_item_opened_while_a_book_is_added_stays_open(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    let other = add_document(&desk.library, None, &simple_document("Other", "x"), vcx);
    let input = files_of(&[("good.pdf", &pdf("good"))]);
    let slow = SlowFile::new(input.path());
    let paths = vec![slow.0.clone(), input.path().join("good.pdf")];
    desk.workspace.update_in(vcx, |w, window, cx| {
        w.import_books(paths, vec![], None, window, cx);
    });
    vcx.run_until_parked();
    desk.open(other, vcx);
    // The first file is read now (it is no book), and then the good one.
    drop(slow);
    wait_until_added(&desk.workspace, vcx);
    let report = desk
        .workspace
        .read_with(vcx, |w, _| w.last_books_report().cloned())
        .unwrap();
    assert_eq!(report.added(), 1, "{report:?}");
    assert_eq!(
        desk.workspace.read_with(vcx, |w, _| w.open_document_id()),
        Some(other)
    );
}

// ----- going on reading ---------------------------------------------------------------------

#[gpui::test]
fn continue_reading_opens_the_book_read_last(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    dispatch(ContinueReading, vcx);
    assert!(desk.toasts(vcx).iter().any(|t| t == NOTHING_READ_YET));
    let other = add_book(&desk.library, "Emma.pdf", &pdf("emma"), vcx);
    desk.open(desk.book, vcx);
    vcx.executor().advance_clock(Duration::from_secs(1));
    std::thread::sleep(Duration::from_millis(3));
    desk.open(other, vcx);
    desk.open(desk.text, vcx);
    dispatch(ContinueReading, vcx);
    assert_eq!(desk.open_book(vcx), Some(other));
}

#[gpui::test]
fn quick_open_says_how_far_a_book_was_read(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to(132);
    vcx.run_until_parked();
    desk.open(desk.text, vcx);
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("walden");
    vcx.run_until_parked();
    let details = desk.workspace.read_with(vcx, |w, cx| {
        let picker = w
            .modal_layer()
            .read(cx)
            .active::<innerword_ui::Picker<innerword_app::quick_open::QuickOpenDelegate>>()
            .expect("quick open is open");
        let delegate = &picker.read(cx).delegate;
        (0..innerword_ui::PickerDelegate::entry_count(delegate))
            .filter_map(
                |ix| match innerword_ui::PickerDelegate::entry(delegate, ix, cx) {
                    innerword_ui::PickerEntry::Item(item) => item.detail.map(|d| d.to_string()),
                    _ => None,
                },
            )
            .collect::<Vec<_>>()
    });
    assert!(
        details.iter().any(|d| d.contains("Book \u{b7} 33 %")),
        "{details:?}"
    );
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(desk.open_book(vcx), Some(desk.book));
}

// ----- export ---------------------------------------------------------------------------------

fn save_to(path: &Path, desk: &Desk, choice: BookExportChoice, cx: &mut VisualTestContext) {
    desk.workspace.update_in(cx, |w, window, cx| {
        w.export_book(desk.book, choice, window, cx)
    });
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "where, is asked first");
    let path = path.to_path_buf();
    cx.simulate_new_path_selection(move |_| Some(path));
    cx.run_until_parked();
}

#[gpui::test]
fn the_file_of_a_book_is_exported_byte_for_byte_and_its_notes_as_markdown(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("Walden.pdf");
    save_to(&file, &desk, BookExportChoice::File, vcx);
    assert_eq!(std::fs::read(&file).unwrap(), pdf("walden"));
    // The notes, the one the page has not posted among them.
    desk.fake.read_to(40);
    desk.fake.note_in_book(
        "text",
        json!({ "color": "yellow", "box": { "page": 40, "x": 0.5, "y": 0.5, "w": 0.2, "h": 0.1 } }),
        "",
        "Why here?",
        false,
    );
    let notes = out.path().join("Walden notes.md");
    save_to(&notes, &desk, BookExportChoice::Notes, vcx);
    let text = std::fs::read_to_string(&notes).unwrap();
    assert!(
        text.contains("Walden") && text.contains("Why here?"),
        "{text}"
    );
    let left: Vec<_> = std::fs::read_dir(out.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(left.len(), 2, "no file of its own is left: {left:?}");
}

#[gpui::test]
fn a_book_whose_bytes_are_gone_is_not_exported(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    let database = rusqlite::Connection::open(desk.dir.path().join("images.db")).unwrap();
    database.execute("DELETE FROM files", []).unwrap();
    let copy = desk.dir.path().join("backups/images.db");
    assert!(!copy.exists(), "no copy was made in this test");
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("Walden.pdf");
    save_to(&file, &desk, BookExportChoice::File, vcx);
    assert!(!file.exists());
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
    assert!(
        desk.toasts(vcx)
            .iter()
            .any(|toast| toast.starts_with("Could not export to")),
        "{:?}",
        desk.toasts(vcx)
    );
}

#[gpui::test]
fn export_on_a_book_offers_the_file_and_the_notes(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    dispatch(Export, vcx);
    assert!(desk.workspace.read_with(vcx, |w, cx| {
        w.modal_layer()
            .read(cx)
            .is_open::<innerword_app::workspace::BookExportPicker>()
    }));
    vcx.simulate_input("file");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert!(vcx.did_prompt_for_new_path());
}

#[gpui::test]
fn the_exports_of_a_folder_leave_its_books_out_and_say_so(cx: &mut TestAppContext) {
    use innerword_app::export::{
        ExportChoice, ExportDestination, ExportScope, ExportTarget, books_left_out_sentence,
    };
    let (desk, vcx) = desk(cx);
    let folder = desk.library.update(vcx, |library, cx| {
        let folder = library.create_folder(None, "Shelf", cx).unwrap().id;
        library
            .move_document(desk.book, Some(folder), None, cx)
            .unwrap();
        folder
    });
    add_document(
        &desk.library,
        Some(folder),
        &simple_document("Chapter 1", "The ferry came in late."),
        vcx,
    );
    let out = tempfile::tempdir().unwrap();
    let text = out.path().join("shelf.txt");
    desk.workspace.update_in(vcx, |workspace, window, cx| {
        let choice = ExportChoice::new(
            ExportScope::Folder,
            innerword_export::ExportFormat::PlainText,
            ExportDestination::File,
        );
        workspace.export_target(ExportTarget::Folder(folder), choice, window, cx);
    });
    vcx.run_until_parked();
    vcx.simulate_new_path_selection(|_| Some(text.clone()));
    vcx.run_until_parked();
    let written = std::fs::read_to_string(&text).unwrap();
    assert!(written.contains("The ferry came in late."), "{written}");
    assert!(!written.contains("Walden"), "{written}");
    let pdf = out.path().join("shelf.pdf");
    desk.workspace.update_in(vcx, |workspace, window, cx| {
        workspace.export_pdf(
            ExportTarget::Folder(folder),
            ExportScope::Folder,
            window,
            cx,
        )
    });
    vcx.run_until_parked();
    vcx.simulate_new_path_selection(|_| Some(pdf.clone()));
    let started = Instant::now();
    while desk
        .workspace
        .read_with(vcx, |w, _| w.pdf_exporting())
        .is_some()
        || !pdf.exists()
    {
        assert!(started.elapsed() < Duration::from_secs(20), "no PDF");
        vcx.run_until_parked();
        vcx.executor().advance_clock(Duration::from_millis(5));
    }
    vcx.run_until_parked();
    let said = desk.toasts(vcx);
    let told = said
        .iter()
        .filter(|toast| toast.contains(&books_left_out_sentence(1)))
        .count();
    assert_eq!(told, 2, "the text and the PDF: {said:?}");
}

// ----- no page engine ---------------------------------------------------------------------------

#[gpui::test]
fn without_a_page_engine_a_book_shows_its_place_its_notes_and_why(cx: &mut TestAppContext) {
    init(cx);
    let (_dir, library) = library_on_disk(cx);
    let book = add_book(&library, "Walden.pdf", &pdf("walden"), cx);
    let note = innerword_library::NewBookNote {
        uid: "0123456789abcdef0123456789abcdef",
        kind: "text",
        place: r#"{"page":4,"y":0.5,"fraction":0.1}"#,
        sort: 0.1,
        data: r#"{"color":"yellow"}"#,
        quote: "",
        text: "Why here?",
    };
    library.update(cx, |l, cx| {
        l.book_opened(book, cx).unwrap();
        l.put_book_note(book, &note, cx).unwrap();
        let place = innerword_library::NewBookPlace {
            place: r#"{"page":4,"y":0.5,"fraction":0.1}"#,
            fraction: 0.1,
            label: "Page 5 of 50",
            by_reading: true,
        };
        l.set_book_place(book, &place, cx).unwrap();
    });
    let (workspace, vcx) = open_workspace(&library, cx);
    workspace.update_in(vcx, |w, window, cx| {
        w.open_document(book, true, window, cx);
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("book-stand-in").is_some());
    workspace.read_with(vcx, |w, _| {
        assert_eq!(
            w.book_place_label(),
            Some("Page 5 of 50 \u{b7} 10 %".into())
        );
        assert!(w.book_notes_text().contains("Why here?"));
    });
    dispatch(NextPage, vcx);
    assert_eq!(
        toasts(&workspace, vcx).last().map(String::as_str),
        Some(books::NOT_SHOWN_IN_THIS_RUN)
    );
    // It can be closed and quit like any other, and nothing is lost.
    vcx.simulate_keystrokes("cmd-w");
    cx.run_until_parked();
    let reading = library.read_with(cx, |l, _| l.book_reading(book).unwrap().unwrap());
    assert_eq!(reading.fraction, 0.1);
}

#[gpui::test]
fn a_book_the_page_cannot_show_says_why(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    desk.open(desk.book, vcx);
    desk.fake.post_book(Message::Error {
        code: innerword_book_web::bridge::ErrorCode::Damaged,
        message: "This file is damaged. (Invalid Root reference.)".into(),
    });
    vcx.run_until_parked();
    assert!(
        desk.state(vcx).contains("This file is damaged."),
        "{}",
        desk.state(vcx)
    );
    dispatch(NextPage, vcx);
    assert!(
        desk.toasts(vcx)
            .iter()
            .any(|t| t == "This file is damaged.")
    );
    // Its place is not touched by any of this.
    desk.open(desk.text, vcx);
    assert_eq!(desk.stored(vcx).fraction, 0.0);
}

#[gpui::test]
fn a_book_that_never_comes_is_told_of(cx: &mut TestAppContext) {
    let (desk, vcx) = desk(cx);
    let said = |vcx: &mut VisualTestContext| {
        let told = "“Walden” is still opening. If nothing comes, its file may be damaged.";
        desk.toasts(vcx).iter().filter(|t| *t == told).count()
    };
    desk.open(desk.book, vcx);
    vcx.executor()
        .advance_clock(LOADING_PATIENCE - Duration::from_millis(1));
    vcx.run_until_parked();
    assert_eq!(said(vcx), 0);
    vcx.executor().advance_clock(Duration::from_millis(1));
    vcx.run_until_parked();
    assert_eq!(said(vcx), 1);
    // One that is there, and one that was left, say nothing.
    desk.open(desk.text, vcx);
    dispatch(DismissNotifications, vcx);
    desk.open(desk.book, vcx);
    desk.fake.book_ready(Layout::Fixed, 400);
    vcx.run_until_parked();
    vcx.executor().advance_clock(LOADING_PATIENCE);
    vcx.run_until_parked();
    dispatch(ReloadPage, vcx);
    vcx.run_until_parked();
    desk.open(desk.text, vcx);
    vcx.executor().advance_clock(LOADING_PATIENCE);
    vcx.run_until_parked();
    assert_eq!(said(vcx), 0);
}

#[gpui::test]
fn a_book_with_a_missing_piece_is_whole_again_when_its_file_is_imported_again(
    cx: &mut TestAppContext,
) {
    let (desk, vcx) = desk(cx);
    let images = rusqlite::Connection::open(desk.dir.path().join("images.db")).unwrap();
    images.execute("DELETE FROM files", []).unwrap();
    desk.open(desk.book, vcx);
    desk.fake.post_book(Message::Error {
        code: innerword_book_web::bridge::ErrorCode::Damaged,
        message: "The file of this book could not be read. (the book's file answered 500)".into(),
    });
    vcx.run_until_parked();
    assert_eq!(last_note(&desk, vcx).0, IMPORT_IT_AGAIN);
    assert_eq!(desk.fake.reloads(), 0);
    let input = files_of(&[("Walden.pdf", &pdf("walden"))]);
    let report = import(&desk, vec![input.path().join("Walden.pdf")], vcx);
    assert_eq!(report.ids(), [desk.book]);
    assert_eq!(pieces_stored(&desk), 1);
    assert_eq!(desk.fake.reloads(), 1, "the page that said no tries again");
    desk.fake.book_ready(Layout::Fixed, 400);
    vcx.run_until_parked();
    // A book that is shown is left as it is.
    import(&desk, vec![input.path().join("Walden.pdf")], vcx);
    assert_eq!(desk.fake.reloads(), 1);
}

#[gpui::test]
fn a_modal_over_a_book_covers_it_and_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    dispatch(OpenSettings, vcx);
    assert!(
        desk.state(vcx).contains("overlay=dimmed"),
        "{}",
        desk.state(vcx)
    );
    assert!(!desk.fake.hidden(), "the page is never hidden for it");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(
        desk.state(vcx).contains("overlay=none"),
        "{}",
        desk.state(vcx)
    );
    assert!(
        desk.state(vcx).contains("focus=book"),
        "{}",
        desk.state(vcx)
    );
}

#[gpui::test]
fn a_renamed_book_keeps_everything_and_its_page_is_told_at_the_next_load(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    desk.fake.read_to(9);
    vcx.run_until_parked();
    desk.library.update(vcx, |l, cx| {
        l.rename_document(desk.book, "Life in the Woods", cx)
            .unwrap()
    });
    vcx.run_until_parked();
    assert_eq!(desk.fake.reloads(), 0);
    dispatch(ReloadPage, vcx);
    assert_eq!(desk.served()["book"]["title"], "Life in the Woods");
    assert_eq!(desk.served()["place"]["page"], 9);
}

#[gpui::test]
fn the_tools_are_chosen_by_command_and_the_menu_says_which(cx: &mut TestAppContext) {
    let (desk, vcx) = reading(cx);
    for (action, tool) in [
        (Box::new(Pencil) as Box<dyn gpui::Action>, "pencil"),
        (Box::new(WriteOnPage), "write"),
        (Box::new(Eraser), "eraser"),
        (Box::new(ReadBook), "read"),
    ] {
        vcx.update(|window, cx| window.dispatch_action(action, cx));
        vcx.run_until_parked();
        let state = desk.state(vcx);
        assert!(state.contains(&format!("tool={tool}")), "{state}");
    }
    desk.fake.set_book_status(|s| s.tool = Tool::Highlighter);
    vcx.run_until_parked();
    assert!(desk.state(vcx).contains("tool=highlighter"));
}
