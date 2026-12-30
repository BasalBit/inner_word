//! Every write of the store waits for another writer's.
//!
//! Three connections write to one library: the app's own, the autosave's second one and
//! the `innerword` tool. SQLite lets a write wait for the one that has the lock (the busy
//! timeout, five seconds) only while its transaction has read nothing yet. A deferred
//! transaction that reads first and writes then is refused at once with "database is
//! locked", because what it read may be old by the time it could write. So every writing
//! transaction of the store is an immediate one, and this table holds each public writing
//! method of [`Store`] to it: another connection has both files of the library locked for a
//! moment, the method is called meanwhile, waits and succeeds.
//!
//! A new `pub fn (&mut self, ..)` of `Store` fails [`the_table_has_every_writing_method`]
//! until it is a case here.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use common::*;
use innerword_store::{
    BoardContent, Clock, DocumentId, FileId, FolderId, ImageFormat, ImageId, NewBookNote,
    NewBookPlace, NewImage, OpenOptions, PageContent, SnapshotId, SnapshotPolicy, Store,
};
use rusqlite::Connection;

/// How long the other connection keeps the lock once the method was called: far less than
/// the store's busy timeout.
const HOLD: Duration = Duration::from_millis(40);

const SCENE: &str = r#"{"type":"excalidraw","elements":[]}"#;
const OTHER_SCENE: &str = r#"{"type":"excalidraw","elements":[],"appState":{}}"#;
const NO_FILES: &str = r#"{"files":[]}"#;
const A_TABLE: &str = r#"{"blocks":[{"type":"table","rows":[]}]}"#;

fn page(title: &str) -> PageContent<'_> {
    PageContent {
        manifest: NO_FILES,
        title,
        plain_text: "page words",
        word_count: 2,
        char_count: 10,
        source_url: None,
    }
}

fn board(scene: &str) -> BoardContent<'_> {
    BoardContent {
        scene,
        files: &[],
        plain_text: "",
        word_count: 0,
        char_count: 0,
    }
}

fn picture(bytes: &[u8]) -> NewImage<'_> {
    NewImage {
        bytes,
        format: ImageFormat::Png,
        width: 4,
        height: 3,
        density: 72,
    }
}

/// What the methods are called on.
struct Things {
    folder: FolderId,
    other_folder: FolderId,
    one: DocumentId,
    page: DocumentId,
    board: DocumentId,
    book: DocumentId,
    version: SnapshotId,
    trashed_document: DocumentId,
    trashed_folder: FolderId,
    image: ImageId,
    file: FileId,
}

/// A library on disk with one of everything, and the picture and the page file stamped as
/// named by nothing, so that touching them writes.
fn library(dir: &Path) -> (Store, Things) {
    let database = dir.join("library.db");
    let clock = Clock::manual(START);
    let mut store = Store::open_with(
        &database,
        OpenOptions {
            clock: clock.clone(),
            daily_backup: false,
            ..OpenOptions::default()
        },
    )
    .unwrap();
    let folder = store.create_folder(None, "A").unwrap().id;
    let other_folder = store.create_folder(None, "B").unwrap().id;
    let one = doc(&mut store, Some(folder), "One", "one words").id;
    doc(&mut store, Some(folder), "Two", "two words");
    let page = store.create_page(None, &page("A page")).unwrap().id;
    let board = store
        .create_board(None, "A whiteboard", &board(SCENE))
        .unwrap()
        .meta
        .id;
    let book = store.create_book(None, "A book", NO_FILES).unwrap().id;
    store.put_book_note(book, &note("a", "words")).unwrap();
    let version = store
        .create_labeled_snapshot(one, "Before an edit")
        .unwrap()
        .id;
    store.create_snapshot(one).unwrap();
    let trashed_document = doc(&mut store, None, "Gone", "gone words").id;
    store.trash_document(trashed_document).unwrap();
    let trashed_folder = store.create_folder(None, "Gone too").unwrap().id;
    store.trash_folder(trashed_folder).unwrap();
    store.set_setting("a.setting", &1).unwrap();
    let image = store.put_image(&picture(b"a picture")).unwrap().id;
    let file = store.put_file(b"a page file").unwrap().id;
    let images = Connection::open(dir.join("images.db")).unwrap();
    images
        .execute_batch(
            "UPDATE images SET unreferenced_since = 1; UPDATE files SET unreferenced_since = 1;",
        )
        .unwrap();
    clock.advance_ms(DAY);
    let things = Things {
        folder,
        other_folder,
        one,
        page,
        board,
        book,
        version,
        trashed_document,
        trashed_folder,
        image,
        file,
    };
    (store, things)
}

