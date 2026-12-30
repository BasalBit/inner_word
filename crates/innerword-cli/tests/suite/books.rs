//! Books: `innerword books`, what is read of one, its export as its own file and as its
//! notes, exit code 15 with its hints, and the MCP tools through the server's stdio, with
//! the app closed and open. A book is added as the app adds one, through the store.

use innerword_book::{Manifest, Pieces, limits::PART_BYTES, sniff};
use innerword_store::{DocumentId, NewBookNote, NewBookPlace, Store};
use serde_json::json;

use super::harness::Sandbox;

fn store(sandbox: &Sandbox) -> Store {
    Store::open(sandbox.library().join("library.db")).expect("the library opens")
}

/// A PDF of `len` bytes, as far as its first bytes tell.
fn pdf(len: usize) -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    bytes.extend((bytes.len()..len).map(|at| (at % 251) as u8));
    bytes
}

/// Adds `bytes` as a book and reads in it: a place, and a note on a quote.
fn add_and_read(sandbox: &Sandbox, name: &str, bytes: &[u8]) -> DocumentId {
    let mut store = store(sandbox);
    let sniffed = sniff(&mut std::io::Cursor::new(bytes)).expect("a book");
    let pieces = Pieces::read(bytes, |piece| store.put_file(piece.bytes).map(drop)).unwrap();
    let manifest = Manifest::new(name, sniffed, pieces);
    let id = store
        .create_book(None, &manifest.title, &manifest.to_json())
        .unwrap()
        .id;
    store.book_opened(id).unwrap();
    store
        .set_book_place(
            id,
            &NewBookPlace {
                place: r#"{"page":131,"y":0.25,"fraction":0.33}"#,
                fraction: 0.33,
                label: "132",
                by_reading: true,
            },
        )
        .unwrap();
    store
        .put_book_note(
            id,
            &NewBookNote {
                uid: &"a".repeat(32),
                kind: "text",
                place: r#"{"page":4,"y":0.5,"fraction":0.02}"#,
                sort: 0.02,
                data: r#"{"color":"yellow"}"#,
                quote: "the tide",
                text: "Check this.",
            },
        )
        .unwrap();
    id
}

#[test]
fn a_book_is_listed_read_and_exported_with_the_app_closed_and_open() {
    let sandbox = Sandbox::new();
    assert_eq!(
        sandbox.create("Chapter 1", None, "# Chapter 1\n\nText.\n"),
        "doc:1"
    );
    assert_eq!(sandbox.ok(&["books"]), "No books.\n");
    // Two pieces, so that the file is put together again.
    let bytes = pdf(PART_BYTES + 77);
    let id = add_and_read(&sandbox, "Tides.pdf", &bytes);
    let book = format!("book:{id}");

    let mut app = None;
    for round in ["closed", "open"] {
        if round == "open" {
            app = Some(sandbox.open_the_app());
        }
        let line = format!("{book}  Tides  PDF  at 33 % (132)  1 note\n");
        assert_eq!(sandbox.ok(&["books"]), line);
        assert_eq!(sandbox.ok(&["book", "list", "/"]), line);
        let data = sandbox.json(&["books"]);
        assert_eq!(data["books"][0]["book"]["kind"], "book");
        assert_eq!(data["books"][0]["summary"]["format"], "pdf");

        let read = sandbox.ok(&["get", &book]);
        assert!(read.starts_with("# Tides\n"), "{read}");
        assert!(
            read.contains("The text of the book itself is not given here."),
            "{read}"
        );
        assert!(read.ends_with("> the tide\n\nCheck this.\n"), "{read}");
        assert!(
            sandbox
                .ok(&["info", &book])
                .contains("reader:    at 33 % (132)\n")
        );
        let tree = sandbox.ok(&["list"]);
        assert!(tree.contains(&book), "{tree}");

        let file = format!("{round}.pdf");
        let said = sandbox.ok(&["export", &book, &file]);
        assert!(said.starts_with(&format!("Exported {book} \"Tides\" to ")));
        assert!(said.contains("the file as it came"), "{said}");
        assert!(std::fs::read(sandbox.work().join(&file)).unwrap() == bytes);
        sandbox.ok(&["export", &book, round, "--format", "file"]);
        assert!(std::fs::read(sandbox.work().join(round)).unwrap() == bytes);
        let notes = format!("{round}.md");
        sandbox.ok(&["export", &book, &notes]);
        let notes = std::fs::read_to_string(sandbox.work().join(notes)).unwrap();
        assert!(notes.ends_with("> the tide\n\nCheck this.\n"), "{notes}");
    }
    // The app was asked to save before each read and for nothing else: the book's bytes
    // went from the library to the file without it.
    let app = app.unwrap();
    assert_eq!(app.changes(), [] as [&str; 0]);

    // What is done to any item is done to a book, by the app while it is open.
    sandbox.ok(&["rename", &book, "On tides"]);
    sandbox.ok(&["trash", &book]);
    assert!(sandbox.ok(&["books"]).ends_with("  (in the trash)\n"));
    sandbox.ok(&["restore", &book]);
    assert_eq!(
        app.changes(),
        ["rename_document", "trash_document", "restore_document"]
    );
}

