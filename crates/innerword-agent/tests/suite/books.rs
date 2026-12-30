//! Books: named in the listings, and refused by every operation on a text.

use innerword_agent::{
    DocumentKind, Error, ErrorKind, ExportRequest, InsertRequest, ListCommentsRequest, ReadRequest,
    RenameDocumentRequest, Target, TrashDocumentRequest,
};
use innerword_store::{DocumentId, OpenOptions, Store};

use super::{Fixture, claude, fixture};

const MANIFEST: &str = r#"{"format":"innerword-book","version":1,"parts":[],"authors":["B"]}"#;

/// A book, as the app adds it.
fn book(fx: &Fixture, title: &str) -> DocumentId {
    let options = OpenOptions {
        clock: fx.clock.clone(),
        daily_backup: false,
        ..OpenOptions::default()
    };
    Store::open_with(fx.library.database_path(), options)
        .and_then(|mut store| store.create_book(None, title, MANIFEST))
        .expect("the book is made")
        .id
}

#[test]
fn a_book_is_no_text_and_says_so() {
    let fx = fixture();
    let id = book(&fx, "Alice");
    let target = Target::parse(&format!("book:{id}"));
    assert_eq!(target, Target::from(id));
    let read = fx.library.read(&ReadRequest {
        document: target.clone(),
        ..Default::default()
    });
    let insert = fx.library.insert(&InsertRequest {
        document: target.clone(),
        markdown: "More.".into(),
        write: claude(),
        ..Default::default()
    });
    let rename = fx.library.rename_document(&RenameDocumentRequest {
        document: target.clone(),
        title: "Another".into(),
        write: claude(),
        ..Default::default()
    });
    let export = fx.library.export(&ExportRequest {
        document: Some(target.clone()),
        path: "alice.md".into(),
        dry_run: true,
        ..Default::default()
    });
    let refused: [(&str, Option<Error>); 4] = [
        ("read", read.err()),
        ("insert", insert.err()),
        ("rename", rename.err()),
        ("export", export.err()),
    ];
    for (name, error) in refused {
        let error = error.unwrap_or_else(|| panic!("{name} took a book"));
        assert_eq!(error.kind(), ErrorKind::WrongKind, "{name}");
        let said = error.to_string();
        assert!(
            said.starts_with("\u{201c}Alice\u{201d} is a book"),
            "{said}"
        );
    }
    assert_eq!(fx.store().document(id).unwrap().content, MANIFEST);

    let comments = fx.library.comments(&ListCommentsRequest {
        document: target.clone(),
        ..Default::default()
    });
    let comments = comments.expect("an empty list");
    assert!(comments.threads.is_empty());
    assert_eq!(comments.document.kind, DocumentKind::Book);
    assert_eq!(comments.document.reference(), format!("book:{id}"));
    // What is done to an item and not to its text is done to a book too.
    fx.library
        .trash_document(&TrashDocumentRequest {
            document: target,
            write: claude(),
        })
        .expect("a book goes to the trash");
    assert!(fx.store().document_meta(id).unwrap().trashed_at.is_some());
}
