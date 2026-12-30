//! Books: what an agent is told of one, what is done to a book as to any item, its export,
//! and that nothing an agent does changes where the reader is or what they wrote.

use innerword_agent::{
    AddCommentRequest, AddImageRequest, AddToBoardRequest, BookKind, BooksRequest, DocumentKind,
    DuplicateDocumentRequest, EditRequest, ErrorKind, ExportFormat, ExportRequest, FindRequest,
    InfoRequest, InsertRequest, ListCommentsRequest, MoveDocumentRequest, ReadRequest,
    RecentRequest, RenameDocumentRequest, ReplaceDocumentRequest, ReplaceSectionRequest,
    RestoreDocumentRequest, SearchRequest, Target, TextFormat, TrashDocumentRequest, TreeRequest,
};
use innerword_book::{Manifest, Pieces, limits::PART_BYTES, sniff};
use innerword_store::{DocumentId, NewBookNote, NewBookPlace, OpenOptions, Store};

use super::{Fixture, claude, fixture, skeletons};

/// A book as an FB2 file, with words of its own that no agent is to be given.
const ALICE: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\"><description><title-info>\
<author><first-name>Lewis</first-name><last-name>Carroll</last-name></author>\
<book-title>Alice in Wonderland</book-title><lang>en</lang></title-info></description>\
<body><section><p>Down the Rabbit-Hole, she fell.</p></section></body></FictionBook>\n";

/// The library as the app has it, for what only the app does to a book.
fn app_store(fx: &Fixture) -> Store {
    let options = OpenOptions {
        clock: fx.clock.clone(),
        daily_backup: false,
        ..OpenOptions::default()
    };
    Store::open_with(fx.library.database_path(), options).expect("the library opens")
}

/// Adds a file as a book, as the app adds it.
fn add(fx: &Fixture, name: &str, bytes: &[u8]) -> DocumentId {
    let mut store = app_store(fx);
    let sniffed = sniff(&mut std::io::Cursor::new(bytes)).expect("a book");
    let pieces = Pieces::read(bytes, |piece| store.put_file(piece.bytes).map(drop))
        .expect("the pieces are stored");
    let manifest = Manifest::new(name, sniffed, pieces);
    fx.clock.advance_ms(1000);
    store
        .create_book(None, &manifest.title, &manifest.to_json())
        .expect("the book is made")
        .id
}

/// A PDF of `len` bytes, as far as its first bytes tell.
fn pdf(len: usize) -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    bytes.extend((bytes.len()..len).map(|at| (at % 251) as u8));
    bytes
}

