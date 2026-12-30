//! The pieces of a book whose import came to nothing: they go again at once, and nothing goes
//! that something names.

use innerword_store::{
    Clock, FileId, IMAGE_RETENTION_MS, NewBookFile, PageContent, Store, back_up_all_images,
    collect_unused_images, free_space, images_backup_path, images_path,
};
use rusqlite::Connection;

/// A piece of a book, 1 MB.
fn piece(seed: u8) -> Vec<u8> {
    vec![seed; 1024 * 1024]
}

fn manifest(pieces: &[FileId]) -> String {
    let parts: Vec<String> = pieces
        .iter()
        .map(|id| format!(r#"{{"file":"{id}","len":1048576}}"#))
        .collect();
    format!(
        r#"{{"format":"innerword-book","version":1,"kind":"pdf","parts":[{}]}}"#,
        parts.join(",")
    )
}

fn stored(path: &std::path::Path) -> Vec<String> {
    let images = Connection::open(images_path(path)).unwrap();
    let mut stmt = images.prepare("SELECT id FROM files ORDER BY id").unwrap();
    let ids = stmt.query_map([], |row| row.get(0)).unwrap();
    ids.map(Result::unwrap).collect()
}

fn size_on_disk(path: &std::path::Path) -> u64 {
    let images = images_path(path);
    let of = |path: &std::path::Path| std::fs::metadata(path).map_or(0, |meta| meta.len());
    of(&images) + of(&images.with_file_name("images.db-wal"))
}

#[test]
fn the_pieces_of_a_book_that_was_not_added_go_and_give_the_disk_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let mut store = Store::open(&path).unwrap();
    let kept = store.put_file(&piece(1)).unwrap().id;
    let kept_too = store.put_file(&piece(2)).unwrap().id;
    let book = store
        .create_book(None, "Kept", &manifest(&[kept, kept_too]))
        .unwrap()
        .id;
    let before = size_on_disk(&path);

    let mut reading = NewBookFile::beside(&path);
    let mut pieces = vec![reading.put(&piece(1)).unwrap().id];
    pieces.extend((10..30).map(|seed| reading.put(&piece(seed)).unwrap().id));
    assert!(size_on_disk(&path) > before + 20 * 1024 * 1024);
    drop(reading);
    assert!(
        size_on_disk(&path) <= before,
        "{} bytes before, {} after",
        before,
        size_on_disk(&path)
    );
    assert_eq!(stored(&path).len(), 2);
    assert_eq!(store.file_bytes(&kept).unwrap(), Some(piece(1)));
    assert_eq!(store.book_notes(book).unwrap(), []);

    // Read to its end the next time.
    let mut reading = NewBookFile::beside(&path);
    for seed in 10..14 {
        reading.put(&piece(seed)).unwrap();
    }
    store
        .create_book(None, "Again", &manifest(&pieces[1..5]))
        .unwrap();
    reading.keep();
    assert_eq!(stored(&path).len(), 6);
}

#[test]
fn a_file_that_is_added_again_while_its_first_import_is_given_up_keeps_its_pieces() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let mut store = Store::open(&path).unwrap();
    let mut first = NewBookFile::beside(&path);
    let mut second = NewBookFile::beside(&path);
    let one = first.put(&piece(1)).unwrap().id;
    second.put(&piece(1)).unwrap();
    let two = first.put(&piece(2)).unwrap().id;
    drop(first);
    assert_eq!(stored(&path), [one.to_hex()], "the second one has it");
    assert_eq!(second.put(&piece(2)).unwrap().id, two);
    store
        .create_book(None, "Second", &manifest(&[one, two]))
        .unwrap();
    second.keep();
    assert_eq!(stored(&path).len(), 2);

    // Neither comes about: the pieces go with the last of them.
    let mut first = NewBookFile::beside(&path);
    let mut second = NewBookFile::beside(&path);
    first.put(&piece(3)).unwrap();
    second.put(&piece(3)).unwrap();
    drop(first);
    drop(second);
    assert_eq!(stored(&path).len(), 2);
}

#[test]
fn a_piece_that_something_names_stays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let mut store = Store::open(&path).unwrap();
    let mut reading = NewBookFile::beside(&path);
    let ids: Vec<FileId> = (0..4)
        .map(|seed| reading.put(&piece(seed)).unwrap().id)
        .collect();
    let [in_a_book, in_a_page, in_a_version, in_nothing] = ids[..] else {
        unreachable!()
    };
    store
        .create_book(None, "A book", &manifest(&[in_a_book]))
        .unwrap();
    let page = |id: FileId| format!(r#"{{"files":[{{"path":"index.html","file":"{id}"}}]}}"#);
    fn content(manifest: &str) -> PageContent<'_> {
        PageContent {
            title: "A page",
            manifest,
            plain_text: "",
            word_count: 0,
            char_count: 0,
            source_url: None,
        }
    }
    let id = store
        .create_page(None, &content(&page(in_a_version)))
        .unwrap()
        .id;
    store.create_snapshot(id).unwrap();
    store.save_page(id, &content(&page(in_a_page))).unwrap();

    drop(reading);
    let left = stored(&path);
    assert_eq!(left.len(), 3);
    assert!(!left.contains(&in_nothing.to_hex()));
}

#[test]
fn nothing_goes_while_another_program_writes_and_no_file_is_made_for_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let mut store = Store::open(&path).unwrap();
    drop(NewBookFile::beside(&path));
    assert!(!images_path(&path).exists());

    let mut reading = NewBookFile::beside(&path);
    let id = reading.put(&piece(1)).unwrap().id;
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    drop(reading);
    assert_eq!(stored(&path), [id.to_hex()], "the collector has it");
    let refused = store.create_folder(None, "A folder").unwrap_err();
    assert!(refused.is_busy() && !refused.is_disk_full(), "{refused}");
}

#[test]
fn a_piece_the_copy_among_the_backups_got_meanwhile_goes_there_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let _store = Store::open(&path).unwrap();
    let mut reading = NewBookFile::beside(&path);
    reading.put(&piece(1)).unwrap();
    back_up_all_images(&path).unwrap();
    drop(reading);
    assert!(stored(&path).is_empty());
    let copy = Connection::open(images_backup_path(&path)).unwrap();
    let count = || -> i64 {
        copy.query_row("SELECT count(*) FROM files", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(count(), 1);
    collect_unused_images(&path, Clock::system().now_ms(), IMAGE_RETENTION_MS).unwrap();
    assert_eq!(count(), 0);
}

#[test]
fn the_disk_says_how_much_it_has_left() {
    let dir = tempfile::tempdir().unwrap();
    assert!(free_space(dir.path()).unwrap() > 1024 * 1024);
    assert_eq!(free_space(&dir.path().join("not there")), None);
}
