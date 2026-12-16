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

/// A table of one row of three cells, a hundred and fifty lines each
/// ("the ship", "the boats", "the town"), with `swaps` of (column, line,
/// text) put in place of a line. The view is scrolled so that the tenth
/// line of the first cell is at its top and the caret is there.
fn a_tall_row<'a>(
    swaps: &[(usize, usize, &str)],
    service: &Rc<innerword_spell::FakeSpellService>,
    cx: &'a mut TestAppContext,
) -> (
    gpui::Entity<innerword_spell::SpellChecker>,
    gpui::Entity<innerword_editor::Editor>,
    &'a mut gpui::VisualTestContext,
) {
    let cell = |column: usize, word: &str| {
        (0..150)
            .map(|line| {
                swaps
                    .iter()
                    .find(|(c, l, _)| (*c, *l) == (column, line))
                    .map_or(word, |(_, _, text)| *text)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (a, b, c) = (
        cell(0, "the ship"),
        cell(1, "the boats"),
        cell(2, "the town"),
    );
    let (checker, editor, cx) = open(grid(&[&[&a, &b, &c]]), service, cx);
    editor.update(cx, |editor, cx| editor.finish_layout(cx));
    settle(&checker, cx);
    let tenth = offset_of(&editor, "the ship", cx) + 10 * "the ship\n".len();
    caret(&editor, 0, tenth, cx);
    let (top, wanted) = editor.read_with(cx, |editor, _| {
        let line = TextRange::in_block(0, tenth, tenth + 3);
        let bounds = editor.range_bounds(line).expect("laid out");
        (
            editor.viewport_bounds().unwrap().origin.y,
            bounds[0].origin.y,
        )
    });
    editor.update(cx, |editor, cx| editor.scroll_by_pixels(wanted - top, cx));
    cx.run_until_parked();
    (checker, editor, cx)
}

#[gpui::test]
fn the_next_misspelling_in_view_in_a_second_column_does_not_scroll(cx: &mut TestAppContext) {
    setup(cx);
    let service = Rc::new(english());
    // The twelfth line of the second cell: in view beside the tenth line
    // of the first, though the first cell's lines in view end sooner.
    // `Editor::visible_range` holds every position on screen, so a check
    // against it answers this case as `is_on_screen` does; the test holds
    // that a word in view is never scrolled to, whatever the range is.
    let (_checker, editor, cx) = a_tall_row(&[(1, 12, "teh")], &service, cx);
    let before = editor.read_with(cx, |editor, _| editor.scroll_offset());
    assert!(before > gpui::px(0.), "the view cuts through the row");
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
fn a_misspelling_inside_the_visible_range_but_off_screen_is_scrolled_to(cx: &mut TestAppContext) {
    setup(cx);
    let service = Rc::new(english());
    // Line 100 of the first cell lies between the first and the last
    // position of the visible range, and far below the view.
    let (_checker, editor, cx) = a_tall_row(&[(0, 100, "wrod")], &service, cx);
    let before = editor.read_with(cx, |editor, _| editor.scroll_offset());
    let in_range = editor.read_with(cx, |editor, _| {
        let start = editor
            .document()
            .block(0)
            .unwrap()
            .text()
            .find("wrod")
            .unwrap();
        let visible = editor.visible_range().unwrap();
        let word = TextRange::in_block(0, start, start + 4);
        (
            visible.start <= word.start && word.end <= visible.end,
            editor.is_on_screen(word),
        )
    });
    assert_eq!(in_range, (true, false), "inside the range, not on screen");
    cx.simulate_keystrokes("cmd-;");
    assert_eq!(selected_text(&editor, cx), "wrod");
    // A word that is not on screen is centred (`Autoscroll::Center`); a
    // check against the range of positions would take it for one that is
    // in view and `Fit` it, which puts it at the edge of the view.
    let (after, word_y, middle, line) = editor.read_with(cx, |editor, _| {
        let at = editor.selection().start();
        let word = TextRange::new(at, Position::new(at.block, at.offset + 4));
        let viewport = editor.viewport_bounds().unwrap();
        let bounds = editor.range_bounds(word).expect("laid out");
        (
            editor.scroll_offset(),
            bounds[0].origin.y + bounds[0].size.height / 2.,
            viewport.origin.y + viewport.size.height / 2.,
            bounds[0].size.height,
        )
    });
    assert_ne!(before, after, "the view moved to the word");
    assert!(
        (word_y - middle).abs() <= line,
        "the word's row is in the middle of the view: {word_y:?} against {middle:?}"
    );
}

#[gpui::test]
fn a_column_of_equal_cells_is_asked_about_once_and_an_edit_asks_for_the_cell(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let service = Rc::new(english());
    let (checker, editor, cx) = open(
        grid(&[
            &["Yes", "the ship"],
            &["Yes", "the boats"],
            &["Yes", "came in"],
        ]),
        &service,
        cx,
    );
    settle(&checker, cx);
    service.reset_calls();
    let at = offset_of(&editor, "came in", cx) + "came in".len();
    caret(&editor, 0, at, cx);
    cx.simulate_input("!");
    wait(EDIT_PAUSE, cx);
    settle(&checker, cx);
    assert_eq!(
        service.checked_texts(),
        ["came in!"],
        "the three cells of Yes come from the cache"
    );
    // The cache survives that edit: a second edit asks again for that cell only.
    service.reset_calls();
    cx.simulate_input("?");
    wait(EDIT_PAUSE, cx);
    settle(&checker, cx);
    assert_eq!(service.checked_texts(), ["came in!?"]);
}

#[gpui::test]
fn a_table_checked_across_slices_keeps_every_line_in_the_cache(cx: &mut TestAppContext) {
    use std::time::Duration;
    setup(cx);
    // 2 ms a call, 40 different lines: no slice holds them all, so the
    // table is checked in several slices.
    let service = Rc::new(english().check_cost(Duration::from_millis(2)));
    let words = [
        "ship", "boats", "town", "quiet", "harbor", "weather", "morning",
    ];
    let lines: Vec<String> = (0..40)
        .map(|i| format!("the {} {}", words[i % 7], words[i / 7]))
        .collect();
    let unique: std::collections::HashSet<&String> = lines.iter().collect();
    assert_eq!(unique.len(), 40);
    let rows: Vec<Vec<&str>> = lines
        .chunks(4)
        .map(|row| row.iter().map(String::as_str).collect())
        .collect();
    let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
    let (checker, editor, cx) = open(grid(&rows), &service, cx);
    settle(&checker, cx);
    let (slices, _) = checker.read_with(cx, |checker, _| checker.slice_stats());
    assert!(slices >= 2, "the table took several slices ({slices})");
    let asked = service.checked_texts();
    assert_eq!(
        asked.len(),
        40,
        "every line asked once: {asked:?} {lines:?}"
    );

    service.reset_calls();
    let at = offset_of(&editor, &lines[17], cx) + lines[17].len();
    caret(&editor, 0, at, cx);
    cx.simulate_input("!");
    wait(EDIT_PAUSE, cx);
    settle(&checker, cx);
    assert_eq!(
        service.checked_texts(),
        [format!("{}!", lines[17])],
        "the lines of the earlier slices come from the cache"
    );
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
