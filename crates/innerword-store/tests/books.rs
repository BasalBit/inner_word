//! Books: the step of the schema, the place, the notes, what is searched, copies, the trash,
//! and the pieces of a file in `images.db` and its copy.

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::*;
use innerword_store::{
    BoardContent, BookNoteCounts, BookReading, Clock, DocumentId, DocumentKind, FileId,
    IMAGE_RETENTION_MS, ImageFile, NewBookNote, NewBookPlace, OPEN_SCHEMA_VERSION, OpenOptions,
    PageContent, Store, StoreError, back_up_all_images, backups_dir, collect_unused_images,
    images_backup_path, images_moved_aside, images_path, mark_unused_images, testing,
};
use rusqlite::Connection;

const SHA: &str = "ab00000000000000000000000000000000000000000000000000000000000000";

/// A manifest as `innerword_book` writes it, of these pieces.
fn manifest(sha256: &str, pieces: &[FileId]) -> String {
    let parts: Vec<String> = pieces
        .iter()
        .map(|id| format!(r#"{{"file":"{id}","len":3}}"#))
        .collect();
    format!(
        r#"{{"format":"innerword-book","version":1,"kind":"pdf","name":"a.pdf","len":9,"sha256":"{sha256}","part":3,"parts":[{}],"title":"A","authors":["Lewis Carroll","Another Author"]}}"#,
        parts.join(",")
    )
}

fn book(store: &mut Store, title: &str) -> DocumentId {
    store
        .create_book(None, title, &manifest(SHA, &[]))
        .unwrap()
        .id
}

/// The nth uid.
fn uid(n: u8) -> String {
    format!("{n:032x}")
}

fn note<'a>(
    uid: &'a str,
    kind: &'a str,
    sort: f64,
    quote: &'a str,
    text: &'a str,
) -> NewBookNote<'a> {
    NewBookNote {
        uid,
        kind,
        place: r#"{"page":3,"y":0.5,"fraction":0.25}"#,
        sort,
        data: r#"{"color":"red"}"#,
        quote,
        text,
    }
}

fn place(json: &str, fraction: f64, by_reading: bool) -> NewBookPlace<'_> {
    NewBookPlace {
        place: json,
        fraction,
        label: "Page 4",
        by_reading,
    }
}

fn version_of(database: &Path) -> i64 {
    Connection::open(database)
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

fn on_disk(dir: &Path, clock: &Clock) -> Store {
    Store::open_with(
        dir.join("library.db"),
        OpenOptions {
            clock: clock.clone(),
            daily_backup: false,
            ..OpenOptions::default()
        },
    )
    .unwrap()
}

#[test]
fn only_the_first_book_takes_a_library_to_schema_7() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("library.db");
    let mut store = Store::open(&database).unwrap();
    assert!(store.books().unwrap().is_empty());
    assert!(store.book_read_last().unwrap().is_none());
    assert!(store.book_by_sha256(SHA).unwrap().is_none());
    let text = doc(&mut store, None, "A text", "words").id;
    // What asks a text for its place finds that it is no book, and no table that is missing.
    assert!(matches!(
        store.book_reading(text),
        Err(StoreError::WrongKind { .. })
    ));
    store.duplicate_document(text).unwrap();
    let folder = store.create_folder(None, "F").unwrap().id;
    store.duplicate_folder(folder).unwrap();
    assert_eq!(version_of(&database), OPEN_SCHEMA_VERSION);

    // A book that is refused leaves the library where it was, whatever refuses it.
    let gone = FileId::of(b"never stored");
    let refused = store.create_book(None, "A", &manifest(SHA, &[gone]));
    match refused {
        Err(StoreError::FilesMissing { ids }) => assert_eq!(ids, [gone]),
        other => panic!("expected FilesMissing, got {other:?}"),
    }
    let nowhere = Some(innerword_store::FolderId(99));
    assert!(matches!(
        store.create_book(nowhere, "A", &manifest(SHA, &[])),
        Err(StoreError::NotFound { .. })
    ));
    assert_eq!(version_of(&database), OPEN_SCHEMA_VERSION);

    let made = store.create_book(Some(folder), "A book", &manifest(SHA, &[]));
    let made = made.unwrap();
    assert_eq!(version_of(&database), 7);
    assert_eq!(made.kind, DocumentKind::Book);
    assert_eq!(
        (made.title.as_str(), made.folder_id),
        ("A book", Some(folder))
    );
    drop(store);
    let store = Store::open(&database).unwrap();
    assert_eq!(store.document(made.id).unwrap().content, manifest(SHA, &[]));
    assert_eq!(store.books().unwrap().len(), 1);
}