#[test]
fn a_text_operation_on_a_book_is_exit_code_15_with_what_to_do_instead() {
    let sandbox = Sandbox::new();
    sandbox.create("Chapter 1", None, "# Chapter 1\n\nText.\n");
    let id = add_and_read(&sandbox, "Tides.pdf", &pdf(3000));
    let book = format!("book:{id}");
    sandbox.picture("a.png", (8, 8), [1, 2, 3]);
    let lines: [&[&str]; 7] = [
        &["append", &book, "--content", "More."],
        &["edit", &book, "--old", "the tide", "--new", "x"],
        &["set", &book, "--content", "New."],
        &["find", &book, "the tide"],
        &[
            "comment", "add", &book, "--quote", "the tide", "--body", "?",
        ],
        &["image", "add", &book, "a.png"],
        &["export", &book, "tides.docx"],
    ];
    for line in lines {
        let said = sandbox.fail(line, 15);
        assert!(said.contains("is a book"), "{line:?}: {said}");
        let hint = if line[0] == "export" {
            "--format file"
        } else {
            "innerword get <book>"
        };
        assert!(said.contains(hint), "{line:?}: {said}");
    }
    let shape = r#"[{"type":"rectangle","x":0,"y":0}]"#;
    let said = sandbox.fail(&["board", "add", &book, "--content", shape], 15);
    assert!(said.contains("is a book, not a whiteboard."), "{said}");
    assert!(!sandbox.work().join("tides.docx").exists());
    let notes = store(&sandbox).book_notes(id).unwrap();
    assert_eq!((notes.len(), notes[0].text.as_str()), (1, "Check this."));

    let help = sandbox.ok(&["--help"]);
    assert!(help.contains("books [<folder>]"), "{help}");
    let help = sandbox.ok(&["books", "--help"]);
    assert!(help.contains("Books are added in the app."), "{help}");
}

#[test]
fn the_server_reads_and_exports_a_book() {
    let sandbox = Sandbox::new();
    sandbox.create("Chapter 1", None, "# Chapter 1\n\nText.\n");
    let bytes = pdf(3000);
    let id = add_and_read(&sandbox, "Tides.pdf", &bytes);
    let mut client = sandbox.mcp();
    client.initialize("2025-06-18", "claude-code");
    let (text, data) = client.call_ok("read_document", json!({ "document": format!("book:{id}") }));
    assert!(text.contains("Check this."), "{text}");
    assert_eq!(data["book"]["notes"][0]["quote"], "the tide");
    let path = sandbox.work().join("tides");
    client.call_ok(
        "export",
        json!({ "document": id.0, "path": path, "format": "file" }),
    );
    assert!(std::fs::read(&path).unwrap() == bytes);
    let (text, _) = client.call_error(
        "edit_document",
        json!({ "document": id.0, "old_text": "the tide", "new_text": "x" }),
    );
    assert!(
        text.contains("read_document gives where the user is"),
        "{text}"
    );
    client.close();
}