/// Reads in the book `id` and writes on it, as a reader does.
fn read_in(fx: &Fixture, id: DocumentId) {
    let mut store = app_store(fx);
    store.book_opened(id).unwrap();
    store
        .set_book_place(
            id,
            &NewBookPlace {
                place: r#"{"page":131,"y":0.25,"fraction":0.6}"#,
                fraction: 0.6,
                label: "132",
                by_reading: true,
            },
        )
        .unwrap();
    store
        .set_book_place(
            id,
            &NewBookPlace {
                place: r#"{"page":2,"y":0.0,"fraction":0.1}"#,
                fraction: 0.1,
                label: "3",
                by_reading: false,
            },
        )
        .unwrap();
    let notes = [
        (
            "b",
            "text",
            4,
            0.2,
            r#"{"color":"yellow"}"#,
            "the queen",
            "Who is *she*?",
        ),
        (
            "a",
            "highlight",
            1,
            0.05,
            r#"{"color":"red"}"#,
            "curiouser",
            "",
        ),
        ("c", "bookmark", 4, 0.2, "{}", "", ""),
        (
            "d",
            "ink",
            4,
            0.2,
            r#"{"color":"red","width":0.004,"points":[[0.1,0.1,0.5]]}"#,
            "",
            "",
        ),
    ];
    for (uid, kind, page, sort, data, quote, text) in notes {
        store
            .put_book_note(
                id,
                &NewBookNote {
                    uid: &uid.repeat(32),
                    kind,
                    place: &format!(r#"{{"page":{page},"y":0.5,"fraction":{sort}}}"#),
                    sort,
                    data,
                    quote,
                    text,
                },
            )
            .unwrap();
    }
}

#[test]
fn a_book_reads_as_what_it_is_where_the_reader_is_and_the_notes() {
    let fx = fixture();
    let id = add(&fx, "alice.fb2", ALICE.as_bytes());
    let read = |format| {
        fx.library
            .read(&ReadRequest {
                document: Target::parse(&format!("book:{id}")),
                format,
                comments: true,
                ..Default::default()
            })
            .expect("a book is read")
    };
    let unread = read(TextFormat::Markdown).content;
    assert!(unread.contains("Nobody has opened it yet."), "{unread}");
    assert!(unread.contains("There are no notes in it yet."), "{unread}");

    read_in(&fx, id);
    let book = read(TextFormat::Markdown);
    assert_eq!(
        book.content,
        "# Alice in Wonderland\n\
         \n\
         Lewis Carroll\n\
         \n\
         FB2, 0.1 MB, the file \u{201c}alice.fb2\u{201d}\n\
         \n\
         The reader is at 10 % (\u{201c}3\u{201d}) and has read as far as 60 %.\n\
         \n\
         This is what the library knows about the book and what the reader wrote in it. The \
         text of the book itself is not given here.\n\
         \n\
         ## Page 2\n\
         \n\
         > curiouser\n\
         \n\
         ## Page 5\n\
         \n\
         > the queen\n\
         \n\
         Who is *she*?\n\
         \n\
         Bookmark\n\
         \n\
         (1 pencil stroke)\n"
    );
    assert_eq!(book.document.kind, DocumentKind::Book);
    assert_eq!(book.document.reference(), format!("book:{id}"));
    assert_eq!(book.comments.as_deref(), Some(&[][..]));
    let as_data = book.book.as_ref().expect("a book as data");
    assert_eq!(as_data.summary.format, BookKind::Fb2);
    assert_eq!(as_data.summary.authors, ["Lewis Carroll"]);
    assert_eq!(as_data.summary.language.as_deref(), Some("en"));
    let place = as_data.summary.place.as_ref().expect("it was opened");
    assert_eq!((place.page, place.fraction), (Some(3), 0.1));
    assert_eq!((place.furthest, place.finished_at), (0.6, None));
    let kinds: Vec<(&str, Option<u32>)> = as_data
        .notes
        .as_ref()
        .unwrap()
        .iter()
        .map(|note| (note.kind.as_str(), note.page))
        .collect();
    assert_eq!(
        kinds,
        [
            ("highlight", Some(2)),
            ("text", Some(5)),
            ("bookmark", Some(5)),
            ("ink", Some(5))
        ]
    );
    assert_eq!(read(TextFormat::PlainText).content, book.content);
    let record = read(TextFormat::Json).content;
    assert_eq!(
        Manifest::from_json(&record).unwrap().title,
        "Alice in Wonderland"
    );
    // Its own words are in none of it, in words or as data.
    for format in [
        TextFormat::Markdown,
        TextFormat::PlainText,
        TextFormat::Json,
    ] {
        let all = serde_json::to_string(&read(format)).unwrap();
        assert!(!all.contains("Rabbit-Hole"), "{all}");
    }
    let section = fx
        .library
        .read(&ReadRequest {
            document: id.into(),
            heading: Some("Chapter 1".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(section.kind(), ErrorKind::Invalid);

    app_store(&fx).set_book_finished(id, true).unwrap();
    assert!(
        read(TextFormat::Markdown)
            .content
            .contains("marked as finished")
    );
    let info = fx
        .library
        .info(&InfoRequest {
            document: id.into(),
        })
        .unwrap();
    let info = info.book.expect("what is known of a book");
    assert_eq!(info.notes, None);
    assert_eq!(
        (
            info.summary.notes,
            info.summary.strokes,
            info.summary.bookmarks
        ),
        (2, 1, 1)
    );
}

#[test]
fn a_note_of_a_newer_version_is_counted_and_said_to_be_left_out() {
    let fx = fixture();
    let id = add(&fx, "alice.fb2", ALICE.as_bytes());
    read_in(&fx, id);
    app_store(&fx)
        .put_book_note(
            id,
            &NewBookNote {
                uid: &"e".repeat(32),
                kind: "hologram",
                place: r#"{"fraction":0.9}"#,
                sort: 0.9,
                data: "{}",
                quote: "",
                text: "",
            },
        )
        .unwrap();
    let read = fx
        .library
        .read(&ReadRequest {
            document: id.into(),
            ..Default::default()
        })
        .unwrap();
    assert!(
        read.content
            .ends_with("\n1 note could not be read by this version and is left out.\n"),
        "{}",
        read.content
    );
    assert_eq!(read.book.unwrap().notes.unwrap().len(), 5);
}

#[test]
fn the_books_are_listed_with_their_folder_the_trashed_and_the_damaged_ones() {
    let fx = fixture();
    let alice = add(&fx, "alice.fb2", ALICE.as_bytes());
    let paper = add(&fx, "On paper.pdf", &pdf(2000));
    read_in(&fx, paper);
    fx.create(Some("Shelf"), "# A text\n");
    fx.library
        .move_document(&MoveDocumentRequest {
            document: alice.into(),
            folder: Some(Target::path("Shelf")),
            write: claude(),
            ..Default::default()
        })
        .expect("a book is moved");
    fx.library
        .trash_document(&TrashDocumentRequest {
            document: paper.into(),
            write: claude(),
        })
        .expect("a book goes to the trash");
    let all = fx.library.books(&BooksRequest::default()).unwrap().books;
    assert_eq!(all.len(), 2);
    let listed = |id| all.iter().find(|listed| listed.book.id == id).unwrap();
    assert_eq!(listed(alice).book.path, "Shelf/Alice in Wonderland");
    assert!(!listed(alice).trashed);
    assert_eq!(listed(alice).summary.as_ref().unwrap().place, None);
    assert!(listed(paper).trashed);
    let paper = listed(paper).summary.as_ref().unwrap();
    assert_eq!((paper.format, paper.bytes), (BookKind::Pdf, 2000));
    assert_eq!(paper.title, "On paper");
    assert_eq!(paper.place.as_ref().unwrap().label, "3");

    let on_the_shelf = fx.library.books(&BooksRequest {
        folder: Some(Target::path("Shelf")),
    });
    let on_the_shelf = on_the_shelf.unwrap().books;
    assert_eq!(on_the_shelf.len(), 1);
    assert_eq!(on_the_shelf[0].book.id, alice);

    // One added by a version that is newer still.
    let newer = app_store(&fx)
        .create_book(
            None,
            "Tomorrow",
            r#"{"format":"innerword-book","version":9}"#,
        )
        .unwrap()
        .id;
    let books = fx.library.books(&BooksRequest::default()).unwrap().books;
    let tomorrow = books.iter().find(|listed| listed.book.id == newer).unwrap();
    assert_eq!(tomorrow.summary, None);
    assert_eq!(
        tomorrow.unreadable.as_deref(),
        Some("this book was added by a newer version of Inner Word")
    );
    let read = fx.library.read(&ReadRequest {
        document: newer.into(),
        ..Default::default()
    });
    assert_eq!(read.unwrap_err().kind(), ErrorKind::Unreadable);
}

#[test]
fn a_book_is_no_text_and_says_so() {
    let fx = fixture();
    let id = add(&fx, "alice.fb2", ALICE.as_bytes());
    read_in(&fx, id);
    let before = fx.dump();
    let target = || Target::from(id);
    let library = &fx.library;
    let refused = [
        (
            "insert",
            library
                .insert(&InsertRequest {
                    document: target(),
                    markdown: "More.".into(),
                    write: claude(),
                    ..Default::default()
                })
                .map(drop),
        ),
        (
            "edit",
            library
                .edit(&EditRequest {
                    document: target(),
                    old_text: "curiouser".into(),
                    new_text: "odder".into(),
                    write: claude(),
                    ..Default::default()
                })
                .map(drop),
        ),
        (
            "replace_document",
            library
                .replace_document(&ReplaceDocumentRequest {
                    document: target(),
                    markdown: "New.".into(),
                    write: claude(),
                    ..Default::default()
                })
                .map(drop),
        ),
        (
            "replace_section",
            library
                .replace_section(&ReplaceSectionRequest {
                    document: target(),
                    heading: "Page 2".into(),
                    markdown: "New.".into(),
                    write: claude(),
                    ..Default::default()
                })
                .map(drop),
        ),
        (
            "find",
            library
                .find(&FindRequest {
                    document: target(),
                    text: "curiouser".into(),
                    ..Default::default()
                })
                .map(drop),
        ),
        (
            "add_comment",
            library
                .add_comment(&AddCommentRequest {
                    document: target(),
                    quote: "curiouser".into(),
                    body: "?".into(),
                    write: claude(),
                    ..Default::default()
                })
                .map(drop),
        ),
        (
            "add_image",
            library
                .add_image(&AddImageRequest {
                    document: target(),
                    path: fx
                        .picture("a.png", (8, 8), [1, 2, 3])
                        .to_string_lossy()
                        .into_owned(),
                    write: claude(),
                    ..Default::default()
                })
                .map(drop),
        ),
        (
            "export as DOCX",
            library
                .export(&ExportRequest {
                    document: Some(target()),
                    path: fx.dir.path().join("alice.docx"),
                    ..Default::default()
                })
                .map(drop),
        ),
    ];
    for (name, result) in refused {
        let error = result.expect_err(name);
        assert_eq!(error.kind(), ErrorKind::WrongKind, "{name}: {error}");
        assert_eq!(error.exit_code(), 15, "{name}");
        let said = error.to_string();
        assert!(
            said.starts_with("\u{201c}Alice in Wonderland\u{201d} is a book"),
            "{name}: {said}"
        );
    }
    let board = library
        .add_to_board(&AddToBoardRequest {
            board: target(),
            elements: skeletons(r#"[{"type":"rectangle","x":0,"y":0}]"#),
            write: claude(),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(board.exit_code(), 15);
    assert_eq!(
        board.to_string(),
        "\u{201c}Alice in Wonderland\u{201d} is a book, not a whiteboard."
    );
    assert_eq!(fx.dump(), before, "nothing was changed");

    let comments = library.comments(&ListCommentsRequest {
        document: target(),
        ..Default::default()
    });
    let comments = comments.expect("an empty list");
    assert!(comments.threads.is_empty());
}

/// Moved, renamed, copied, trashed and brought back as any item, and at the end the reader
/// is where they were with everything they wrote.
#[test]
fn what_is_done_to_an_item_is_done_to_a_book_and_its_place_and_notes_stay() {
    let fx = fixture();
    let id = add(&fx, "alice.fb2", ALICE.as_bytes());
    read_in(&fx, id);
    fx.create(Some("Shelf"), "# A text\n");
    let (place, notes) = {
        let store = fx.store();
        (
            store.book_reading(id).unwrap(),
            store.book_notes(id).unwrap(),
        )
    };
    let library = &fx.library;
    let rename = |title: &str, follow_text| {
        library
            .rename_document(&RenameDocumentRequest {
                document: id.into(),
                title: title.into(),
                follow_text,
                write: claude(),
            })
            .expect("a book is renamed")
            .document
            .title
    };
    assert_eq!(rename("  My   Alice ", false), "My Alice");
    let read = library
        .read(&ReadRequest {
            document: id.into(),
            ..Default::default()
        })
        .unwrap();
    assert!(read.content.starts_with("# My Alice\n"), "{}", read.content);
    assert_eq!(rename("", true), "Alice in Wonderland");
    library
        .move_document(&MoveDocumentRequest {
            document: id.into(),
            folder: Some(Target::path("Shelf")),
            write: claude(),
            ..Default::default()
        })
        .unwrap();
    let copy = library
        .duplicate_document(&DuplicateDocumentRequest {
            document: id.into(),
            write: claude(),
            ..Default::default()
        })
        .expect("a book is copied")
        .document;
    assert_eq!(copy.kind, DocumentKind::Book);
    assert_eq!(copy.title, "Alice in Wonderland copy");
    library
        .trash_document(&TrashDocumentRequest {
            document: id.into(),
            write: claude(),
        })
        .unwrap();
    library
        .restore_document(&RestoreDocumentRequest {
            document: id.into(),
            write: claude(),
        })
        .unwrap();

    // Found by its author and by what the reader wrote, never by its own words.
    let search = |query: &str| {
        let found = library.search(&SearchRequest {
            query: query.into(),
            ..Default::default()
        });
        found
            .unwrap()
            .hits
            .iter()
            .filter(|hit| hit.document.id == id)
            .count()
    };
    assert_eq!(
        (search("carroll"), search("curiouser"), search("rabbit")),
        (1, 1, 0)
    );
    let recent = library.recent(&RecentRequest::default()).unwrap();
    assert!(recent.documents.iter().any(|item| item.id == id));
    let tree = library.tree(&TreeRequest::default()).unwrap();
    assert!(
        tree.folders[0]
            .documents
            .iter()
            .any(|item| item.id == id && item.is_book())
    );

    let store = fx.store();
    assert_eq!(store.book_reading(id).unwrap(), place);
    assert_eq!(store.book_notes(id).unwrap(), notes);
    let copied = store.book_notes(copy.id).unwrap();
    assert_eq!(copied.len(), notes.len());
}

#[test]
fn a_book_is_exported_as_the_file_it_came_as_or_its_notes() {
    let fx = fixture();
    let out = fx.dir.path().join("out");
    // Three pieces, the last a short one.
    let bytes = pdf(2 * PART_BYTES + 1234);
    let id = add(&fx, "Paper.pdf", &bytes);
    read_in(&fx, id);
    let before = fx.dump();
    let export = |name: &str, format, original, overwrite, dry_run| {
        fx.library.export(&ExportRequest {
            document: Some(id.into()),
            path: out.join(name),
            format,
            original,
            overwrite,
            dry_run,
            ..Default::default()
        })
    };
    let tried = export("Paper.pdf", None, false, false, true).unwrap();
    assert!(tried.dry_run && !out.exists());
    let done = export("Paper.pdf", None, false, false, false).unwrap();
    assert_eq!(done.format, ExportFormat::File);
    assert_eq!((done.bytes, tried.bytes), (bytes.len() as u64, done.bytes));
    assert!(std::fs::read(&done.path).unwrap() == bytes, "byte for byte");
    assert!(done.documents[0].is_book());
    let again = export("Paper.pdf", None, false, false, false).unwrap_err();
    assert_eq!(again.kind(), ErrorKind::FileExists);
    export("Paper.pdf", None, false, true, false).expect("--overwrite");
    // Named in so many words, or under a name that says no format.
    for (name, format, original) in [
        ("a", Some(ExportFormat::File), false),
        ("b", Some(ExportFormat::Pdf), false),
        ("c", None, true),
        ("d", None, false),
        ("e.book", None, false),
    ] {
        let done = export(name, format, original, false, false).unwrap();
        assert_eq!(done.format, ExportFormat::File, "{name}");
        assert!(std::fs::read(done.path).unwrap() == bytes, "{name}");
    }

    let notes = export("Notes.md", None, false, false, false).unwrap();
    assert_eq!(notes.format, ExportFormat::Markdown);
    let text = std::fs::read_to_string(&notes.path).unwrap();
    assert_eq!(notes.bytes, text.len() as u64);
    assert!(text.starts_with("# Paper\n\n## Page 2\n"), "{text}");
    assert!(text.contains("Who is *she*?"), "{text}");

    // No PDF is written under the name of another format, and no format is made of one.
    for (name, format) in [
        ("x.epub", None),
        ("x.docx", None),
        ("x.txt", None),
        ("x.html", None),
        ("x", Some(ExportFormat::PlainText)),
        ("x", Some(ExportFormat::Html)),
    ] {
        let error = export(name, format, false, false, false).unwrap_err();
        assert_eq!(error.exit_code(), 15, "{name}");
        assert_eq!(
            error.to_string(),
            "\u{201c}Paper\u{201d} is a book, and a book is not turned into another format: it is \
             written as the file it came as (the format file, or the ending of that file), or \
             its notes as Markdown (markdown)."
        );
        assert!(!out.join(name).exists(), "{name}");
    }
    assert_eq!(fx.dump(), before, "an export only reads");

    // The file format is a book's.
    let text = fx.create(None, "# Chapter\n");
    let error = fx.library.export(&ExportRequest {
        document: Some(text.id.into()),
        path: out.join("chapter"),
        format: Some(ExportFormat::File),
        ..Default::default()
    });
    assert_eq!(
        error.unwrap_err().to_string(),
        "\u{201c}Chapter\u{201d} is a document, not a book."
    );
}

#[test]
fn a_damaged_book_is_not_exported_and_leaves_no_file() {
    let fx = fixture();
    let bytes = pdf(PART_BYTES + 10);
    let id = add(&fx, "Paper.pdf", &bytes);
    // A record that names the pieces the other way round is not the file that was added.
    let manifest = fx.store().document(id).unwrap().content;
    let hash = Manifest::from_json(&manifest).unwrap().sha256;
    let other = manifest.replace(&hash, &"0".repeat(64));
    let id = app_store(&fx)
        .create_book(None, "Other", &other)
        .unwrap()
        .id;
    let out = fx.dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    for dry_run in [true, false] {
        let error = fx
            .library
            .export(&ExportRequest {
                document: Some(id.into()),
                path: out.join("Paper.pdf"),
                dry_run,
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Failed);
        assert_eq!(
            error.to_string(),
            "a part of the file of \u{201c}Other\u{201d} is missing from the library or damaged, \
             so it was not exported"
        );
    }
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
}

#[test]
fn a_folder_as_one_file_leaves_its_books_out_and_says_so() {
    let fx = fixture();
    let id = add(&fx, "alice.fb2", ALICE.as_bytes());
    let export = || {
        fx.library.export(&ExportRequest {
            folder: Some(Target::root()),
            path: fx.dir.path().join("all.md"),
            overwrite: true,
            ..Default::default()
        })
    };
    assert_eq!(
        export().unwrap_err().to_string(),
        "there is no document in that folder, only books, so there is nothing to export as one \
         file: each is exported on its own"
    );
    fx.create(None, "# Chapter\n");
    let done = export().unwrap();
    assert_eq!(
        done.warnings,
        [
            "1 book was left out: a book is exported on its own, as the file it came as or its \
             notes as Markdown."
        ]
    );
    assert!(done.documents.iter().all(|document| document.id != id));
}