#[test]
fn nothing_is_saved_over_a_book_and_a_book_over_nothing() {
    let (mut store, _) = store();
    let book = book(&mut store, "A book");
    let page = PageContent {
        manifest: "{}",
        title: "",
        plain_text: "",
        word_count: 0,
        char_count: 0,
        source_url: None,
    };
    let board = BoardContent {
        scene: "{}",
        files: &[],
        plain_text: "",
        word_count: 0,
        char_count: 0,
    };
    let refused = [
        store
            .save_document(book, &content("x", "x", "{}"))
            .map(drop),
        store.save_page(book, &page).map(drop),
        store.save_board(book, &board, None).map(drop),
    ];
    for refused in refused {
        match refused {
            Err(StoreError::WrongKind { kind, .. }) => assert_eq!(kind, DocumentKind::Book),
            other => panic!("expected WrongKind, got {other:?}"),
        }
    }
    assert_eq!(store.document(book).unwrap().content, manifest(SHA, &[]));

    let text = doc(&mut store, None, "A text", "words").id;
    let uid = uid(1);
    let refused = [
        store
            .set_book_place(text, &place("{}", 0.5, true))
            .map(drop),
        store.book_opened(text).map(drop),
        store.set_book_finished(text, true).map(drop),
        store
            .put_book_note(text, &note(&uid, "text", 0.5, "", "x"))
            .map(drop),
        store.delete_book_note(text, &uid).map(drop),
        store.book_notes(text).map(drop),
    ];
    for refused in refused {
        let said = refused.unwrap_err().to_string();
        assert!(said.ends_with("is a document, not a book"), "{said}");
    }
    assert!(matches!(
        store.book_opened(DocumentId(999)),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn the_furthest_place_follows_reading_and_never_a_jump() {
    let (mut store, clock) = store();
    let book = book(&mut store, "A book");
    assert_eq!(store.book_reading(book).unwrap(), None);
    let opened = store.book_opened(book).unwrap();
    assert_eq!(
        opened,
        BookReading {
            place: r#"{"fraction":0.0}"#.into(),
            fraction: 0.0,
            furthest: 0.0,
            furthest_place: r#"{"fraction":0.0}"#.into(),
            label: String::new(),
            finished_at: None,
            opened_at: START,
            updated_at: START,
        }
    );
    clock.advance_ms(MINUTE);
    let read = store.set_book_place(book, &place("a", 0.4, true)).unwrap();
    assert_eq!((read.fraction, read.furthest), (0.4, 0.4));
    assert_eq!((read.opened_at, read.updated_at), (START, START + MINUTE));
    // A jump to the end and one back.
    let jumped = store
        .set_book_place(book, &place("b", 0.99, false))
        .unwrap();
    assert_eq!((jumped.place.as_str(), jumped.fraction), ("b", 0.99));
    assert_eq!(
        (jumped.furthest_place.as_str(), jumped.furthest),
        ("a", 0.4)
    );
    // Reading on an earlier page again.
    let again = store.set_book_place(book, &place("c", 0.1, true)).unwrap();
    assert_eq!((again.furthest_place.as_str(), again.furthest), ("a", 0.4));
    let on = store.set_book_place(book, &place("d", 0.41, true)).unwrap();
    assert_eq!((on.furthest_place.as_str(), on.furthest), ("d", 0.41));
    assert_eq!(store.book_reading(book).unwrap(), Some(on));
}

#[test]
fn a_fraction_that_is_none_is_kept_as_one() {
    let (mut store, _) = store();
    let book = book(&mut store, "A book");
    for (given, kept) in [
        (f64::NAN, 0.0),
        (7.0, 1.0),
        (-1.0, 0.0),
        (f64::INFINITY, 0.0),
    ] {
        let read = store
            .set_book_place(book, &place("{}", given, false))
            .unwrap();
        assert_eq!((read.fraction, read.furthest), (kept, 0.0));
    }
    let uid = uid(1);
    let kept = store.put_book_note(book, &note(&uid, "text", f64::NAN, "", ""));
    assert_eq!(kept.unwrap().sort, 0.0);
}

#[test]
fn a_book_is_finished_and_not_finished_and_keeps_its_place() {
    let (mut store, clock) = store();
    let book = book(&mut store, "A book");
    store.set_book_place(book, &place("a", 0.9, true)).unwrap();
    clock.advance_ms(DAY);
    let done = store.set_book_finished(book, true).unwrap();
    assert_eq!((done.finished_at, done.fraction), (Some(START + DAY), 0.9));
    // Turning a page in a finished book does not begin it again.
    let turned = store.set_book_place(book, &place("a", 0.2, true)).unwrap();
    assert_eq!(turned.finished_at, Some(START + DAY));
    assert_eq!(
        store.set_book_finished(book, false).unwrap().finished_at,
        None
    );
}

/// The place is written all the time while somebody reads: the row of the book, what it is
/// sorted by and the search index stay as they are.
#[test]
fn a_new_place_touches_nothing_but_the_place() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Clock::manual(START);
    let mut store = on_disk(dir.path(), &clock);
    let book = book(&mut store, "A book");
    let watch = Connection::open(dir.path().join("library.db")).unwrap();
    let everything_else = || {
        let of = |sql: &str| -> String { watch.query_row(sql, [], |r| r.get(0)).unwrap() };
        (
            of("SELECT group_concat(updated_at || plain_text || position) FROM documents"),
            of("SELECT group_concat(hex(block)) FROM documents_fts_data"),
        )
    };
    let before = everything_else();
    clock.advance_ms(DAY);
    store.book_opened(book).unwrap();
    store.set_book_place(book, &place("a", 0.5, true)).unwrap();
    store.set_book_finished(book, true).unwrap();
    // A pencil stroke has no words: it moves the book in the list, and nothing is indexed.
    assert!(everything_else() == before);
    let uid = uid(1);
    store
        .put_book_note(book, &note(&uid, "ink", 0.1, "", ""))
        .unwrap();
    assert!(everything_else().1 == before.1);
    assert_eq!(store.document_meta(book).unwrap().updated_at, START + DAY);
}

#[test]
fn notes_stand_in_the_order_of_the_book_and_keep_when_they_were_made() {
    let (mut store, clock) = store();
    let book = book(&mut store, "A book");
    let uids: Vec<String> = (0..4).map(uid).collect();
    store
        .put_book_note(book, &note(&uids[0], "text", 0.9, "", "last"))
        .unwrap();
    store
        .put_book_note(book, &note(&uids[1], "bookmark", 0.1, "", ""))
        .unwrap();
    store
        .put_book_note(book, &note(&uids[2], "highlight", 0.5, "words", ""))
        .unwrap();
    store
        .put_book_note(book, &note(&uids[3], "ink", 0.5, "", ""))
        .unwrap();
    let order = |store: &Store| -> Vec<String> {
        let notes = store.book_notes(book).unwrap();
        notes.into_iter().map(|note| note.uid).collect()
    };
    assert_eq!(order(&store), [&uids[1][..], &uids[2], &uids[3], &uids[0]]);
    assert_eq!(
        store.books().unwrap()[0].counts,
        BookNoteCounts {
            notes: 2,
            strokes: 1,
            bookmarks: 1
        }
    );

    clock.advance_ms(MINUTE);
    let same = store.put_book_note(book, &note(&uids[0], "text", 0.9, "", "last"));
    assert_eq!(same.unwrap().updated_at, START);
    assert_eq!(store.document_meta(book).unwrap().updated_at, START);
    let moved = store
        .put_book_note(book, &note(&uids[0], "text", 0.2, "", "now second"))
        .unwrap();
    assert_eq!(
        (moved.created_at, moved.updated_at),
        (START, START + MINUTE)
    );
    assert_eq!(order(&store), [&uids[1][..], &uids[0], &uids[2], &uids[3]]);
    assert_eq!(
        store.document_meta(book).unwrap().updated_at,
        START + MINUTE
    );

    assert!(store.delete_book_note(book, &uids[2]).unwrap());
    assert!(!store.delete_book_note(book, &uids[2]).unwrap());
    // An undo brings the same note back.
    store
        .put_book_note(book, &note(&uids[2], "highlight", 0.5, "words", ""))
        .unwrap();
    assert_eq!(store.book_notes(book).unwrap().len(), 4);
}

#[test]
fn a_note_of_another_book_is_left_alone() {
    let (mut store, _) = store();
    let one = book(&mut store, "One");
    let two = book(&mut store, "Two");
    let uid = uid(1);
    store
        .put_book_note(one, &note(&uid, "text", 0.5, "", "mine"))
        .unwrap();
    assert!(matches!(
        store.put_book_note(two, &note(&uid, "text", 0.5, "", "yours")),
        Err(StoreError::NoteOfAnotherBook { .. })
    ));
    assert!(!store.delete_book_note(two, &uid).unwrap());
    assert_eq!(store.book_notes(one).unwrap()[0].text, "mine");
    assert!(store.book_notes(two).unwrap().is_empty());
}

#[test]
fn a_book_is_found_by_its_title_its_authors_and_what_was_written_on_it() {
    let (mut store, _) = store();
    let book = book(&mut store, "Wonderland");
    let uid = uid(1);
    store
        .put_book_note(
            book,
            &note(&uid, "highlight", 0.5, "curiouser", "remember this"),
        )
        .unwrap();
    let found = |store: &Store, words: &str| {
        let hits = store.search(words, 10).unwrap();
        hits.iter().any(|hit| hit.document_id == book)
    };
    for words in ["wonderland", "carroll", "curiouser", "remember"] {
        assert!(found(&store, words), "{words}");
    }
    store
        .put_book_note(
            book,
            &note(&uid, "highlight", 0.5, "curiouser", "forget it"),
        )
        .unwrap();
    assert!(!found(&store, "remember") && found(&store, "forget"));
    store.delete_book_note(book, &uid).unwrap();
    assert!(!found(&store, "curiouser") && found(&store, "carroll"));
}

#[test]
fn a_copy_of_a_book_has_the_place_and_notes_of_its_own() {
    let (mut store, clock) = store();
    let folder = store.create_folder(None, "Shelf").unwrap().id;
    let book = store
        .create_book(Some(folder), "A book", &manifest(SHA, &[]))
        .unwrap()
        .id;
    doc(&mut store, Some(folder), "A text", "words");
    store.set_book_place(book, &place("a", 0.4, true)).unwrap();
    let uid = uid(1);
    store
        .put_book_note(book, &note(&uid, "text", 0.5, "", "a thought"))
        .unwrap();
    clock.advance_ms(DAY);

    let beside = store.duplicate_document(book).unwrap();
    let shelf = store.duplicate_folder(folder).unwrap();
    let inside = store.documents_in_folder(Some(shelf.id)).unwrap();
    let titles: Vec<&str> = inside.iter().map(|meta| meta.title.as_str()).collect();
    assert_eq!(titles, ["A book", "A book copy", "A text"]);
    for copy in [&beside, &inside[0], &inside[1]] {
        assert_eq!(copy.kind, DocumentKind::Book);
        assert_eq!(
            store.book_reading(copy.id).unwrap(),
            store.book_reading(book).unwrap()
        );
        let notes = store.book_notes(copy.id).unwrap();
        assert_eq!((notes.len(), notes[0].text.as_str()), (1, "a thought"));
        assert_ne!(notes[0].uid, uid);
        assert_eq!(notes[0].uid.len(), 32);
        assert!(
            notes[0]
                .uid
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        );
        store.delete_book_note(copy.id, &notes[0].uid).unwrap();
    }
    assert_eq!(store.book_notes(book).unwrap().len(), 1);
    // The copy was not the one that was read.
    assert_eq!(store.book_read_last().unwrap().unwrap().id, book);
}

#[test]
fn a_book_in_the_trash_keeps_everything_and_one_deleted_for_good_leaves_nothing() {
    let (mut store, _) = store();
    let one = book(&mut store, "One");
    let two = book(&mut store, "Two");
    let uids = [uid(1), uid(2)];
    for (book, uid) in [(one, &uids[0]), (two, &uids[1])] {
        store.set_book_place(book, &place("a", 0.4, true)).unwrap();
        store
            .put_book_note(book, &note(uid, "text", 0.5, "", "x"))
            .unwrap();
    }
    store.trash_document(one).unwrap();
    // The place that was on its way when the book went to the trash is not lost.
    store.set_book_place(one, &place("b", 0.5, true)).unwrap();
    assert_eq!(store.book_read_last().unwrap().unwrap().id, two);
    let listed = store.books().unwrap();
    assert_eq!(
        listed
            .iter()
            .filter(|book| book.meta.trashed_at.is_some())
            .count(),
        1
    );
    store.restore_document(one).unwrap();
    assert_eq!(store.book_reading(one).unwrap().unwrap().fraction, 0.5);
    assert_eq!(store.book_notes(one).unwrap().len(), 1);

    store.trash_document(one).unwrap();
    store.purge_document(one).unwrap();
    // Its uid is free again: nothing of it is left.
    store
        .put_book_note(two, &note(&uids[0], "text", 0.5, "", "x"))
        .unwrap();
    assert_eq!(store.books().unwrap().len(), 1);
}

#[test]
fn a_file_the_library_has_is_known_and_the_live_book_comes_first() {
    let (mut store, clock) = store();
    let other = SHA.replace("ab", "cd");
    let one = book(&mut store, "One");
    let two = store
        .create_book(None, "Two", &manifest(&other, &[]))
        .unwrap()
        .id;
    let found = |store: &Store, sha: &str| store.book_by_sha256(sha).unwrap().map(|b| b.id);
    assert_eq!(found(&store, SHA), Some(one));
    assert_eq!(found(&store, &other.to_uppercase()), Some(two));
    assert_eq!(found(&store, &SHA.replace("ab", "ee")), None);
    assert_eq!(found(&store, "\" OR 1"), None);
    clock.advance_ms(DAY);
    store.trash_document(one).unwrap();
    assert_eq!(found(&store, SHA), Some(one));
    clock.advance_ms(DAY);
    let again = book(&mut store, "One again");
    store.trash_document(again).unwrap();
    store.restore_document(one).unwrap();
    assert_eq!(found(&store, SHA), Some(one));
}

#[test]
fn the_book_read_last_is_the_one_opened_or_read_in_last() {
    let (mut store, clock) = store();
    let one = book(&mut store, "One");
    let two = book(&mut store, "Two");
    assert!(store.book_read_last().unwrap().is_none());
    store.book_opened(one).unwrap();
    clock.advance_ms(MINUTE);
    store.book_opened(two).unwrap();
    assert_eq!(store.book_read_last().unwrap().unwrap().id, two);
    clock.advance_ms(MINUTE);
    store.set_book_place(one, &place("a", 0.4, true)).unwrap();
    assert_eq!(store.book_read_last().unwrap().unwrap().id, one);
    // Finishing a book is not reading in it.
    clock.advance_ms(MINUTE);
    store.set_book_finished(two, true).unwrap();
    assert_eq!(store.book_read_last().unwrap().unwrap().id, one);
}

#[test]
fn a_version_of_a_book_is_taken_and_never_saved_back_over_it() {
    let (mut store, _) = store();
    let book = book(&mut store, "A book");
    let version = store.create_snapshot(book).unwrap();
    assert_eq!(
        store.snapshot(version.id).unwrap().content,
        manifest(SHA, &[])
    );
}

/// The pieces of a book through everything that keeps or takes bytes: the check when it is
/// made, a run of the collector while it is there, the copy among the backups, a lost
/// `images.db`, and the collector 31 days after it was deleted for good.
#[test]
fn the_pieces_of_a_book_live_as_long_as_the_book_does() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("library.db");
    let clock = Clock::manual(START);
    let mut store = on_disk(dir.path(), &clock);
    let pieces = [b"one".as_slice(), b"two", b"end"];
    // Stored as the import stores them: on another connection, before the row.
    let ids: Vec<FileId> = {
        let mut file = ImageFile::beside(&database);
        let put = |piece: &&[u8]| file.put_file(piece).unwrap().id;
        pieces.iter().map(put).collect()
    };
    // A run of the collector in the middle of the import stamps them; the row clears that.
    let run = mark_unused_images(&database, START).unwrap();
    assert_eq!(run.files_newly_unreferenced, 3);
    let book = store
        .create_book(None, "A", &manifest(SHA, &ids))
        .unwrap()
        .id;
    let copy = store.duplicate_document(book).unwrap().id;

    let later = START + 40 * DAY;
    let run = collect_unused_images(&database, later, IMAGE_RETENTION_MS).unwrap();
    assert_eq!(
        (run.files, run.files_referenced, run.files_deleted),
        (3, 3, 0)
    );
    assert_eq!(run.copy_failed, None);
    drop(store);
    std::fs::remove_file(images_path(&database)).unwrap();
    let mut store = on_disk(dir.path(), &clock);
    for (id, piece) in ids.iter().zip(pieces) {
        assert_eq!(store.file_bytes(id).unwrap().as_deref(), Some(piece));
    }

    // One of the two goes: the other still names every piece.
    store.trash_document(book).unwrap();
    store.purge_document(book).unwrap();
    let run = collect_unused_images(&database, later, IMAGE_RETENTION_MS).unwrap();
    assert_eq!((run.files_referenced, run.files_newly_unreferenced), (3, 0));
    store.trash_document(copy).unwrap();
    let run = collect_unused_images(&database, later, IMAGE_RETENTION_MS).unwrap();
    assert_eq!(run.files_referenced, 3);
    store.purge_document(copy).unwrap();
    let run = collect_unused_images(&database, later, IMAGE_RETENTION_MS).unwrap();
    assert_eq!((run.files_newly_unreferenced, run.files_deleted), (3, 0));
    let run = collect_unused_images(&database, later + 31 * DAY, IMAGE_RETENTION_MS).unwrap();
    assert_eq!((run.files_deleted, run.file_bytes_freed), (3, 9));
    assert_eq!(store.file_count().unwrap(), 0);
    let in_copy: i64 = Connection::open(images_backup_path(&database))
        .unwrap()
        .query_row("SELECT count(*) FROM files", [], |r| r.get(0))
        .unwrap();
    assert_eq!(in_copy, 0);
    assert!(backups_dir(&database).exists());
}

/// The pieces a book is kept in are longer than most pictures, and the first copy of them is made long after they
/// came. A disk that gives nothing for a moment takes none of them away, wherever it happens: while the book is read,
/// while the copy is made, while the collector looks, while another book comes in.
#[test]
fn a_disk_that_gives_nothing_for_a_moment_costs_no_piece_of_a_book() {
    let piece = |n: usize| -> Vec<u8> {
        (0..90_000)
            .map(|i| ((i / 7) ^ (i % 251) ^ n) as u8)
            .collect()
    };
    let pieces: Vec<Vec<u8>> = (0..3).map(piece).collect();
    // For good, once, and for a little while.
    let moments = [1 << 30, 1, 12].map(|many| (0..120).step_by(3).map(move |after| (after, many)));
    for (after, many) in moments.into_iter().flatten() {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("library.db");
        let clock = Clock::manual(START);
        let mut store = on_disk(dir.path(), &clock);
        let ids: Vec<FileId> = (pieces.iter())
            .map(|piece| store.put_file(piece).unwrap().id)
            .collect();
        store.create_book(None, "A", &manifest(SHA, &ids)).unwrap();
        store.close().unwrap();

        let mut store = on_disk(dir.path(), &clock);
        let fails = || testing::disk_fails(Some(testing::Fails { after, many }));
        fails();
        for (id, piece) in ids.iter().zip(&pieces) {
            if let Ok(read) = store.file_bytes(id) {
                assert!(read.as_ref() == Some(piece), "after {after}, {many}");
            }
        }
        fails();
        // Nobody says that a book names what the library does not have.
        let copy = store.create_book(None, "B", &manifest(SHA, &ids));
        if let Err(StoreError::FilesMissing { .. }) = &copy {
            panic!("after {after}, {many}: {copy:?}");
        }
        fails();
        let _ = store.put_file(&piece(7));
        fails();
        let _ = back_up_all_images(&database);
        fails();
        let _ = collect_unused_images(&database, START + 40 * DAY, IMAGE_RETENTION_MS);
        testing::disk_fails(None);

        let aside = images_moved_aside(&database);
        assert!(aside.is_empty(), "after {after}, {many}: {aside:?}");
        for (id, piece) in ids.iter().zip(&pieces) {
            let read = store.file_bytes(id).unwrap();
            assert!(read.as_ref() == Some(piece), "after {after}, {many}");
        }
        store.close().unwrap();
        let run = collect_unused_images(&database, START + 41 * DAY, IMAGE_RETENTION_MS).unwrap();
        assert_eq!(
            (run.files_referenced, run.files_deleted),
            (3, 0),
            "after {after}, {many}"
        );
        assert_eq!(run.copy_failed, None);
        std::fs::remove_file(images_path(&database)).unwrap();
        let store = on_disk(dir.path(), &clock);
        for (id, piece) in ids.iter().zip(&pieces) {
            assert!(store.file_bytes(id).unwrap().as_ref() == Some(piece));
        }
    }
}

/// `megabytes` of a book in pieces of 8 MB, no two alike.
fn store_pieces(database: &Path, megabytes: usize) -> Vec<FileId> {
    let mut file = ImageFile::beside(database);
    let mut piece = vec![0u8; 8 * 1024 * 1024];
    (0..megabytes.div_ceil(8))
        .map(|n| {
            for (at, chunk) in piece.chunks_mut(4096).enumerate() {
                chunk[..8].copy_from_slice(&((n * 10_000 + at) as u64).to_le_bytes());
            }
            file.put_file(&piece).unwrap().id
        })
        .collect()
}

/// While `work` goes on in a thread of its own, this one saves a text and stores a small
/// picture file over and over; the longest wait of each.
fn waits_beside(database: &Path, work: impl FnOnce() + Send) -> (Duration, Duration) {
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        /// Says that the work is over also when it panics, or this would wait for ever.
        struct Over<'a>(&'a AtomicBool);
        impl Drop for Over<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        scope.spawn(|| {
            let _over = Over(&done);
            work();
        });
        // Without a daily backup: one that is kept keeps the pieces it could name.
        let mut store = on_disk(database.parent().unwrap(), &Clock::system());
        let text = doc(&mut store, None, "A text", "words").id;
        let (mut save, mut put) = (Duration::ZERO, Duration::ZERO);
        let mut n = 0u32;
        while !done.load(Ordering::SeqCst) {
            n += 1;
            let words = format!("words {n}");
            let begun = Instant::now();
            store
                .save_document(text, &content("A text", &words, "{}"))
                .unwrap();
            save = save.max(begun.elapsed());
            let begun = Instant::now();
            store.put_file(words.as_bytes()).unwrap();
            put = put.max(begun.elapsed());
            std::thread::sleep(Duration::from_millis(5));
        }
        (save, put)
    })
}