fn note<'a>(uid: &'a str, text: &'a str) -> NewBookNote<'a> {
    NewBookNote {
        uid,
        kind: "text",
        place: "{}",
        sort: 0.5,
        data: "{}",
        quote: "",
        text,
    }
}

type Call = fn(&mut Store, &Things) -> innerword_store::Result<()>;

/// Every public method of `Store` that writes, with a call of it that has something to
/// write.
fn cases() -> Vec<(&'static str, Call)> {
    vec![
        ("create_document", |s, _| {
            s.create_document(None, &content("New", "new words", "{}"))
                .map(drop)
        }),
        // The first table of a library takes its schema up a step in the same transaction.
        ("create_document", |s, _| {
            s.create_document(None, &content("New", "new words", A_TABLE))
                .map(drop)
        }),
        ("save_document", |s, t| {
            s.save_document(t.one, &content("One", "other words", "{}"))
                .map(drop)
        }),
        ("rename_document", |s, t| s.rename_document(t.one, "Uno")),
        ("save_view_state", |s, t| s.save_view_state(t.one, "{}")),
        ("move_document", |s, t| {
            s.move_document(t.one, Some(t.other_folder))
        }),
        ("reorder_document", |s, t| s.reorder_document(t.one, 1)),
        ("duplicate_document", |s, t| {
            s.duplicate_document(t.one).map(drop)
        }),
        ("create_page", |s, _| {
            s.create_page(None, &page("Another page")).map(drop)
        }),
        ("save_page", |s, t| {
            s.save_page(t.page, &page("A page again")).map(drop)
        }),
        ("create_board", |s, _| {
            s.create_board(None, "Another", &board(SCENE)).map(drop)
        }),
        ("save_board", |s, t| {
            s.save_board(t.board, &board(OTHER_SCENE), None).map(drop)
        }),
        ("create_book", |s, _| {
            s.create_book(None, "Another", NO_FILES).map(drop)
        }),
        ("book_opened", |s, t| s.book_opened(t.book).map(drop)),
        ("set_book_place", |s, t| {
            let place = NewBookPlace {
                place: "{}",
                fraction: 0.5,
                label: "Page 2",
                by_reading: true,
            };
            s.set_book_place(t.book, &place).map(drop)
        }),
        ("set_book_finished", |s, t| {
            s.set_book_finished(t.book, true).map(drop)
        }),
        ("put_book_note", |s, t| {
            s.put_book_note(t.book, &note("b", "more words")).map(drop)
        }),
        ("delete_book_note", |s, t| {
            s.delete_book_note(t.book, "a").map(drop)
        }),
        ("create_folder", |s, _| s.create_folder(None, "C").map(drop)),
        ("rename_folder", |s, t| s.rename_folder(t.folder, "Drafts")),
        ("move_folder", |s, t| {
            s.move_folder(t.folder, Some(t.other_folder))
        }),
        ("duplicate_folder", |s, t| {
            s.duplicate_folder(t.folder).map(drop)
        }),
        ("reorder_folder", |s, t| s.reorder_folder(t.folder, 1)),
        ("put_image", |s, _| {
            s.put_image(&picture(b"another picture")).map(drop)
        }),
        ("touch_image", |s, t| s.touch_image(&t.image).map(drop)),
        ("put_file", |s, _| s.put_file(b"another file").map(drop)),
        ("touch_file", |s, t| s.touch_file(&t.file).map(drop)),
        ("rebuild_search_index", |s, _| s.rebuild_search_index()),
        ("set_setting", |s, _| s.set_setting("a.setting", &2)),
        ("remove_setting", |s, _| {
            s.remove_setting("a.setting").map(drop)
        }),
        ("create_snapshot", |s, t| s.create_snapshot(t.one).map(drop)),
        ("create_labeled_snapshot", |s, t| {
            s.create_labeled_snapshot(t.one, "Before another edit")
                .map(drop)
        }),
        ("label_snapshot", |s, t| {
            s.label_snapshot(t.version, "Another label")
        }),
        ("remove_stale_snapshot_labels", |s, _| {
            s.remove_stale_snapshot_labels().map(drop)
        }),
        ("delete_snapshot", |s, t| s.delete_snapshot(t.version)),
        ("prune_snapshots", |s, t| {
            let one_only = SnapshotPolicy {
                max_per_document: 1,
                ..SnapshotPolicy::default()
            };
            s.prune_snapshots(t.one, &one_only).map(drop)
        }),
        ("snapshot_if_stale", |s, t| {
            s.snapshot_if_stale(t.one, Duration::ZERO).map(drop)
        }),
        ("trash_document", |s, t| s.trash_document(t.one)),
        ("trash_folder", |s, t| s.trash_folder(t.folder)),
        ("restore_document", |s, t| {
            s.restore_document(t.trashed_document).map(drop)
        }),
        ("restore_folder", |s, t| {
            s.restore_folder(t.trashed_folder).map(drop)
        }),
        ("purge_document", |s, t| {
            s.purge_document(t.trashed_document)
        }),
        ("purge_folder", |s, t| s.purge_folder(t.trashed_folder)),
        ("empty_trash", |s, _| s.empty_trash().map(drop)),
    ]
}

