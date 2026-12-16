//! Spelling in a table: each cell is checked as a text of its own.

use std::rc::Rc;

use gpui::TestAppContext;
use innerword_core::{Block, Document, Position, Table, TextRange};
use innerword_spell::EDIT_PAUSE;

use crate::suite::support::*;

/// A table of the given rows of cells, no header.
fn grid(rows: &[&[&str]]) -> Document {
    let table = Table::new(rows[0].len(), false);
    let cells = rows
        .iter()
        .map(|row| row.iter().map(|cell| Block::paragraph(cell)).collect())
        .collect();
    Document::from_blocks(vec![Block::table_with_cells(table, cells)])
}

/// The byte offset where `needle` starts in the table's text.
fn offset_of(
    editor: &gpui::Entity<innerword_editor::Editor>,
    needle: &str,
    cx: &mut gpui::VisualTestContext,
) -> usize {
    editor.read_with(cx, |editor, _| {
        editor
            .document()
            .block(0)
            .unwrap()
            .text()
            .find(needle)
            .unwrap_or_else(|| panic!("{needle:?} is not in the table"))
    })
}

#[gpui::test]
fn a_misspelling_in_a_cell_is_marked(cx: &mut TestAppContext) {
    setup(cx);
    let service = Rc::new(english());
    let (checker, _editor, cx) = open(
        grid(&[&["The ship", "teh boats"], &["came in", "the wrod"]]),
        &service,
        cx,
    );
    assert_eq!(marked(&checker, cx), ["teh", "wrod"]);
}

#[gpui::test]
fn two_cells_are_never_one_word(cx: &mut TestAppContext) {
    setup(cx);
    let service = Rc::new(english());
    // "sent" and "ence" are not words; "sentence" is. Read across the
    // edge of the cells they would pass.
    let (checker, _editor, cx) = open(grid(&[&["sent", "ence"], &["the", "ship"]]), &service, cx);
    assert_eq!(marked(&checker, cx), ["sent", "ence"]);
    let texts = service.checked_texts();
    assert!(!texts.is_empty());
    assert!(
        texts
            .iter()
            .all(|text| !text.contains('\u{1F}') && !text.contains('\u{1E}')),
        "no separator reaches the service: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .all(|text| !text.contains("sentence") && !text.contains("sent ence")),
        "{texts:?}"
    );
}

#[gpui::test]
fn an_edit_in_a_cell_checks_that_cell_again(cx: &mut TestAppContext) {
    setup(cx);
    let service = Rc::new(english());
    let (checker, editor, cx) = open(
        grid(&[&["The ship", "teh boats"], &["came in", "the wrod"]]),
        &service,
        cx,
    );
    assert_eq!(marked(&checker, cx), ["teh", "wrod"]);
    settle(&checker, cx);

    service.reset_calls();
    let at = offset_of(&editor, "came in", cx) + "came in".len();
    caret(&editor, 0, at, cx);
    cx.simulate_input(" ship");
    wait(EDIT_PAUSE, cx);
    settle(&checker, cx);
    assert_eq!(
        service.checked_texts(),
        ["came in ship"],
        "that cell, and no other"
    );
    assert_eq!(marked(&checker, cx), ["teh", "wrod"]);

    // A misspelling made in a cell is marked, the rest stay.
    service.reset_calls();
    let at = offset_of(&editor, "the wrod", cx);
    caret(&editor, 0, at, cx);
    cx.simulate_input("teh ");
    wait(EDIT_PAUSE, cx);
    settle(&checker, cx);
    assert_eq!(service.checked_texts(), ["teh the wrod"]);
    assert_eq!(marked(&checker, cx), ["teh", "teh", "wrod"]);
}

#[gpui::test]
fn the_next_misspelling_in_view_in_a_second_column_does_not_scroll(cx: &mut TestAppContext) {
    setup(cx);
    let service = Rc::new(english());
    let (checker, editor, cx) = open(
        grid(&[&["The ship", "the boats"], &["came in", "teh town"]]),
        &service,
        cx,
    );
    settle(&checker, cx);
    caret(&editor, 0, 0, cx);
    let before = editor.read_with(cx, |editor, _| editor.scroll_offset());
    cx.simulate_keystrokes("cmd-;");
    assert_eq!(selected_text(&editor, cx), "teh");
    let on_screen = editor.read_with(cx, |editor, _| {
        let at = editor.selection().start();
        editor.is_on_screen(TextRange::new(at, Position::new(at.block, at.offset + 3)))
    });
    assert!(on_screen);
    let after = editor.read_with(cx, |editor, _| editor.scroll_offset());
    assert_eq!(before, after, "the word was in view already");
}

#[gpui::test]
fn a_correction_in_a_cell_is_never_refused(cx: &mut TestAppContext) {
    setup(cx);
    let service = Rc::new(english());
    let (checker, editor, cx) = open(
        grid(&[&["The ship", "teh boats"], &["came in", "the wrod"]]),
        &service,
        cx,
    );
    assert_eq!(marked(&checker, cx), ["teh", "wrod"]);
    // The first cell of the row's end, and the table's last cell.
    for (word, to) in [("teh", "the"), ("wrod", "word")] {
        let start = offset_of(&editor, word, cx);
        let range = TextRange::new(
            Position::new(0, start),
            Position::new(0, start + word.len()),
        );
        let done = checker.update(cx, |checker, cx| checker.replace(range, to, cx));
        assert!(done, "{word} -> {to}");
    }
    let text = editor.read_with(cx, |editor, _| editor.document().plain_text());
    assert_eq!(text, "The ship\tthe boats\ncame in\tthe word");
    // One undo step each.
    cx.simulate_keystrokes("cmd-z");
    let text = editor.read_with(cx, |editor, _| editor.document().plain_text());
    assert_eq!(text, "The ship\tthe boats\ncame in\tthe wrod");
    wait(EDIT_PAUSE, cx);
    settle(&checker, cx);
    assert_eq!(marked(&checker, cx), ["wrod"]);
}