/// The import of a book, the look of the collector, its deletion and the copy: none of them
/// holds a lock for longer than a slice of the work takes. The bounds are far above what a
/// slice takes and far below what the whole would.
#[test]
fn a_save_and_a_picture_beside_an_import_and_a_collection_do_not_wait_for_the_whole_book() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("library.db");
    let (save, put) = waits_beside(&database, || {
        store_pieces(&database, 64);
        mark_unused_images(&database, 1).unwrap();
        collect_unused_images(&database, 40 * DAY, IMAGE_RETENTION_MS).unwrap();
    });
    assert!(save < Duration::from_secs(2), "a save waited {save:?}");
    assert!(put < Duration::from_secs(4), "a picture waited {put:?}");
}

/// What a large book costs, in release: `INNER_WORD_BOOK_MB=1024 cargo test --release -p
/// innerword-store --test books -- --ignored --nocapture costs`.
#[test]
#[ignore = "a measurement; needs three times the size of the book on the disk"]
fn costs() {
    let megabytes = std::env::var("INNER_WORD_BOOK_MB")
        .ok()
        .and_then(|mb| mb.parse().ok())
        .unwrap_or(256);
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("library.db");
    let say = |what: &str, work: &mut (dyn FnMut() + Send)| {
        let begun = Instant::now();
        let (save, put) = waits_beside(&database, &mut *work);
        println!(
            "{what}: {:.2} s; beside it a save took {:.0} ms at most, a small file {:.0} ms",
            begun.elapsed().as_secs_f64(),
            save.as_secs_f64() * 1e3,
            put.as_secs_f64() * 1e3
        );
    };
    let mut ids = Vec::new();
    say("import", &mut || ids = store_pieces(&database, megabytes));
    let mut store = on_disk(dir.path(), &Clock::system());
    let begun = Instant::now();
    let book = store
        .create_book(None, "A", &manifest(SHA, &ids))
        .unwrap()
        .id;
    println!("the row: {:.1} ms", begun.elapsed().as_secs_f64() * 1e3);
    let now = Clock::system().now_ms();
    say("look and first copy", &mut || {
        mark_unused_images(&database, now).unwrap();
    });
    let begun = Instant::now();
    for n in 0..200 {
        let fraction = f64::from(n) / 200.0;
        store
            .set_book_place(book, &place("{}", fraction, true))
            .unwrap();
    }
    println!(
        "a place: {:.2} ms",
        begun.elapsed().as_secs_f64() * 1e3 / 200.0
    );
    let begun = Instant::now();
    for n in 0..200 {
        let uid = uid(n);
        store
            .put_book_note(book, &note(&uid, "highlight", 0.1, "some words", ""))
            .unwrap();
    }
    println!(
        "a note: {:.2} ms",
        begun.elapsed().as_secs_f64() * 1e3 / 200.0
    );
    let begun = Instant::now();
    store.file_bytes(&ids[0]).unwrap().unwrap();
    println!(
        "a piece read: {:.1} ms",
        begun.elapsed().as_secs_f64() * 1e3
    );
    store.trash_document(book).unwrap();
    store.purge_document(book).unwrap();
    drop(store);
    say("the stamps of a deleted book", &mut || {
        mark_unused_images(&database, now + 1).unwrap();
    });
    say("its collection", &mut || {
        let run = collect_unused_images(&database, now + 40 * DAY, IMAGE_RETENTION_MS).unwrap();
        assert!(run.files_deleted >= ids.len() as u64);
    });
    let left = std::fs::metadata(images_path(&database)).unwrap().len();
    println!("images.db afterwards: {:.1} MB", left as f64 / 1e6);
}