/// The methods that take `&mut self` and write to no file.
const IN_MEMORY: [&str; 2] = ["set_clock", "set_snapshot_policy"];

/// Another writer: both files locked, each with a write of its own under way.
fn another_writer(dir: &Path) -> [Connection; 2] {
    let library = Connection::open(dir.join("library.db")).unwrap();
    library
        .execute_batch(
            "BEGIN IMMEDIATE;
             INSERT INTO settings (key, value, updated_at) VALUES ('the.other', '1', 1);",
        )
        .unwrap();
    let images = Connection::open(dir.join("images.db")).unwrap();
    images.execute_batch("BEGIN IMMEDIATE;").unwrap();
    [library, images]
}

#[test]
fn every_write_waits_for_another_writer() {
    let mut wrong = Vec::new();
    for (name, call) in cases() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, things) = library(dir.path());
        let writer = another_writer(dir.path());
        let done = Arc::new(AtomicBool::new(false));
        let (called, calling) = mpsc::channel();
        let other = thread::spawn({
            let done = done.clone();
            move || {
                calling.recv().unwrap();
                thread::sleep(HOLD);
                // Said before the lock goes: whoever gets it finds this set.
                done.store(true, Ordering::SeqCst);
                for connection in writer {
                    connection.execute_batch("COMMIT;").unwrap();
                }
            }
        });
        called.send(()).unwrap();
        let answer = call(&mut store, &things);
        let waited = done.load(Ordering::SeqCst);
        other.join().unwrap();
        match answer {
            Err(error) => wrong.push(format!("{name}: {error}")),
            // It came back before the lock was free: this call had nothing to write.
            Ok(()) if !waited => wrong.push(format!("{name}: the case writes nothing")),
            Ok(()) => {}
        }
        assert_eq!(
            store.setting::<i64>("the.other").unwrap(),
            Some(1),
            "{name}: the other write is kept"
        );
    }
    assert!(wrong.is_empty(), "beside another writer: {wrong:#?}");
}

/// The names of the public methods of `Store` that take `&mut self`, read from the sources.
fn writing_methods() -> BTreeSet<String> {
    let sources = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut names = BTreeSet::new();
    for entry in std::fs::read_dir(sources).unwrap() {
        let file = entry.unwrap().path();
        if file.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let mut in_store = false;
        let mut lines = text.lines().peekable();
        while let Some(line) = lines.next() {
            if line.starts_with("impl") {
                in_store = line.trim_end() == "impl Store {";
            }
            let Some(rest) = line.trim_start().strip_prefix("pub fn ") else {
                continue;
            };
            // The receiver is on this line, or alone on the next one.
            let next = lines.peek().map_or("", |next| next.trim_start());
            let takes = rest.contains("(&mut self") || next.starts_with("&mut self");
            if in_store && takes {
                let name = rest
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next();
                names.insert(name.unwrap().to_owned());
            }
        }
    }
    names
}

#[test]
fn the_table_has_every_writing_method() {
    let mut listed: BTreeSet<String> = cases().iter().map(|(name, _)| name.to_string()).collect();
    listed.extend(IN_MEMORY.map(str::to_owned));
    assert_eq!(listed, writing_methods());
}
