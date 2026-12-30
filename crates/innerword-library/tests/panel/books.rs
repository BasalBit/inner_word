//! Books in the library: the model's methods and the one event they emit while somebody
//! reads, the icon of a book on its row, and what the row says of the reader (nothing before
//! the book was begun, the percent, a tick once it is finished).

use gpui::TestAppContext;
use innerword_library::{
    BOOK_FINISHED, BookProgress, DocumentKind, FolderId, Library, LibraryEvent, NewBookNote,
    NewBookPlace, RowDetail, StoreError, item_icon, percent_read,
};
use innerword_ui::IconName;

use super::LibraryItem::Document;
use super::{Fixture, fixture};
use crate::{library, take};

/// A manifest of a book whose file is one stored piece.
fn manifest(library: &mut Library, bytes: &[u8]) -> String {
    let file = library.put_file(bytes).unwrap();
    format!(
        r#"{{"format":"innerword-book","version":1,"kind":"epub","name":"a.epub","len":{},"sha256":"{}","part":8388608,"parts":[{{"file":"{}","len":{}}}],"title":"","authors":["Ann Reader"]}}"#,
        bytes.len(),
        "ab".repeat(32),
        file.id,
        bytes.len(),
    )
}

fn place(fraction: f64, by_reading: bool) -> NewBookPlace<'static> {
    NewBookPlace {
        place: r#"{"page":131,"y":0.3,"fraction":0.33}"#,
        fraction,
        label: "Page 132 of 400",
        by_reading,
    }
}

#[test]
fn a_percent_is_cut_and_never_says_the_end_before_it() {
    assert_eq!(percent_read(0.0), "0 %");
    assert_eq!(percent_read(0.001), "1 %");
    assert_eq!(percent_read(0.33), "33 %");
    assert_eq!(percent_read(0.999), "99 %");
    assert_eq!(percent_read(1.0), "100 %");
}

#[gpui::test]
fn reading_a_book_is_one_event_and_never_a_new_tree(cx: &mut TestAppContext) {
    let (library, events) = library(cx);
    let id = library.update(cx, |l, cx| {
        let manifest = manifest(l, b"a book");
        l.create_book(None, "Alice", &manifest, cx).unwrap().id
    });
    assert_eq!(
        take(&events, cx),
        [LibraryEvent::DocumentCreated(id), LibraryEvent::TreeChanged]
    );
    let tree = library.read_with(cx, |l, _| l.tree());
    library.update(cx, |l, cx| {
        assert_eq!(l.book_progress(id), None);
        l.book_opened(id, cx).unwrap();
        l.set_book_place(id, &place(0.33, true), cx).unwrap();
        l.put_book_note(
            id,
            &NewBookNote {
                uid: &"0a".repeat(16),
                kind: "bookmark",
                place: r#"{"page":131,"y":0.3,"fraction":0.33}"#,
                sort: 0.33,
                data: "{}",
                quote: "",
                text: "",
            },
            cx,
        )
        .unwrap();
        assert!(l.delete_book_note(id, &"0a".repeat(16), cx).unwrap());
        // Not there: nothing changed, nothing is said.
        assert!(!l.delete_book_note(id, &"0a".repeat(16), cx).unwrap());
        l.set_book_finished(id, true, cx).unwrap();
        assert_eq!(
            l.book_progress(id),
            Some(BookProgress {
                fraction: 0.33,
                finished: true
            })
        );
        assert_eq!(l.book_read_last().unwrap().unwrap().id, id);
        assert_eq!(l.book_by_sha256(&"ab".repeat(32)).unwrap().unwrap().id, id);
    });
    assert_eq!(take(&events, cx), vec![LibraryEvent::BookChanged(id); 5]);
    // The tree is the very one it was.
    assert!(std::sync::Arc::ptr_eq(
        &tree,
        &library.read_with(cx, |l, _| l.tree())
    ));
    // And a library that is opened anew knows it from the start.
    library.update(cx, |l, cx| {
        l.refresh(cx).unwrap();
        assert!(l.book_progress(id).unwrap().finished);
    });
}

#[gpui::test]
fn a_text_has_no_place_to_read_to(cx: &mut TestAppContext) {
    let (library, events) = library(cx);
    library.update(cx, |l, cx| {
        let text = l
            .create_document(None, &crate::content("A text", "Words"), cx)
            .unwrap()
            .id;
        assert!(matches!(
            l.set_book_place(text, &place(0.5, true), cx),
            Err(StoreError::WrongKind { .. })
        ));
        assert_eq!(l.book_progress(text), None);
    });
    assert!(
        !take(&events, cx).contains(&LibraryEvent::BookChanged(innerword_library::DocumentId(1)))
    );
}

#[gpui::test]
fn the_row_of_a_book_says_how_far_its_reader_is(cx: &mut TestAppContext) {
    let (Fixture { library, panel, .. }, cx) = fixture(cx);
    let add = |folder: Option<FolderId>, title: &str, cx: &mut gpui::VisualTestContext| {
        library.update(cx, |l, cx| {
            let manifest = manifest(l, title.as_bytes());
            l.create_book(folder, title, &manifest, cx).unwrap().id
        })
    };
    let id = add(None, "Alice", cx);
    cx.run_until_parked();
    assert_eq!(item_icon(DocumentKind::Book), IconName::Book);
    let detail = |cx: &mut gpui::VisualTestContext| {
        panel.read_with(cx, |p, cx| p.item_detail(Document(id), cx))
    };
    panel.read_with(cx, |p, _| {
        assert_eq!(p.item_icon(Document(id)), Some(IconName::Book))
    });
    // Not begun: when it was added, and no count of words.
    assert_eq!(detail(cx).as_deref(), Some("now"));
    panel.update(cx, |p, cx| p.set_row_detail(RowDetail::Words, cx));
    assert_eq!(detail(cx), None);
    // Begun: the percent, whatever the other rows show; finished: a tick.
    library.update(cx, |l, cx| {
        l.set_book_place(id, &place(0.335, true), cx).unwrap()
    });
    cx.run_until_parked();
    assert_eq!(detail(cx).as_deref(), Some("33 %"));
    panel.update(cx, |p, cx| p.set_row_detail(RowDetail::Edited, cx));
    assert_eq!(detail(cx).as_deref(), Some("33 %"));
    library.update(cx, |l, cx| l.set_book_finished(id, true, cx).unwrap());
    cx.run_until_parked();
    assert_eq!(detail(cx).as_deref(), Some(BOOK_FINISHED));
}
