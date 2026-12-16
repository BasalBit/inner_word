//! Schema 6, lazily: the library takes it in the transaction of the first document content
//! that holds a table, written by `create_document` or `save_document`, and by nothing
//! that writes a page or a whiteboard.

mod common;

use common::*;
use innerword_store::{
    BoardContent, DocumentKind, OPEN_SCHEMA_VERSION, PageContent, SCHEMA_VERSION, StoreError,
};

const WITH_TABLE: &str = r#"{"format":"the-writer-document","version":3,"blocks":[{"type":"table","rows":[["a","b"]]}]}"#;
const WITHOUT_TABLE: &str = r#"{"format":"the-writer-document","version":1,"blocks":[{"type":"paragraph","text":"words"}]}"#;
const EMPTY_MANIFEST: &str = r#"{"page":1,"entry":"index.html","files":[],"original":[],"externals":[],"source_url":null,"fingerprint":"","added_at":0,"checked":{"engine":"WebKit","at":0,"requests":0,"warnings":[]},"text":"x"}"#;

#[test]
fn a_library_without_a_table_stays_at_schema_5() {
    assert_eq!((OPEN_SCHEMA_VERSION, SCHEMA_VERSION), (4, 6));
    let (mut store, _) = common::store();
    let doc = store
        .create_document(None, &content("Text", "words", WITHOUT_TABLE))
        .unwrap();
    store
        .save_document(doc.id, &content("Text", "more words", WITHOUT_TABLE))
        .unwrap();
    assert_eq!(store.schema_version().unwrap(), 4);
    // A whiteboard takes the library to 5 and no further.
    let scene = r#"{"type":"excalidraw","elements":[],"appState":{},"files":{}}"#;
    store
        .create_board(
            None,
            "Board",
            &BoardContent {
                scene,
                files: &[],
                plain_text: "",
                word_count: 0,
                char_count: 0,
            },
        )
        .unwrap();
    assert_eq!(store.schema_version().unwrap(), 5);
    store
        .save_document(doc.id, &content("Text", "again", WITHOUT_TABLE))
        .unwrap();
    assert_eq!(store.schema_version().unwrap(), 5);
}

#[test]
fn a_whiteboard_takes_the_library_to_5_and_no_further() {
    let (mut store, _) = common::store();
    // A scene whose label holds the token is a whiteboard's content: no step to 6.
    let scene = format!(
        r#"{{"type":"excalidraw","elements":[{{"id":"t","type":"text","text":{}}}],"appState":{{}},"files":{{}}}}"#,
        serde_json::to_string(WITH_TABLE).unwrap()
    );
    let scene_raw = r#"{"type":"excalidraw","elements":[{"id":"t","type":"table","x":0}],"appState":{},"files":{}}"#;
    for json in [scene.as_str(), scene_raw] {
        let saved = store
            .create_board(
                None,
                "Board",
                &BoardContent {
                    scene: json,
                    files: &[],
                    plain_text: "t",
                    word_count: 1,
                    char_count: 1,
                },
            )
            .unwrap();
        assert_eq!(store.schema_version().unwrap(), 5);
        store
            .save_board(
                saved.meta.id,
                &BoardContent {
                    scene: scene_raw,
                    files: &[],
                    plain_text: "u",
                    word_count: 1,
                    char_count: 1,
                },
                None,
            )
            .unwrap();
        assert_eq!(store.schema_version().unwrap(), 5);
    }
}

#[test]
fn the_first_document_with_a_table_takes_the_library_to_6_whether_created_or_saved() {
    // Created.
    let (mut store, _) = common::store();
    let kept = doc(&mut store, None, "Kept", "kept words");
    let before = store.document(kept.id).unwrap();
    let made = store
        .create_document(None, &content("Grid", "a b", WITH_TABLE))
        .unwrap();
    assert_eq!(store.schema_version().unwrap(), 6);
    assert_eq!(store.document(kept.id).unwrap(), before);
    assert_eq!(store.document(made.id).unwrap().content, WITH_TABLE);

    // Saved over a text, from schema 4.
    let (mut store, _) = common::store();
    let text = doc(&mut store, None, "Text", "words");
    assert_eq!(store.schema_version().unwrap(), 4);
    store
        .save_document(text.id, &content("Text", "a b", WITH_TABLE))
        .unwrap();
    assert_eq!(store.schema_version().unwrap(), 6);

    // From schema 5 too.
    let (mut store, _) = common::store();
    let text = doc(&mut store, None, "Text", "words");
    let scene = r#"{"type":"excalidraw","elements":[],"appState":{},"files":{}}"#;
    store
        .create_board(
            None,
            "Board",
            &BoardContent {
                scene,
                files: &[],
                plain_text: "",
                word_count: 0,
                char_count: 0,
            },
        )
        .unwrap();
    assert_eq!(store.schema_version().unwrap(), 5);
    store
        .save_document(text.id, &content("Text", "a b", WITH_TABLE))
        .unwrap();
    assert_eq!(store.schema_version().unwrap(), 6);
}

#[test]
fn a_page_or_a_whiteboard_whose_content_holds_the_token_takes_no_step() {
    let (mut store, _) = common::store();
    let manifest = EMPTY_MANIFEST.replace(
        r#""text":"x""#,
        r#""text":"{\"type\":\"table\"}","note":{"type":"table"}"#,
    );
    assert!(manifest.contains(r#""type":"table""#));
    let page = store
        .create_page(
            None,
            &PageContent {
                manifest: &manifest,
                title: "Page",
                plain_text: "x",
                word_count: 1,
                char_count: 1,
                source_url: None,
            },
        )
        .unwrap();
    assert_eq!(page.kind, DocumentKind::Page);
    store
        .save_page(
            page.id,
            &PageContent {
                manifest: &manifest,
                title: "Page",
                plain_text: "y",
                word_count: 1,
                char_count: 1,
                source_url: None,
            },
        )
        .unwrap();
    assert_eq!(store.schema_version().unwrap(), 4);
    // A text saved over a page is refused before anything is taken.
    let refused = store.save_document(page.id, &content("Page", "x", WITH_TABLE));
    assert!(matches!(refused, Err(StoreError::WrongKind { .. })));
    assert_eq!(store.schema_version().unwrap(), 4);
}

#[test]
fn a_rolled_back_save_takes_no_step() {
    let (mut store, _) = common::store();
    let gone = store.create_folder(None, "Gone").unwrap();
    store.trash_folder(gone.id).unwrap();
    // The folder is refused inside the transaction that took the step.
    let refused = store.create_document(Some(gone.id), &content("Grid", "a", WITH_TABLE));
    assert!(matches!(refused, Err(StoreError::NotFound { .. })));
    assert_eq!(store.schema_version().unwrap(), 4);
    // A save of a document that is not there writes nothing either.
    let missing = store.save_document(
        innerword_store::DocumentId(999),
        &content("x", "a", WITH_TABLE),
    );
    assert!(matches!(missing, Err(StoreError::NotFound { .. })));
    assert_eq!(store.schema_version().unwrap(), 4);
}

#[test]
fn versions_and_copies_of_a_document_with_a_table_need_no_step_of_their_own() {
    let (mut store, _) = common::store();
    let made = store
        .create_document(None, &content("Grid", "a b", WITH_TABLE))
        .unwrap();
    store.create_snapshot(made.id).unwrap();
    store.duplicate_document(made.id).unwrap();
    assert_eq!(store.schema_version().unwrap(), 6);
}
