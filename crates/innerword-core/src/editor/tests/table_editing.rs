//! Tables in the editing engine (stage 2a of docs/tables-design.md,
//! sections 3.1 to 3.9): the keys, the one rule of deletion, the selection
//! across cells and its readers, the clipboard, the shape commands and the
//! widths, making a table.

use super::tables::{at, cells, end_of, grid, owned, sound, table};
use super::*;
use crate::table::{ACROSS_CELLS, Cell, CellRect, MAX_COLUMNS, MAX_ROWS, MIN_COLUMN_WIDTH, Table};

fn italic() -> InlineAttrs {
    InlineAttrs {
        italic: true,
        ..Default::default()
    }
}

fn three() -> Block {
    table(&[
        &["a0", "b0", "c0"],
        &["a1", "b1", "c1"],
        &["a2", "b2", "c2"],
    ])
}

fn widths(e: &EditorState, i: usize) -> Vec<u16> {
    e.document().blocks()[i]
        .as_table()
        .unwrap()
        .widths()
        .to_vec()
}

fn widths_set(e: &EditorState, i: usize) -> bool {
    e.document().blocks()[i].as_table().unwrap().widths_set()
}

/// The selection from inside cell `a` to inside cell `z` of the table at
/// `block` (one byte in, or the cell's start when it is empty).
fn cells_from(e: &mut EditorState, block: usize, a: (usize, usize), z: (usize, usize)) {
    let inside = |e: &EditorState, (r, c): (usize, usize)| {
        let range = e.document().blocks()[block]
            .cell_range(Cell::new(r, c))
            .unwrap();
        p(block, (range.start + 1).min(range.end))
    };
    let (from, to) = (inside(e, a), inside(e, z));
    e.set_selection(Selection::new(from, to));
}

fn pic() -> Block {
    Block::image(crate::block::Image::new(
        crate::block::ImageId::from_bytes([9; 16]),
        (400, 300),
        72,
    ))
}

// ----- keys --------------------------------------------------------------------------

#[test]
fn tab_walks_the_cells_and_adds_a_row_at_the_end() {
    let mut e = ed(vec![para("above"), table(&[&["a", "bb"], &["", "d"]])]);
    e.set_caret(at(&e, 1, 0, 0, 0));
    // Next cell, the caret at the end of its text, through the rows.
    assert!(e.indent());
    assert_eq!(caret(&e), end_of(&e, 1, 0, 1));
    assert!(e.indent());
    assert_eq!(caret(&e), end_of(&e, 1, 1, 0));
    assert!(e.indent());
    assert_eq!(caret(&e), end_of(&e, 1, 1, 1));
    assert_eq!(e.undo_depth(), 0, "moving between cells changes nothing");
    // In the last cell: a new row, the caret in its first cell, one step.
    assert!(e.indent());
    assert_eq!(cells(&e, 1), owned(&[&["a", "bb"], &["", "d"], &["", ""]]));
    assert_eq!(caret(&e), at(&e, 1, 2, 0, 0));
    assert_eq!(e.undo_depth(), 1);
    sound(&e);
    e.undo();
    assert_eq!(cells(&e, 1), owned(&[&["a", "bb"], &["", "d"]]));
    // The paragraph above is never indented by it, and a table never is.
    assert_eq!(e.document().blocks()[0].indent(), 0);
    assert_eq!(e.document().blocks()[1].indent(), 0);
    // A full table: nothing in its last cell.
    let rows: Vec<Vec<Block>> = (0..MAX_ROWS).map(|_| vec![para("")]).collect();
    let full = Block::table_with_cells(Table::new(1, false), rows);
    let mut e = ed(vec![full]);
    let end = e.document().end();
    e.set_caret(end);
    assert!(!e.indent());
    assert_eq!(e.document().blocks()[0].row_count(), MAX_ROWS);
    assert_eq!(caret(&e), end);
    // Outside a table it still indents.
    let mut e = ed(vec![para("x")]);
    assert!(e.indent());
    assert_eq!(e.document().blocks()[0].indent(), 1);
}

#[test]
fn shift_tab_in_the_first_cell_changes_nothing() {
    let mut e = ed(vec![table(&[&["a", "b"], &["c", "d"]])]);
    e.set_caret(at(&e, 0, 0, 0, 1));
    assert!(!e.outdent());
    assert_eq!(caret(&e), at(&e, 0, 0, 0, 1));
    assert_eq!(e.undo_depth(), 0);
    // Elsewhere: the previous cell, the caret at the end of its text.
    e.set_caret(at(&e, 0, 1, 0, 0));
    assert!(e.outdent());
    assert_eq!(caret(&e), end_of(&e, 0, 0, 1));
    assert!(e.outdent());
    assert_eq!(caret(&e), end_of(&e, 0, 0, 0));
    assert_eq!(cells(&e, 0), owned(&[&["a", "b"], &["c", "d"]]));
}

#[test]
fn enter_in_a_cell_is_a_line_break_in_it() {
    let mut e = ed(vec![para("above"), table(&[&["ab", "c"]])]);
    e.set_caret(at(&e, 1, 0, 0, 1));
    assert!(e.insert_paragraph_break());
    assert_eq!(cells(&e, 1), owned(&[&["a\nb", "c"]]));
    assert_eq!(e.document().block_count(), 2);
    assert_eq!(caret(&e), at(&e, 1, 0, 0, 2));
    // shift-enter too.
    assert!(e.insert_soft_break());
    assert_eq!(cells(&e, 1), owned(&[&["a\n\nb", "c"]]));
    // At a cell's start (not of a table that opens the document) too.
    e.set_caret(at(&e, 1, 0, 0, 0));
    e.insert_paragraph_break();
    assert_eq!(cells(&e, 1), owned(&[&["\na\n\nb", "c"]]));
    assert_eq!(e.document().block_count(), 2);
    sound(&e);
}

#[test]
fn enter_at_the_start_of_a_table_that_opens_the_document_makes_a_paragraph_above() {
    let mut e = ed(vec![table(&[&["a", "b"]]), para("after")]);
    e.set_caret(p(0, 0));
    assert!(e.insert_paragraph_break());
    assert_eq!(e.document().block_count(), 3);
    assert_eq!(e.document().blocks()[0].kind(), &BlockKind::Paragraph);
    assert!(e.document().blocks()[0].is_empty());
    assert_eq!(cells(&e, 1), owned(&[&["a", "b"]]));
    assert_eq!(caret(&e), p(0, 0));
    assert_eq!(e.undo_depth(), 1);
    sound(&e);
    // Anywhere else in that first cell it is a line break.
    e.undo();
    e.set_caret(p(0, 1));
    e.insert_paragraph_break();
    assert_eq!(cells(&e, 0), owned(&[&["a\n", "b"]]));
    assert_eq!(e.document().block_count(), 2);
}

#[test]
fn a_typed_line_of_pipes_and_enter_stay_text() {
    let mut e = ed(vec![para("")]);
    typ(&mut e, "| Item | Price |");
    e.insert_paragraph_break();
    typ(&mut e, "|-|-|");
    e.insert_paragraph_break();
    assert_eq!(e.document().block_count(), 3);
    assert!(e.document().blocks().iter().all(|b| !b.is_table()));
    assert_eq!(texts(&e)[0], "| Item | Price |");
    assert_eq!(texts(&e)[1], "|-|-|");
    // And with a pasted delimiter row (no smart punctuation in a paste).
    e.paste_plain_text("|---|---|");
    e.insert_paragraph_break();
    assert!(e.document().blocks().iter().all(|b| !b.is_table()));
    assert_eq!(texts(&e)[2], "|---|---|");
    sound(&e);
}

#[test]
fn backspace_at_a_cell_start_changes_nothing() {
    let mut e = ed(vec![para("above"), table(&[&["ab", "cd"], &["ef", "gh"]])]);
    for (r, c) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let start = at(&e, 1, r, c, 0);
        e.set_caret(start);
        assert!(!e.backspace(), "({r}, {c})");
        assert!(!e.delete_word_backward());
        assert!(!e.delete_to_line_start());
        assert_eq!(caret(&e), start);
    }
    assert_eq!(cells(&e, 1), owned(&[&["ab", "cd"], &["ef", "gh"]]));
    assert_eq!(texts(&e)[0], "above");
    assert_eq!(e.undo_depth(), 0);
    // An empty cell's start is its end too: nothing either way.
    let mut e = ed(vec![table(&[&["", "x"]])]);
    e.set_caret(p(0, 0));
    assert!(!e.backspace());
    assert!(!e.delete_forward());
    assert_eq!(cells(&e, 0), owned(&[&["", "x"]]));
}

#[test]
fn backspace_below_a_table_goes_into_its_last_cell() {
    let mut e = ed(vec![table(&[&["a", "b"], &["c", "d"]]), para("below")]);
    e.set_caret(p(1, 0));
    assert!(!e.backspace(), "only the caret moves");
    assert_eq!(caret(&e), end_of(&e, 0, 1, 1));
    assert_eq!(texts(&e)[1], "below");
    assert_eq!(cells(&e, 0), owned(&[&["a", "b"], &["c", "d"]]));
    // An empty paragraph below goes in the same step.
    let mut e = ed(vec![table(&[&["a", "b"]]), para(""), para("x")]);
    e.set_caret(p(1, 0));
    assert!(e.backspace());
    assert_eq!(e.document().block_count(), 2);
    assert_eq!(caret(&e), end_of(&e, 0, 0, 1));
    assert_eq!(e.undo_depth(), 1);
    e.undo();
    assert_eq!(e.document().block_count(), 3);
    sound(&e);
}

#[test]
fn delete_above_a_table_goes_into_its_first_cell() {
    let mut e = ed(vec![para("above"), table(&[&["a", "b"]])]);
    e.set_caret(p(0, 5));
    assert!(!e.delete_forward());
    assert_eq!(caret(&e), p(1, 0));
    assert_eq!(texts(&e)[0], "above");
    assert_eq!(cells(&e, 1), owned(&[&["a", "b"]]));
    // An empty block above goes in the same step.
    let mut e = ed(vec![para("x"), para(""), table(&[&["a", "b"]])]);
    e.set_caret(p(1, 0));
    assert!(e.delete_forward());
    assert_eq!(e.document().block_count(), 2);
    assert_eq!(caret(&e), p(1, 0));
    sound(&e);
}

#[test]
fn delete_in_an_empty_one_by_one_table_above_text_keeps_the_table() {
    let mut e = ed(vec![Block::table(1, 1, false), para("text")]);
    e.set_caret(p(0, 0));
    assert!(!e.delete_forward());
    assert!(!e.delete_word_forward());
    assert!(!e.delete_to_line_end());
    assert!(!e.backspace());
    assert!(e.document().blocks()[0].is_table());
    assert_eq!(texts(&e)[1], "text");
    assert_eq!(e.undo_depth(), 0);
    sound(&e);
}

// ----- the one rule of deletion -----------------------------------------------------------

#[test]
fn text_deletion_never_changes_the_shape_of_a_table() {
    let doc = || {
        ed(vec![
            para("ab"),
            table(&[&["cd", "ef"], &["gh", ""]]),
            para("ij"),
        ])
    };
    let mut positions = Vec::new();
    {
        let e = doc();
        for (i, b) in e.document().blocks().iter().enumerate() {
            for o in 0..=b.len() {
                positions.push(p(i, o));
            }
        }
    }
    let table_len = doc().document().blocks()[1].len();
    for &a in &positions {
        for &z in &positions {
            if a >= z {
                continue;
            }
            let mut e = doc();
            e.set_selection(Selection::new(a, z));
            e.delete_selection();
            sound(&e);
            // Covered from outside: before it (or its offset 0 as the
            // start) and after it (or its end as the end).
            let from_outside = (a.block < 1 || (a.block == 1 && a.offset == 0))
                && (z.block > 1 || (z.block == 1 && z.offset == table_len));
            let tables: Vec<&Block> = e
                .document()
                .blocks()
                .iter()
                .filter(|b| b.is_table())
                .collect();
            if from_outside && !(a.block == 1 && z.block == 1) {
                assert!(tables.is_empty(), "{a:?}..{z:?} keeps the table");
            } else {
                assert_eq!(tables.len(), 1, "{a:?}..{z:?} removed the table");
                assert_eq!((tables[0].row_count(), tables[0].column_count()), (2, 2));
            }
        }
    }
    // Every key that deletes, everywhere in the table: the shape stays.
    let mut e = doc();
    for o in 0..=table_len {
        for k in 0..6 {
            e.set_caret(p(1, o));
            match k {
                0 => e.backspace(),
                1 => e.delete_forward(),
                2 => e.delete_word_backward(),
                3 => e.delete_word_forward(),
                4 => e.delete_to_line_start(),
                _ => e.delete_to_line_end(),
            };
            let b = &e.document().blocks()[1];
            assert!(b.is_table());
            assert_eq!((b.row_count(), b.column_count()), (2, 2));
            sound(&e);
            e.undo();
        }
    }
}

#[test]
fn a_selection_from_outside_to_outside_removes_the_table() {
    let mut e = ed(vec![para("above"), three(), para("below")]);
    e.set_selection(Selection::new(p(2, 2), p(0, 2)));
    assert!(e.delete_selection());
    assert_eq!(texts(&e), vec!["ablow"]);
    assert_eq!(caret(&e), p(0, 2));
    sound(&e);
    e.undo();
    assert_eq!(cells(&e, 1)[0], owned(&[&["a0", "b0", "c0"]])[0]);
    // Typing over it too.
    // Typing over it too (the paragraphs on both sides join, as they do
    // without a table between them).
    e.set_selection(Selection::new(p(0, 5), p(2, 0)));
    e.insert_text("x");
    assert_eq!(texts(&e), vec!["abovexbelow"]);
    sound(&e);
}

#[test]
fn a_range_from_a_tables_start_to_text_below_removes_the_table() {
    let mut e = ed(vec![para("above"), three(), para("below")]);
    e.set_selection(Selection::new(p(1, 0), p(2, 2)));
    e.delete_selection();
    assert_eq!(texts(&e), vec!["above", "low"]);
    sound(&e);
    // To the start of the paragraph below: the table goes, the paragraph
    // stays whole.
    let mut e = ed(vec![para("above"), three(), para("below")]);
    e.set_selection(Selection::new(p(1, 0), p(2, 0)));
    e.delete_selection();
    assert_eq!(texts(&e), vec!["above", "below"]);
    assert_eq!(caret(&e), p(1, 0));
    // From text above to the table's very end removes it too.
    let mut e = ed(vec![para("above"), three(), para("below")]);
    let end = e.document().blocks()[1].len();
    e.set_selection(Selection::new(p(0, 2), p(1, end)));
    e.delete_selection();
    assert_eq!(texts(&e), vec!["ab", "below"]);
    sound(&e);
}

#[test]
fn a_range_from_text_above_to_a_tables_start_leaves_the_table() {
    let mut e = ed(vec![para("above"), three(), para("below")]);
    e.set_selection(Selection::new(p(0, 2), p(1, 0)));
    e.delete_selection();
    assert_eq!(texts(&e)[0], "ab");
    assert_eq!(cells(&e, 1), grid(&three()));
    sound(&e);
    // From the start of a paragraph to the table's start: the paragraph
    // goes, the table stays.
    let mut e = ed(vec![para("above"), three()]);
    e.set_selection(Selection::new(p(0, 0), p(1, 0)));
    e.delete_selection();
    assert_eq!(e.document().block_count(), 1);
    assert_eq!(cells(&e, 0), grid(&three()));
    // From the table's end to text below: the table is not covered.
    let mut e = ed(vec![three(), para("below")]);
    let end = e.document().blocks()[0].len();
    e.set_selection(Selection::new(p(0, end), p(1, 2)));
    e.delete_selection();
    assert_eq!(cells(&e, 0), grid(&three()));
    assert_eq!(texts(&e)[1], "low");
    sound(&e);
}

#[test]
fn select_all_and_delete_empties_a_document_that_begins_and_ends_with_a_table() {
    for blocks in [
        vec![three(), para("middle"), three()],
        vec![three(), para("after")],
        vec![para("before"), three()],
        vec![three(), three()],
    ] {
        let mut e = ed(blocks);
        e.select_all();
        assert!(e.delete_selection());
        assert_eq!(e.document().block_count(), 1);
        assert!(!e.document().blocks()[0].is_table());
        assert!(e.document().blocks()[0].is_empty());
        sound(&e);
        // Cut and typing do the same.
        e.undo();
        e.select_all();
        e.cut();
        assert_eq!(e.document().block_count(), 1);
        e.undo();
        e.select_all();
        e.insert_text("x");
        assert_eq!(texts(&e), vec!["x"]);
        sound(&e);
    }
}

#[test]
fn select_all_in_a_document_that_is_one_table_empties_its_cells() {
    let mut e = ed(vec![three()]);
    e.select_all();
    assert_eq!(
        e.covered_cells(),
        Some((
            0,
            CellRect {
                rows: 0..3,
                columns: 0..3
            }
        ))
    );
    assert!(e.delete_selection());
    assert_eq!(e.document().block_count(), 1);
    assert_eq!(
        cells(&e, 0),
        owned(&[&["", "", ""], &["", "", ""], &["", "", ""]])
    );
    assert_eq!(caret(&e), p(0, 0));
    sound(&e);
    e.undo();
    // Typing over it types into the first cell.
    e.select_all();
    e.insert_text("x");
    assert_eq!(
        cells(&e, 0),
        owned(&[&["x", "", ""], &["", "", ""], &["", "", ""]])
    );
    // Select Table is the same rectangle.
    let mut e = ed(vec![para("p"), three()]);
    e.set_caret(at(&e, 1, 1, 1, 1));
    assert!(e.select_table());
    assert_eq!(e.covered_cells().unwrap().1.rows, 0..3);
    e.delete_selection();
    assert!(e.document().blocks()[1].is_table());
    assert!(!e.document().blocks()[1].has_text());
    sound(&e);
}

#[test]
fn a_range_that_only_touches_an_empty_one_by_one_table_leaves_it() {
    // From text above to its one position.
    let mut e = ed(vec![
        para("above"),
        Block::table(1, 1, false),
        para("below"),
    ]);
    e.set_selection(Selection::new(p(0, 2), p(1, 0)));
    assert!(e.delete_selection());
    assert_eq!(texts(&e)[0], "ab");
    assert!(e.document().blocks()[1].is_table());
    assert_eq!(texts(&e)[2], "below");
    sound(&e);
    // From it to text below.
    let mut e = ed(vec![
        para("above"),
        Block::table(1, 1, false),
        para("below"),
    ]);
    e.set_selection(Selection::new(p(1, 0), p(2, 2)));
    assert!(e.delete_selection());
    assert_eq!(texts(&e)[0], "above");
    assert!(e.document().blocks()[1].is_table());
    assert_eq!(texts(&e)[2], "low");
    sound(&e);
    // Nothing of it is covered either way.
    let mut e = ed(vec![
        para("above"),
        Block::table(1, 1, false),
        para("below"),
    ]);
    e.set_selection(Selection::new(p(0, 2), p(1, 0)));
    assert!(e.covered_tables().is_empty());
    e.set_selection(Selection::new(p(1, 0), p(2, 2)));
    assert!(e.covered_tables().is_empty());
    // Between the ends it is covered and goes.
    e.set_selection(Selection::new(p(0, 2), p(2, 2)));
    e.delete_selection();
    assert_eq!(texts(&e), vec!["ablow"]);
    // At the document's start it stays after Select All and Delete.
    let mut e = ed(vec![Block::table(1, 1, false), para("text")]);
    e.select_all();
    e.delete_selection();
    assert!(e.document().blocks()[0].is_table());
    sound(&e);
}

// ----- the selection across cells -----------------------------------------------------

#[test]
fn a_rectangle_is_formatted_cell_by_cell() {
    let mut e = ed(vec![three()]);
    // Down the middle column: the bytes between the ends run through c0,
    // a1, c1 and a2, which are not covered.
    cells_from(&mut e, 0, (0, 1), (2, 1));
    assert_eq!(
        e.covered_cells(),
        Some((
            0,
            CellRect {
                rows: 0..3,
                columns: 1..2
            }
        ))
    );
    assert!(e.toggle_bold());
    let b = &e.document().blocks()[0];
    for (cell, range) in b.cells() {
        let is_bold = b.attrs_at(range.start).unwrap().bold;
        assert_eq!(is_bold, cell.column == 1, "{cell:?}");
    }
    assert_eq!(e.format_state().bold, Toggle::On);
    // Toggled off again, and colour and links the same way.
    assert!(e.toggle_bold());
    e.set_highlight(Some(Highlight::Yellow));
    e.set_link("https://example.com");
    let b = &e.document().blocks()[0];
    for (cell, range) in b.cells() {
        let a = b.attrs_at(range.start).unwrap();
        assert!(!a.bold);
        assert_eq!(a.highlight.is_some(), cell.column == 1, "{cell:?}");
        assert_eq!(a.link.is_some(), cell.column == 1, "{cell:?}");
    }
    sound(&e);
    // Clear formatting over the rectangle leaves the other cells alone.
    let mut e = ed(vec![three()]);
    e.set_selection(Selection::new(p(0, 0), e.document().end()));
    e.toggle_italic();
    cells_from(&mut e, 0, (1, 0), (1, 2));
    e.clear_formatting();
    let b = &e.document().blocks()[0];
    for (cell, range) in b.cells() {
        assert_eq!(b.attrs_at(range.start).unwrap().italic, cell.row != 1);
    }
}

#[test]
fn a_comment_over_cells_anchors_in_each_cell() {
    let mut e = ed(vec![three()]);
    cells_from(&mut e, 0, (0, 1), (2, 1));
    let id = e.add_comment("this column", "Ann", 1).unwrap();
    let ranges = e.document().comment_ranges(id);
    assert_eq!(ranges.len(), 3);
    let b = &e.document().blocks()[0];
    for r in &ranges {
        let (cell, range) = b.cell_at(r.start.offset).unwrap();
        assert_eq!(cell.column, 1);
        assert_eq!((r.start.offset, r.end.offset), (range.start, range.end));
    }
    sound(&e);
    // One end outside: the text outside and the whole rows to the edge.
    let mut e = ed(vec![para("before"), three()]);
    let into = at(&e, 1, 0, 1, 1);
    e.set_selection(Selection::new(p(0, 3), into));
    let id = e.add_comment("rows", "Ann", 2).unwrap();
    // The anchor of the text above runs on into the first cell (one range
    // of the thread), and every cell of the first row is anchored, nothing
    // else of the table.
    let ranges = e.document().comment_ranges(id);
    assert_eq!(ranges[0].start, p(0, 3));
    let b = &e.document().blocks()[1];
    for (cell, range) in b.cells() {
        let anchored = b.attrs_at(range.start).unwrap().comments.contains(&id);
        assert_eq!(anchored, cell.row == 0, "{cell:?}");
        if cell.row == 0 {
            assert!(
                range
                    .clone()
                    .all(|o| o == range.end
                        || b.attrs_at(o).is_none_or(|a| a.comments.contains(&id)))
            );
        }
    }
    assert!(
        !e.document().blocks()[0]
            .attrs_at(2)
            .unwrap()
            .comments
            .contains(&id)
    );
    sound(&e);
}

#[test]
fn the_selected_text_and_the_count_of_a_rectangle_are_its_cells() {
    let mut e = ed(vec![table(&[
        &["one", "two words", "three"],
        &["four", "five", "six"],
        &["seven", "eight", "nine"],
    ])]);
    cells_from(&mut e, 0, (0, 1), (2, 1));
    assert_eq!(e.selected_text(), "two words\nfive\neight");
    let s = e.selection_stats();
    assert_eq!(s.words, 4);
    assert_eq!(s.characters, "two wordsfiveeight".len());
    assert_eq!(s.paragraphs, 1);
    cells_from(&mut e, 0, (1, 2), (0, 1));
    assert_eq!(e.selected_text(), "two words\tthree\nfive\tsix");
    assert_eq!(e.selection_stats().words, 5);
    // Inside one cell, as text.
    e.set_selection(Selection::new(at(&e, 0, 0, 1, 0), at(&e, 0, 0, 1, 3)));
    assert_eq!(e.selected_text(), "two");
    assert_eq!(e.selection_stats().words, 1);
    // Out of the table: the text and the rows to the edge.
    let mut e = ed(vec![para("alpha beta"), table(&[&["x", "y"], &["z", "w"]])]);
    let into = at(&e, 1, 0, 1, 0);
    e.set_selection(Selection::new(p(0, 6), into));
    assert_eq!(e.selected_text(), "beta\nx\ty");
    assert_eq!(e.selection_stats().words, 3);
    // Without a table nothing changes.
    let mut e = ed(vec![para("alpha beta"), para("gamma")]);
    e.set_selection(Selection::new(p(0, 6), p(1, 2)));
    assert_eq!(e.selected_text(), "beta\nga");
    assert_eq!(e.selection_stats().words, 2);
}

// ----- the clipboard -------------------------------------------------------------------

#[test]
fn copy_of_cells_is_a_table_of_those_cells() {
    let mut t = three();
    t.set_column_widths(Some(&[200, 300, 500]));
    t.set_column_align(2..3, Alignment::Right);
    t.set_header(true);
    let mut e = ed(vec![t]);
    cells_from(&mut e, 0, (0, 1), (1, 2));
    let f = e.copy();
    assert_eq!(f.blocks().len(), 1);
    let c = &f.blocks()[0];
    assert_eq!(grid(c), owned(&[&["b0", "c0"], &["b1", "c1"]]));
    let ct = c.as_table().unwrap();
    assert_eq!(&*ct.widths(), &[375, 625]);
    assert_eq!(ct.aligns(), &[Alignment::Left, Alignment::Right]);
    assert!(ct.header(), "the first row is among them");
    assert_eq!(f.to_plain_text(), "b0\tc0\nb1\tc1");
    assert!(!f.is_inline());
    c.check().unwrap();
    // A rectangle without the first row has no header; a table without
    // widths set gives none.
    let mut e = ed(vec![three()]);
    cells_from(&mut e, 0, (1, 0), (2, 0));
    let f = e.copy();
    let ct = f.blocks()[0].as_table().unwrap();
    assert!(!ct.widths_set());
    assert_eq!(grid(&f.blocks()[0]), owned(&[&["a1"], &["a2"]]));
    // Copied inside one cell it is text.
    e.set_selection(Selection::new(at(&e, 0, 1, 1, 0), at(&e, 0, 1, 1, 2)));
    let f = e.copy();
    assert!(f.is_inline());
    assert_eq!(f.to_plain_text(), "b1");
    // Running out of the table: the text and a table of the rows.
    let mut e = ed(vec![three(), para("after")]);
    let from = at(&e, 0, 2, 1, 1);
    e.set_selection(Selection::new(from, p(1, 3)));
    let f = e.copy();
    assert_eq!(f.blocks().len(), 2);
    assert_eq!(grid(&f.blocks()[0]), owned(&[&["a2", "b2", "c2"]]));
    assert_eq!(f.blocks()[1].text(), "aft");
    // Cut empties exactly those cells.
    let mut e = ed(vec![three()]);
    cells_from(&mut e, 0, (0, 1), (1, 2));
    e.cut();
    assert_eq!(
        cells(&e, 0),
        owned(&[&["a0", "", ""], &["a1", "", ""], &["a2", "b2", "c2"]])
    );
}

#[test]
fn pasting_tab_separated_text_fills_and_grows_the_grid() {
    let mut e = ed(vec![table(&[&["a", "b"], &["c", "d"]]), para("after")]);
    e.set_caret(at(&e, 0, 1, 1, 0));
    assert!(e.paste_plain_text("1\t2\t3\n4\t5\t6\n"));
    assert_eq!(
        cells(&e, 0),
        owned(&[
            &["a", "b", "", ""],
            &["c", "1", "2", "3"],
            &["", "4", "5", "6"],
        ])
    );
    assert_eq!(caret(&e), end_of(&e, 0, 2, 3));
    assert_eq!(texts(&e)[1], "after");
    assert_eq!(e.undo_depth(), 1);
    sound(&e);
    e.undo();
    assert_eq!(cells(&e, 0), owned(&[&["a", "b"], &["c", "d"]]));
    // The same text as a fragment (what the clipboard of another app
    // gives), with formatting where it has some.
    e.set_caret(at(&e, 0, 0, 0, 0));
    let f = Fragment::new(vec![
        Block::paragraph("")
            .with_span("x", bold())
            .with_span("\ty", InlineAttrs::default()),
        para("z"),
    ]);
    assert!(e.paste(&f));
    assert_eq!(cells(&e, 0), owned(&[&["x", "y"], &["z", "d"]]));
    assert!(e.document().blocks()[0].attrs_at(0).unwrap().bold);
    sound(&e);
    // Ragged rows: the shorter ones leave the cells past them as they were.
    let mut e = ed(vec![table(&[&["a", "b", "c"]])]);
    e.set_caret(p(0, 0));
    e.paste_plain_text("1\t2\n3");
    assert_eq!(cells(&e, 0), owned(&[&["1", "2", "c"], &["3", "", ""]]));
    // Outside a table tab-separated text stays text.
    let mut e = ed(vec![para("")]);
    e.paste_plain_text("1\t2\n3\t4");
    assert_eq!(texts(&e), vec!["1\t2", "3\t4"]);
    assert!(e.document().blocks().iter().all(|b| !b.is_table()));
    // In a cell, text without a tab goes in as text.
    let mut e = ed(vec![table(&[&["a", "b"]])]);
    e.set_caret(end_of(&e, 0, 0, 0));
    e.paste_plain_text("x\ny");
    assert_eq!(cells(&e, 0), owned(&[&["ax\ny", "b"]]));
    sound(&e);
}

#[test]
fn pasting_copied_cells_outside_a_table_inserts_a_table_block() {
    let mut e = ed(vec![three(), para("left right"), para("")]);
    cells_from(&mut e, 0, (1, 1), (2, 2));
    let f = e.copy();
    // In the middle of a paragraph: split around the table, the caret at
    // the text after it.
    e.set_caret(p(1, 5));
    assert!(e.paste(&f));
    assert_eq!(texts(&e)[1], "left ");
    assert_eq!(cells(&e, 2), owned(&[&["b1", "c1"], &["b2", "c2"]]));
    assert_eq!(texts(&e)[3], "right");
    assert_eq!(caret(&e), p(3, 0));
    sound(&e);
    // In an empty paragraph.
    let last = e.document().block_count() - 1;
    e.set_caret(p(last, 0));
    e.paste(&f);
    assert!(e.document().blocks()[last].is_table());
    sound(&e);
    // At a paragraph's start the table goes before it.
    let mut e = ed(vec![para("text")]);
    e.paste(&f);
    assert!(e.document().blocks()[0].is_table());
    assert_eq!(texts(&e)[1], "text");
    sound(&e);
}

#[test]
fn pasting_copied_cells_into_a_paragraph_never_puts_a_separator_in_it() {
    let mut src = ed(vec![para("intro"), three(), para("outro")]);
    let mut fragments = Vec::new();
    cells_from(&mut src, 1, (0, 0), (1, 1));
    fragments.push(src.copy());
    let into = at(&src, 1, 1, 1, 1);
    src.set_selection(Selection::new(p(0, 2), into));
    fragments.push(src.copy());
    let from = at(&src, 1, 2, 0, 1);
    src.set_selection(Selection::new(from, p(2, 3)));
    fragments.push(src.copy());
    src.select_all();
    fragments.push(src.copy());
    for f in &fragments {
        for offset in [0, 2, 4] {
            let mut e = ed(vec![para("abcd"), kb(BlockKind::heading(2), "head")]);
            e.set_caret(p(0, offset));
            e.paste(f);
            sound(&e);
            let mut e = ed(vec![para("abcd")]);
            e.set_caret(p(0, offset));
            e.paste_plain_text(&f.to_plain_text());
            sound(&e);
            let mut e = ed(vec![kb(BlockKind::code(), "code")]);
            e.set_caret(p(0, offset));
            e.paste(f);
            sound(&e);
        }
    }
}

#[test]
fn a_pasted_table_is_never_cut() {
    // Into a cell near the column limit: what does not fit is joined into
    // the last column, and the app can tell beforehand.
    let mut e = ed(vec![Block::table(1, MAX_COLUMNS - 1, false)]);
    let end = e.document().end();
    e.set_caret(end);
    let f = Fragment::new(vec![table(&[&["p", "q", "r"], &["s", "t", "u"]])]);
    assert!(e.paste_overflows_table(&f));
    assert!(e.paste(&f));
    let b = &e.document().blocks()[0];
    assert_eq!(b.column_count(), MAX_COLUMNS);
    assert_eq!(b.row_count(), 2);
    let g = grid(b);
    assert_eq!(g[0][MAX_COLUMNS - 2], "p");
    assert_eq!(g[0][MAX_COLUMNS - 1], "q r");
    assert_eq!(g[1][MAX_COLUMNS - 1], "t u");
    sound(&e);
    // One that fits is not said to overflow.
    let mut e = ed(vec![table(&[&["a"]])]);
    assert!(!e.paste_overflows_table(&f));
    assert!(!e.paste_overflows_table(&Fragment::from_plain_text("no tab")));
    e.paste(&f);
    assert_eq!(cells(&e, 0), owned(&[&["p", "q", "r"], &["s", "t", "u"]]));
    // Outside a table a table goes in whole, past the limit of rows too
    // (the limits are on making, not on keeping).
    let rows: Vec<Vec<Block>> = (0..MAX_ROWS + 5)
        .map(|i| vec![para(&i.to_string()), para("x")])
        .collect();
    let big = Block::table_with_cells(Table::new(2, true), rows);
    let mut e = ed(vec![para("ab")]);
    e.set_caret(p(0, 1));
    e.paste(&Fragment::new(vec![big.clone()]));
    let pasted = &e.document().blocks()[1];
    assert_eq!(pasted.row_count(), MAX_ROWS + 5);
    assert_eq!(grid(pasted), grid(&big));
    sound(&e);
}

#[test]
fn a_paste_of_text_over_a_rectangle_empties_it_and_fills_the_first_cell() {
    let mut e = ed(vec![three()]);
    cells_from(&mut e, 0, (2, 2), (0, 1));
    assert!(e.paste(&Fragment::from_plain_text("new")));
    assert_eq!(
        cells(&e, 0),
        owned(&[&["a0", "new", ""], &["a1", "", ""], &["a2", "", ""]])
    );
    assert_eq!(caret(&e), end_of(&e, 0, 0, 1));
    assert_eq!(e.undo_depth(), 1, "one step");
    sound(&e);
    e.undo();
    // Several lines are running text in that cell; plain text the same.
    cells_from(&mut e, 0, (0, 1), (1, 2));
    e.paste(&Fragment::from_plain_text("x\ny"));
    assert_eq!(
        cells(&e, 0),
        owned(&[&["a0", "x\ny", ""], &["a1", "", ""], &["a2", "b2", "c2"]])
    );
    e.undo();
    cells_from(&mut e, 0, (0, 1), (1, 2));
    e.paste_plain_text("w");
    assert_eq!(
        cells(&e, 0),
        owned(&[&["a0", "w", ""], &["a1", "", ""], &["a2", "b2", "c2"]])
    );
    // Over rows that run out of the table: the rows emptied, the text
    // outside deleted, the paste in the first covered cell.
    let mut e = ed(vec![three(), para("after")]);
    let from = at(&e, 0, 1, 2, 1);
    e.set_selection(Selection::new(from, p(1, 2)));
    e.paste(&Fragment::from_plain_text("v"));
    assert_eq!(
        cells(&e, 0),
        owned(&[&["a0", "b0", "c0"], &["v", "", ""], &["", "", ""]])
    );
    assert_eq!(texts(&e)[1], "ter");
    sound(&e);
}

#[test]
fn a_paste_of_a_smaller_table_over_a_rectangle_leaves_the_rest_empty() {
    let mut e = ed(vec![three()]);
    cells_from(&mut e, 0, (0, 0), (1, 2));
    let f = Fragment::new(vec![table(&[&["p", "q"]])]);
    assert!(e.paste(&f));
    assert_eq!(
        cells(&e, 0),
        owned(&[&["p", "q", ""], &["", "", ""], &["a2", "b2", "c2"]])
    );
    assert_eq!(caret(&e), end_of(&e, 0, 0, 1));
    sound(&e);
    // Tab-separated text over a rectangle the same.
    let mut e = ed(vec![three()]);
    cells_from(&mut e, 0, (1, 1), (2, 2));
    e.paste_plain_text("1");
    assert_eq!(
        cells(&e, 0),
        owned(&[&["a0", "b0", "c0"], &["a1", "1", ""], &["a2", "", ""]])
    );
    e.undo();
    cells_from(&mut e, 0, (1, 1), (2, 2));
    e.paste_plain_text("1\t2");
    assert_eq!(
        cells(&e, 0),
        owned(&[&["a0", "b0", "c0"], &["a1", "1", "2"], &["a2", "", ""]])
    );
    sound(&e);
}

// ----- block commands over a table ------------------------------------------------------

#[test]
fn turn_into_code_over_a_selection_with_a_table_leaves_the_table() {
    for (blocks, table_at, count) in [
        (vec![three(), para("p"), para("q")], 0, 2),
        (vec![para("p"), three(), para("q")], 1, 3),
        (vec![para("p"), para("q"), three()], 1, 2),
    ] {
        let mut e = ed(blocks);
        e.select_all();
        assert!(e.set_block_kind(BlockKind::code()));
        assert_eq!(e.document().block_count(), count);
        assert_eq!(cells(&e, table_at), grid(&three()));
        for (i, b) in e.document().blocks().iter().enumerate() {
            assert_eq!(b.is_table(), i == table_at, "{i}");
            if i != table_at {
                assert!(b.kind().is_code());
            }
        }
        sound(&e);
        // And back: the table again stays as it is.
        e.select_all();
        e.set_block_kind(BlockKind::Paragraph);
        assert!(e.document().blocks().iter().any(|b| b.is_table()));
        sound(&e);
    }
    // With the caret in a table nothing turns.
    let mut e = ed(vec![three()]);
    e.set_caret(at(&e, 0, 1, 1, 1));
    assert!(!e.set_block_kind(BlockKind::heading(1)));
    assert_eq!(e.undo_depth(), 0);
}

#[test]
fn recasing_across_cells_keeps_each_cells_text() {
    let mut e = ed(vec![
        para("x"),
        table(&[&["abc", "déf", "ghi"], &["jk", "", "l"]]),
    ]);
    e.document().blocks()[1].check().unwrap();
    let len = e.document().blocks()[1].len();
    // Three cells of the first row, as the flat text gives them.
    let first_row_end = end_of(&e, 1, 0, 2);
    let flat = e.document().text_in(TextRange::new(p(1, 0), first_row_end));
    assert_eq!(flat, "abc\tdéf\tghi");
    assert!(e.replace_range(TextRange::new(p(1, 0), first_row_end), &flat.to_uppercase()));
    assert_eq!(
        cells(&e, 1),
        owned(&[&["ABC", "DÉF", "GHI"], &["jk", "", "l"]])
    );
    // The whole table, rows and an empty cell among them.
    let all = e.document().text_in(TextRange::in_block(1, 0, len));
    assert!(e.replace_range(TextRange::in_block(1, 0, len), &all.to_lowercase()));
    assert_eq!(
        cells(&e, 1),
        owned(&[&["abc", "déf", "ghi"], &["jk", "", "l"]])
    );
    sound(&e);
    // A change of length across cells is refused, and nothing changes;
    // the sentence a caller would show exists.
    let mut e = ed(vec![table(&[&["straße", "x"]])]);
    let len = e.document().blocks()[0].len();
    let flat = e.document().text_in(TextRange::in_block(0, 0, len));
    assert!(!e.replace_range(TextRange::in_block(0, 0, len), &flat.to_uppercase()));
    assert_eq!(cells(&e, 0), owned(&[&["straße", "x"]]));
    assert_eq!(e.undo_depth(), 0);
    assert!(!ACROSS_CELLS.is_empty());
    // Cell by cell it goes, each cell taking its own length.
    let pieces = e.document().blocks()[0].cell_pieces(0..len);
    for r in pieces.into_iter().rev() {
        let t = e.document().blocks()[0].text()[r.clone()].to_uppercase();
        assert!(e.replace_range(TextRange::in_block(0, r.start, r.end), &t));
    }
    assert_eq!(cells(&e, 0), owned(&[&["STRASSE", "X"]]));
    sound(&e);
    // Over a paragraph, a table and a paragraph: block by block, each cell
    // keeping its text and its line breaks; one that does not line up is
    // refused.
    let mut e = ed(vec![
        para("one"),
        table(&[&["a\nb", "c"], &["d", "e"]]),
        para("two"),
    ]);
    let all = TextRange::new(p(0, 0), p(2, 3));
    let flat = e.document().text_in(all);
    assert!(e.replace_range(all, &flat.to_uppercase()));
    assert_eq!(texts(&e)[0], "ONE");
    assert_eq!(cells(&e, 1), owned(&[&["A\nB", "C"], &["D", "E"]]));
    assert_eq!(texts(&e)[2], "TWO");
    assert_eq!(e.undo_depth(), 1);
    sound(&e);
    assert!(!e.replace_range(all, "short"));
    assert_eq!(cells(&e, 1), owned(&[&["A\nB", "C"], &["D", "E"]]));
}

#[test]
fn typing_at_a_cell_start_takes_that_cells_formatting() {
    let t = Block::table_with_cells(
        Table::new(2, false),
        vec![vec![
            Block::paragraph("").with_span("ab", bold()),
            Block::paragraph("").with_span("cd", italic()),
        ]],
    );
    let mut e = ed(vec![t]);
    e.set_caret(at(&e, 0, 0, 1, 0));
    let a = e.current_attrs();
    assert!(a.italic && !a.bold, "{a:?}");
    e.insert_text("x");
    let b = &e.document().blocks()[0];
    let x = b.cell_range(Cell::new(0, 1)).unwrap().start;
    let ax = b.attrs_at(x).unwrap();
    assert!(ax.italic && !ax.bold);
    // At the end of the first cell, the first cell's.
    e.set_caret(end_of(&e, 0, 0, 0));
    let a = e.current_attrs();
    assert!(a.bold && !a.italic);
    // In an empty cell after a formatted one: nothing of the cell before.
    let t = Block::table_with_cells(
        Table::new(2, false),
        vec![vec![Block::paragraph("").with_span("ab", bold()), para("")]],
    );
    let mut e = ed(vec![t]);
    e.set_caret(at(&e, 0, 0, 1, 0));
    assert!(!e.current_attrs().bold);
    // At the very start of a table, the first cell's.
    e.set_caret(p(0, 0));
    assert!(e.current_attrs().bold);
    sound(&e);
}

// ----- the shape commands -----------------------------------------------------------------

#[test]
fn every_shape_command_is_one_undo_step() {
    type Command = fn(&mut EditorState) -> bool;
    let commands: Vec<(&str, Command)> = vec![
        ("insert rows above", |e| e.insert_rows_above()),
        ("insert rows below", |e| e.insert_rows_below()),
        ("insert columns left", |e| e.insert_columns_left()),
        ("insert columns right", |e| e.insert_columns_right()),
        ("delete rows", |e| e.delete_rows()),
        ("delete columns", |e| e.delete_columns()),
        ("delete table", |e| e.delete_table()),
        ("header row", |e| e.toggle_header_row()),
        ("wider column", |e| e.widen_column()),
        ("narrower column", |e| e.narrow_column()),
        ("set widths", |e| {
            e.set_column_widths(1, Some(&[500, 250, 250]))
        }),
        ("align column", |e| e.set_alignment(Alignment::Center)),
        ("move rows up", |e| e.move_blocks_up()),
        ("move rows down", |e| e.move_blocks_down()),
        ("paragraph above", |e| e.paragraph_above_table()),
        ("paragraph below", |e| e.paragraph_below_table()),
        ("page break", |e| e.insert_page_break()),
        ("insert table", |e| e.insert_table()),
    ];
    for (name, command) in commands {
        for rect in [false, true] {
            let mut e = ed(vec![para("above"), three(), para("below")]);
            if rect {
                cells_from(&mut e, 1, (1, 1), (1, 2));
            } else {
                e.set_caret(at(&e, 1, 1, 1, 1));
            }
            let before = e.document().clone();
            assert!(command(&mut e), "{name} changed nothing");
            assert_eq!(e.undo_depth(), 1, "{name}");
            sound(&e);
            assert!(e.undo());
            assert_eq!(e.document(), &before, "{name}");
            assert!(e.redo());
            sound(&e);
        }
    }
    // Equal widths once widths are set, and tab in the last cell.
    let mut e = ed(vec![three()]);
    e.set_caret(at(&e, 0, 1, 1, 0));
    e.widen_column();
    e.break_undo_group();
    assert!(e.equal_column_widths());
    assert_eq!(e.undo_depth(), 2);
    let end = e.document().end();
    e.set_caret(end);
    assert!(e.indent());
    assert_eq!(e.undo_depth(), 3);
    // Outside a table each command does nothing.
    let mut e = ed(vec![para("text")]);
    assert!(e.table_at_caret().is_none());
    assert!(!e.insert_rows_above());
    assert!(!e.insert_columns_right());
    assert!(!e.delete_rows());
    assert!(!e.delete_columns());
    assert!(!e.delete_table());
    assert!(!e.toggle_header_row());
    assert!(!e.widen_column());
    assert!(!e.narrow_column());
    assert!(!e.equal_column_widths());
    assert!(!e.select_table());
    assert!(!e.paragraph_above_table());
    assert!(!e.paragraph_below_table());
    assert!(!e.next_cell());
    assert!(!e.previous_cell());
    assert!(!e.set_column_widths(0, None));
    assert_eq!(e.undo_depth(), 0);
}

#[test]
fn the_shape_commands_act_on_the_covered_rows_and_columns() {
    // Insert as many rows as are covered, the caret in the first new one.
    let mut e = ed(vec![three()]);
    cells_from(&mut e, 0, (0, 1), (1, 1));
    assert!(e.insert_rows_below());
    assert_eq!(e.document().blocks()[0].row_count(), 5);
    assert_eq!(e.table_at_caret(), Some((0, Cell::new(2, 1))));
    assert_eq!(cells(&e, 0)[4], vec!["a2", "b2", "c2"]);
    e.undo();
    e.set_caret(at(&e, 0, 1, 2, 0));
    assert!(e.insert_columns_left());
    assert_eq!(e.document().blocks()[0].column_count(), 4);
    assert_eq!(e.table_at_caret(), Some((0, Cell::new(1, 2))));
    assert_eq!(cells(&e, 0)[1], vec!["a1", "b1", "", "c1"]);
    e.undo();
    // Delete the covered rows; every row deletes the table.
    cells_from(&mut e, 0, (0, 0), (1, 0));
    assert!(e.delete_rows());
    assert_eq!(cells(&e, 0), owned(&[&["a2", "b2", "c2"]]));
    assert_eq!(caret(&e), at(&e, 0, 0, 0, 0));
    assert!(e.delete_rows());
    assert_eq!(e.document().block_count(), 1);
    assert!(!e.document().blocks()[0].is_table());
    sound(&e);
    // Delete columns.
    let mut e = ed(vec![para("p"), three()]);
    cells_from(&mut e, 1, (0, 1), (0, 2));
    assert!(e.delete_columns());
    assert_eq!(cells(&e, 1), owned(&[&["a0"], &["a1"], &["a2"]]));
    assert_eq!(caret(&e), at(&e, 1, 0, 0, 0));
    assert!(e.delete_columns());
    assert_eq!(texts(&e), vec!["p"]);
    assert_eq!(caret(&e), p(0, 1));
    // Limits: no row past MAX_ROWS, no column past MAX_COLUMNS.
    let mut e = ed(vec![Block::table(1, MAX_COLUMNS, false)]);
    assert!(!e.insert_columns_right());
    assert!(e.insert_rows_below());
    // Header row.
    assert!(e.toggle_header_row());
    assert!(e.document().blocks()[0].as_table().unwrap().header());
    assert!(e.toggle_header_row());
    assert!(!e.document().blocks()[0].as_table().unwrap().header());
    // Paragraphs above and below.
    let mut e = ed(vec![three()]);
    e.set_caret(at(&e, 0, 1, 1, 0));
    assert!(e.paragraph_above_table());
    assert_eq!(caret(&e), p(0, 0));
    e.set_caret(p(1, 3));
    assert!(e.paragraph_below_table());
    assert_eq!(caret(&e), p(2, 0));
    assert_eq!(e.document().block_count(), 3);
    sound(&e);
}

#[test]
fn rows_move_with_alt_up_and_alt_down_and_a_whole_table_as_a_block() {
    let mut e = ed(vec![para("above"), three(), para("below")]);
    let caret_at = at(&e, 1, 1, 1, 1);
    e.set_caret(caret_at);
    assert!(e.move_blocks_up());
    assert_eq!(
        cells(&e, 1),
        owned(&[
            &["a1", "b1", "c1"],
            &["a0", "b0", "c0"],
            &["a2", "b2", "c2"]
        ])
    );
    assert_eq!(caret(&e), at(&e, 1, 0, 1, 1), "the caret goes with its row");
    assert!(!e.move_blocks_up(), "the first row goes no higher");
    assert_eq!(texts(&e)[0], "above");
    // Two covered rows down.
    cells_from(&mut e, 1, (0, 0), (1, 2));
    assert!(e.move_blocks_down());
    assert_eq!(
        cells(&e, 1),
        owned(&[
            &["a2", "b2", "c2"],
            &["a1", "b1", "c1"],
            &["a0", "b0", "c0"]
        ])
    );
    assert_eq!(e.covered_cells().unwrap().1.rows, 1..3);
    assert!(!e.move_blocks_down());
    sound(&e);
    // Every row covered: the table moves as a block.
    e.select_table();
    assert!(e.move_blocks_up());
    assert!(e.document().blocks()[0].is_table());
    assert_eq!(texts(&e)[1], "above");
    sound(&e);
}

#[test]
fn the_alignment_commands_align_the_covered_columns() {
    let mut e = ed(vec![para("p"), three()]);
    e.set_caret(at(&e, 1, 0, 1, 0));
    assert!(e.set_alignment(Alignment::Right));
    let t = e.document().blocks()[1].as_table().unwrap();
    assert_eq!(
        t.aligns(),
        &[Alignment::Left, Alignment::Right, Alignment::Left]
    );
    assert_eq!(e.format_state().alignment, Choice::Same(Alignment::Right));
    // Justified: nothing in a table.
    assert!(!e.set_alignment(Alignment::Justify));
    // A rectangle of two columns.
    cells_from(&mut e, 1, (0, 1), (2, 2));
    assert!(e.set_alignment(Alignment::Center));
    let t = e.document().blocks()[1].as_table().unwrap();
    assert_eq!(
        t.aligns(),
        &[Alignment::Left, Alignment::Center, Alignment::Center]
    );
    // The block itself stays flush left, and a paragraph with it aligns.
    e.set_selection(Selection::new(p(0, 0), e.document().end()));
    assert!(e.set_alignment(Alignment::Right));
    assert_eq!(e.document().blocks()[0].alignment(), Alignment::Right);
    assert_eq!(e.document().blocks()[1].alignment(), Alignment::Left);
    let t = e.document().blocks()[1].as_table().unwrap();
    assert!(t.aligns().iter().all(|a| *a == Alignment::Right));
    sound(&e);
}

#[test]
fn wider_narrower_and_equal_column_widths() {
    let mut e = ed(vec![table(&[&["a", "b", "c", "d"]])]);
    e.set_caret(p(0, 0));
    assert!(!widths_set(&e, 0));
    // Wider: from the equal shares, 5 % taken from the others.
    assert!(e.widen_column());
    assert!(widths_set(&e, 0));
    let w = widths(&e, 0);
    assert_eq!(w[0], 300);
    assert_eq!(w.iter().map(|w| u32::from(*w)).sum::<u32>(), 1000);
    // Narrower: 5 % given back.
    assert!(e.narrow_column());
    assert_eq!(widths(&e, 0)[0], 250);
    // To the limits.
    while e.widen_column() {}
    assert_eq!(
        widths(&e, 0),
        vec![
            1000 - 3 * MIN_COLUMN_WIDTH,
            MIN_COLUMN_WIDTH,
            MIN_COLUMN_WIDTH,
            MIN_COLUMN_WIDTH
        ]
    );
    assert!(!e.widen_column());
    while e.narrow_column() {}
    assert_eq!(widths(&e, 0)[0], MIN_COLUMN_WIDTH);
    assert!(!e.narrow_column());
    e.document().blocks()[0].check().unwrap();
    // Equal: the widths set are removed; a second time nothing.
    assert!(e.equal_column_widths());
    assert!(!widths_set(&e, 0));
    assert_eq!(widths(&e, 0), vec![250, 250, 250, 250]);
    assert!(!e.equal_column_widths());
    // Covered columns each grow by a step.
    let mut e = ed(vec![table(&[&["a", "b", "c", "d"]])]);
    cells_from(&mut e, 0, (0, 1), (0, 2));
    assert!(e.widen_column());
    let w = widths(&e, 0);
    assert_eq!((w[1], w[2]), (300, 300));
    assert_eq!(w.iter().map(|w| u32::from(*w)).sum::<u32>(), 1000);
    // Every column covered: there is nothing to take from.
    e.select_table();
    assert!(!e.widen_column());
    // Widths set directly (a dragged border), rescaled when invalid.
    assert!(e.set_column_widths(0, Some(&[100, 200, 300, 400])));
    assert_eq!(widths(&e, 0), vec![100, 200, 300, 400]);
    assert!(!e.set_column_widths(0, Some(&[100, 200, 300, 400])));
    assert!(e.set_column_widths(0, Some(&[1, 1, 1, 1])));
    assert_eq!(widths(&e, 0), vec![250, 250, 250, 250]);
    assert!(widths_set(&e, 0));
    sound(&e);
}

#[test]
fn a_new_column_takes_an_equal_share_of_set_widths() {
    let mut e = ed(vec![table(&[&["a", "b"]])]);
    e.set_column_widths(0, Some(&[700, 300]));
    e.set_caret(end_of(&e, 0, 0, 1));
    assert!(e.insert_columns_right());
    let w = widths(&e, 0);
    assert_eq!(w.len(), 3);
    assert!((333..=334).contains(&w[2]), "{w:?}");
    // The others gave way in proportion: 7 to 3 still.
    assert!(
        (w[0] as f32 / w[1] as f32 - 7.0 / 3.0).abs() < 0.02,
        "{w:?}"
    );
    assert_eq!(w.iter().map(|w| u32::from(*w)).sum::<u32>(), 1000);
    // A removed column's share goes to the others in proportion.
    e.set_caret(at(&e, 0, 0, 2, 0));
    assert!(e.delete_columns());
    let w = widths(&e, 0);
    assert_eq!(w.iter().map(|w| u32::from(*w)).sum::<u32>(), 1000);
    assert!(
        (w[0] as f32 / w[1] as f32 - 7.0 / 3.0).abs() < 0.02,
        "{w:?}"
    );
    // A table without widths set stays without.
    let mut e = ed(vec![table(&[&["a", "b"]])]);
    e.set_caret(p(0, 0));
    e.insert_columns_left();
    assert!(!widths_set(&e, 0));
    assert_eq!(widths(&e, 0), vec![333, 333, 334]);
    // And the widths are kept through rows added, moved and removed.
    let mut e = ed(vec![three()]);
    e.set_column_widths(0, Some(&[200, 300, 500]));
    e.set_caret(at(&e, 0, 1, 0, 0));
    e.insert_rows_above();
    e.move_blocks_down();
    e.delete_rows();
    e.next_cell();
    assert_eq!(widths(&e, 0), vec![200, 300, 500]);
    sound(&e);
}

// ----- making a table -----------------------------------------------------------------------

#[test]
fn inserting_a_table_last_keeps_a_paragraph_after_it() {
    let mut e = ed(vec![para("text")]);
    e.set_caret(p(0, 4));
    assert!(e.insert_table());
    assert_eq!(e.document().block_count(), 3);
    let t = &e.document().blocks()[1];
    assert_eq!((t.row_count(), t.column_count()), (3, 3));
    assert!(t.as_table().unwrap().header());
    assert!(!t.as_table().unwrap().widths_set());
    assert_eq!(e.document().blocks()[2].kind(), &BlockKind::Paragraph);
    assert!(e.document().blocks()[2].is_empty());
    assert_eq!(caret(&e), p(1, 0));
    assert_eq!(e.undo_depth(), 1);
    sound(&e);
    // An empty paragraph becomes the table, and one follows it.
    let mut e = ed(vec![para("")]);
    assert!(e.insert_table());
    assert_eq!(e.document().block_count(), 2);
    assert!(e.document().blocks()[0].is_table());
    assert!(e.document().blocks()[1].is_empty());
    // An empty paragraph with text after it: no extra paragraph.
    let mut e = ed(vec![para(""), para("after")]);
    e.insert_table();
    assert_eq!(e.document().block_count(), 2);
    // In a table: below it, never inside.
    let mut e = ed(vec![three()]);
    e.set_caret(at(&e, 0, 1, 1, 1));
    e.insert_table();
    assert_eq!(e.document().block_count(), 3);
    assert_eq!(cells(&e, 0), grid(&three()));
    assert!(e.document().blocks()[1].is_table());
    assert_eq!(caret(&e), p(1, 0));
    sound(&e);
}

#[test]
fn a_divider_or_image_inserted_in_a_table_goes_below_it() {
    let mut e = ed(vec![three(), para("after")]);
    e.set_caret(at(&e, 0, 1, 1, 1));
    assert!(e.insert_divider());
    assert_eq!(e.document().blocks()[1].kind(), &BlockKind::Divider);
    assert_eq!(cells(&e, 0), grid(&three()));
    assert_eq!(caret(&e), p(2, 0));
    sound(&e);
    let mut e = ed(vec![three(), para("after")]);
    e.set_caret(at(&e, 0, 1, 1, 1));
    let image = pic().as_image().unwrap().clone();
    assert!(e.insert_image(image, Alignment::Center));
    assert!(e.document().blocks()[1].as_image().is_some());
    assert_eq!(cells(&e, 0), grid(&three()));
    assert_eq!(texts(&e)[2], "after");
    assert!(e.selected_image().is_some());
    sound(&e);
    // Pasted too.
    let mut e = ed(vec![three()]);
    e.set_caret(at(&e, 0, 2, 2, 1));
    e.paste(&Fragment::new(vec![pic()]));
    assert!(e.document().blocks()[1].as_image().is_some());
    assert_eq!(cells(&e, 0), grid(&three()));
}

#[test]
fn page_break_in_a_table_makes_a_paragraph_below_and_twice_a_page_break_below() {
    let mut e = ed(vec![three(), para("after")]);
    e.set_caret(at(&e, 0, 1, 1, 1));
    // The first press: an empty paragraph below the table, the caret in it.
    assert!(e.insert_page_break());
    assert_eq!(e.document().block_count(), 3);
    assert_eq!(e.document().blocks()[1].kind(), &BlockKind::Paragraph);
    assert!(e.document().blocks()[1].is_empty());
    assert_eq!(caret(&e), p(1, 0));
    assert_eq!(cells(&e, 0), grid(&three()));
    // The second, in that paragraph: it becomes the page break, straight
    // below the table, the caret in the paragraph after it.
    assert!(e.insert_page_break());
    assert_eq!(e.document().blocks()[1].kind(), &BlockKind::PageBreak);
    assert!(e.document().blocks()[0].is_table());
    let c = caret(&e);
    assert!(c.block > 1);
    assert_eq!(e.document().blocks()[c.block].kind(), &BlockKind::Paragraph);
    assert_eq!(texts(&e).last().unwrap(), "after");
    assert!(
        e.document()
            .blocks()
            .iter()
            .all(|b| !(b.is_table() && b.text().contains('\u{0C}')))
    );
    sound(&e);
}

// ----- what the check of the first attempt found --------------------------------------

#[test]
fn a_quote_and_dashes_at_a_cells_start_act_as_at_a_blocks_start() {
    // A quote at the start of every cell opens (3.3), the first one and
    // those after a separator alike, as it does in a paragraph.
    for (row, column) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let mut e = ed(vec![table(&[&["", ""], &["", ""]])]);
        e.set_caret(at(&e, 0, row, column, 0));
        typ(&mut e, "\"");
        assert_eq!(
            cells(&e, 0)[row][column],
            "\u{201C}",
            "cell ({row}, {column})"
        );
        typ(&mut e, "a\"");
        assert_eq!(
            cells(&e, 0)[row][column],
            "\u{201C}a\u{201D}",
            "cell ({row}, {column})"
        );
        typ(&mut e, " '");
        assert_eq!(cells(&e, 0)[row][column], "\u{201C}a\u{201D} \u{2018}");
        sound(&e);
    }
    // After text in the cell before, too: the separator is a cell's edge.
    let mut e = ed(vec![table(&[&["a", ""]])]);
    e.set_caret(at(&e, 0, 0, 1, 0));
    typ(&mut e, "'");
    assert_eq!(cells(&e, 0), owned(&[&["a", "\u{2018}"]]));
    // `--` at a cell's start waits for the next character, as at a block's
    // start, in every cell.
    for column in [0, 1] {
        let mut e = ed(vec![table(&[&["", ""]])]);
        e.set_caret(at(&e, 0, 0, column, 0));
        typ(&mut e, "--");
        assert_eq!(cells(&e, 0)[0][column], "--", "column {column}");
        typ(&mut e, " x");
        assert_eq!(cells(&e, 0)[0][column], "\u{2014} x", "column {column}");
        sound(&e);
        // A third dash keeps them literal, as at a block's start.
        let mut e = ed(vec![table(&[&["", ""]])]);
        e.set_caret(at(&e, 0, 0, column, 0));
        typ(&mut e, "--- x");
        assert_eq!(cells(&e, 0)[0][column], "--- x", "column {column}");
    }
    // In the middle of a cell's text it is the em dash at once.
    let mut e = ed(vec![table(&[&["", "a"]])]);
    e.set_caret(end_of(&e, 0, 0, 1));
    typ(&mut e, " --");
    assert_eq!(cells(&e, 0), owned(&[&["", "a \u{2014}"]]));
}

#[test]
fn a_cut_from_a_table_to_the_void_block_below_takes_what_it_copies() {
    // From inside the table to the divider below: the rows covered are
    // emptied and the divider, which the copy has, goes too.
    let mut e = ed(vec![
        table(&[&["ab", "cd"]]),
        Block::new(BlockKind::Divider),
        para("z"),
    ]);
    e.set_selection(Selection::new(p(0, 1), p(1, 0)));
    let f = e.copy();
    assert_eq!(f.blocks().len(), 2);
    assert!(f.blocks()[1].kind().is_void());
    e.cut();
    assert_eq!(e.document().block_count(), 2);
    assert_eq!(cells(&e, 0), owned(&[&["", ""]]));
    assert_eq!(texts(&e)[1], "z");
    assert_eq!(caret(&e), at(&e, 0, 0, 0, 0));
    sound(&e);
    // From the table's end to the divider: only the divider is copied,
    // and only the divider goes; a paste puts back one.
    let mut e = ed(vec![
        table(&[&["ab", "cd"]]),
        Block::new(BlockKind::Divider),
        para("z"),
    ]);
    let end = e.document().blocks()[0].len();
    e.set_selection(Selection::new(p(0, end), p(1, 0)));
    let f = e.copy();
    assert_eq!(f.blocks().len(), 1);
    assert!(f.blocks()[0].kind().is_void());
    e.cut();
    assert_eq!(e.document().block_count(), 2);
    assert_eq!(cells(&e, 0), owned(&[&["ab", "cd"]]));
    assert_eq!(texts(&e)[1], "z");
    e.paste(&f);
    let dividers = e
        .document()
        .blocks()
        .iter()
        .filter(|b| b.kind().is_void())
        .count();
    assert_eq!(dividers, 1, "{:?}", kinds(&e));
    sound(&e);
    // An image below the table, the last block: it goes, and the table
    // keeps a paragraph after it.
    let mut e = ed(vec![table(&[&["ab"]]), pic()]);
    let end = e.document().blocks()[0].len();
    e.set_selection(Selection::new(p(0, end), p(1, 0)));
    e.cut();
    assert!(e.document().blocks().iter().all(|b| !b.kind().is_void()));
    assert_eq!(cells(&e, 0), owned(&[&["ab"]]));
    sound(&e);
}

#[test]
fn a_replacement_over_blocks_that_touches_a_table_never_moves_text_into_it() {
    // From a paragraph's start to the table's start: a case change goes
    // block by block, the paragraph stays and the cell keeps its text.
    let mut e = ed(vec![para("above"), table(&[&["a", "b"]]), para("x")]);
    let r = TextRange::new(p(0, 0), p(1, 0));
    let flat = e.document().text_in(r);
    assert!(e.replace_range(r, &flat.to_uppercase()));
    assert_eq!(texts(&e)[0], "ABOVE");
    assert_eq!(cells(&e, 1), owned(&[&["a", "b"]]));
    assert_eq!(texts(&e)[2], "x");
    sound(&e);
    // From the table's end into the paragraph below: no line break is
    // left in the paragraph.
    let mut e = ed(vec![table(&[&["a", "b"]]), para("below")]);
    let end = e.document().blocks()[0].len();
    let r = TextRange::new(p(0, end), p(1, 3));
    let flat = e.document().text_in(r);
    assert!(e.replace_range(r, &flat.to_uppercase()));
    assert_eq!(cells(&e, 0), owned(&[&["a", "b"]]));
    assert_eq!(texts(&e)[1], "BELow");
    sound(&e);
    // A replacement that does not line up is refused, nothing changed.
    let mut e = ed(vec![para("above"), table(&[&["a", "b"]])]);
    assert!(!e.replace_range(TextRange::new(p(0, 0), p(1, 0)), "new"));
    assert_eq!(texts(&e)[0], "above");
    assert_eq!(cells(&e, 1), owned(&[&["a", "b"]]));
    assert_eq!(e.undo_depth(), 0);
    // Blocks without a table merge as before.
    let mut e = ed(vec![para("ab"), para("cd")]);
    assert!(e.replace_range(TextRange::new(p(0, 1), p(1, 1)), "X"));
    assert_eq!(texts(&e), vec!["aXd"]);
}

#[test]
fn cut_delete_and_typing_from_a_table_to_the_image_below_remove_what_copy_takes() {
    // The checker's probe: a table of two rows, an image, a paragraph. A
    // range from inside the second row, or from the table's very end, to
    // the image's one position covers the image (a void block at an end
    // always is): copy takes it, and cut, Delete, Backspace and typing
    // remove it, so a paste of the cut never doubles the picture.
    let doc = || {
        ed(vec![
            table(&[&["a1", "b1"], &["a2", "b2"]]),
            pic(),
            para("after"),
        ])
    };
    let images = |e: &EditorState| {
        e.document()
            .blocks()
            .iter()
            .filter(|b| b.kind().is_image())
            .count()
    };
    for from_end in [false, true] {
        for backwards in [false, true] {
            for how in ["cut", "delete", "backspace", "type"] {
                let mut e = doc();
                let start = if from_end {
                    p(0, e.document().blocks()[0].len())
                } else {
                    at(&e, 0, 1, 0, 1)
                };
                let (a, h) = if backwards {
                    (p(1, 0), start)
                } else {
                    (start, p(1, 0))
                };
                e.set_selection(Selection::new(a, h));
                let f = e.copy();
                assert!(
                    f.blocks().last().unwrap().kind().is_image(),
                    "{how} from_end={from_end}: the copy has the image"
                );
                match how {
                    "cut" => {
                        e.cut();
                    }
                    "delete" => {
                        e.delete_forward();
                    }
                    "backspace" => {
                        e.backspace();
                    }
                    _ => {
                        e.insert_text("X");
                    }
                }
                assert_eq!(images(&e), 0, "{how} from_end={from_end}: the image went");
                let row = if from_end { ["a2", "b2"] } else { ["", ""] };
                let mut second = row.map(str::to_string).to_vec();
                if how == "type" && !from_end {
                    second[0] = "X".into();
                }
                assert_eq!(cells(&e, 0)[1], second, "{how} from_end={from_end}");
                assert_eq!(cells(&e, 0)[0], ["a1", "b1"]);
                sound(&e);
                if how == "cut" {
                    // A paste of the cut puts back one picture.
                    e.paste(&f);
                    assert_eq!(images(&e), 1, "from_end={from_end}: one picture");
                    sound(&e);
                }
            }
        }
    }
}

#[test]
fn a_replacement_ending_on_a_void_block_above_a_table_never_moves_text_into_it() {
    // The range runs from a divider over a paragraph to the divider right
    // above the table: removing it whole would leave the caret in the
    // table's first cell, so the case change goes block by block.
    let mk = || {
        ed(vec![
            para("top"),
            Block::new(BlockKind::Divider),
            para("cd"),
            Block::new(BlockKind::Divider),
            table(&[&["a1", "b1"]]),
        ])
    };
    let mut e = mk();
    let r = TextRange::new(p(1, 0), p(3, 0));
    let flat = e.document().text_in(r);
    assert!(e.replace_range(r, &flat.to_uppercase()));
    assert_eq!(texts(&e)[..3], ["top", "", "CD"]);
    assert!(e.document().blocks()[3].kind().is_void());
    assert_eq!(cells(&e, 4), owned(&[&["a1", "b1"]]));
    sound(&e);
    // A replacement that does not line up is refused, nothing changed.
    let mut e = mk();
    assert!(!e.replace_range(r, "zz"));
    assert_eq!(e.document().block_count(), 5);
    assert_eq!(cells(&e, 4), owned(&[&["a1", "b1"]]));
    assert_eq!(e.undo_depth(), 0);
    // Two void blocks above a table, the line break between them changed
    // to itself: nothing goes into the first cell.
    let mut e = ed(vec![
        Block::new(BlockKind::Divider),
        Block::new(BlockKind::PageBreak),
        table(&[&["a1"]]),
    ]);
    let r = TextRange::new(p(0, 0), p(1, 0));
    let flat = e.document().text_in(r);
    assert_eq!(flat, "\n");
    e.replace_range(r, &flat.to_uppercase());
    assert_eq!(e.document().block_count(), 3);
    assert_eq!(cells(&e, 2), owned(&[&["a1"]]));
    sound(&e);
    // A range from a paragraph's text to a void block above a table keeps
    // the caret in that paragraph: it is replaced as before.
    let mut e = ed(vec![
        para("top"),
        Block::new(BlockKind::Divider),
        table(&[&["a1"]]),
    ]);
    assert!(e.replace_range(TextRange::new(p(0, 1), p(1, 0)), "X"));
    assert_eq!(texts(&e)[0], "tX");
    assert_eq!(cells(&e, 1), owned(&[&["a1"]]));
    sound(&e);
}

#[test]
fn turn_into_meets_only_tables_where_its_targets_are_none_but_tables() {
    let mut e = ed(vec![
        para("above"),
        table(&[&["a", "b"]]),
        Block::new(BlockKind::Divider),
        para("below"),
    ]);
    // The caret in a cell.
    e.set_caret(at(&e, 1, 0, 1, 0));
    assert!(e.turn_into_meets_only_tables());
    assert!(e.turn_into_targets().is_empty());
    // A cell and the divider below: a void block is no target either.
    e.set_selection(Selection::new(at(&e, 1, 0, 0, 1), p(2, 0)));
    assert!(e.turn_into_meets_only_tables());
    assert!(!e.set_block_kind(BlockKind::heading(1)));
    // To the start of the paragraph below the divider: not touched.
    e.set_selection(Selection::new(at(&e, 1, 0, 0, 1), p(3, 0)));
    assert!(e.turn_into_meets_only_tables());
    // Into it: it is a target, and the command is the text's.
    e.set_selection(Selection::new(at(&e, 1, 0, 0, 1), p(3, 2)));
    assert!(!e.turn_into_meets_only_tables());
    assert_eq!(e.turn_into_targets(), [3]);
    // From the paragraph above into the table.
    e.set_selection(Selection::new(p(0, 1), at(&e, 1, 0, 0, 1)));
    assert!(!e.turn_into_meets_only_tables());
    // The caret on the divider alone: nothing to change, and no table.
    e.set_caret(p(2, 0));
    assert!(e.turn_into_targets().is_empty());
    assert!(!e.turn_into_meets_only_tables());
}

// ----- a double click in a table ------------------------------------------------------

#[test]
fn select_word_at_stays_in_the_cell() {
    // In an empty cell it selects nothing (the cell's one position), so
    // typing then goes into that cell and empties no other.
    let mut e = ed(vec![table(&[&["ab", ""], &["ef", "gh"]])]);
    let empty = at(&e, 0, 0, 1, 0);
    e.select_word_at(empty);
    assert_eq!(caret(&e), empty);
    e.insert_text("W");
    assert_eq!(cells(&e, 0), owned(&[&["ab", "W"], &["ef", "gh"]]));
    sound(&e);
    // At every position of a table the word is looked for in the
    // position's cell alone: never a separator, never a second cell.
    let mut e = ed(vec![
        para("above"),
        table(&[&["one two", "", "x"], &["", "  ", "w, z"]]),
    ]);
    let len = e.document().blocks()[1].len();
    for o in 0..=len {
        let (cell, range) = e.document().blocks()[1].cell_at(o).unwrap();
        e.select_word_at(p(1, o));
        let r = e.selection().range();
        assert!(
            range.contains(&r.start.offset) || range.end == r.start.offset,
            "{o}: {r:?} starts outside {cell:?} {range:?}"
        );
        assert!(
            r.end.block == 1 && r.end.offset <= range.end && r.start.offset >= range.start,
            "{o}: {r:?} leaves {cell:?} {range:?}"
        );
        assert_eq!(e.covered_cells(), None, "{o}: cells covered");
        assert_eq!(r.is_empty(), range.is_empty(), "{o}: {r:?} in {range:?}");
    }
    // In a cell with text it is that cell's word, as in a paragraph.
    e.select_word_at(at(&e, 1, 0, 0, 5));
    assert_eq!(e.selected_text(), "two");
    e.select_word_at(end_of(&e, 1, 0, 0));
    assert_eq!(e.selected_text(), "two");
    e.select_word_at(at(&e, 1, 1, 2, 0));
    assert_eq!(e.selected_text(), "w");
    e.select_word_at(end_of(&e, 1, 1, 2));
    assert_eq!(e.selected_text(), "z");
}

// ----- text over blocks right above a table (review K1) -----------------------------

/// The reviewer's document: a paragraph, a divider, a paragraph and a
/// divider right above a table; the selection from the first divider to
/// the second (forwards, or backwards).
fn dividers_above_a_table(backwards: bool) -> EditorState {
    let mut e = ed(vec![
        para("ab"),
        Block::new(BlockKind::Divider),
        para("cd"),
        Block::new(BlockKind::Divider),
        table(&[&["a1", "b1"], &["a2", "b2"]]),
    ]);
    let (a, h) = if backwards {
        (p(3, 0), p(1, 0))
    } else {
        (p(1, 0), p(3, 0))
    };
    e.set_selection(Selection::new(a, h));
    e
}

const A_TABLE: &[&[&str]] = &[&["a1", "b1"], &["a2", "b2"]];

#[test]
fn text_typed_or_pasted_over_blocks_right_above_a_table_goes_above_it() {
    let two = Fragment::new(vec![para("X"), para("Y")]);
    let cells_of_a_table = Fragment::new(vec![table(&[&["X", "Y"]])]);
    for backwards in [false, true] {
        for how in [
            "type",
            "paste one block",
            "paste two blocks",
            "paste plain text",
            "paste tab-separated text",
            "paste cells",
            "link",
            "soft break",
        ] {
            let mut e = dividers_above_a_table(backwards);
            let doc = e.document().clone();
            match how {
                "type" => {
                    e.insert_text("X");
                }
                "paste one block" => {
                    e.paste(&Fragment::new(vec![para("X")]));
                }
                "paste two blocks" => {
                    e.paste(&two);
                }
                "paste plain text" => {
                    e.paste_plain_text("X");
                }
                "paste tab-separated text" => {
                    e.paste_plain_text("X\tY");
                }
                "paste cells" => {
                    e.paste(&cells_of_a_table);
                }
                "link" => {
                    e.insert_link("X", "https://example.com");
                }
                _ => {
                    e.insert_soft_break();
                }
            }
            let what = format!("{how} backwards={backwards}");
            let n = e.document().block_count();
            let t = n - 1;
            assert!(
                e.document().blocks()[t].is_table(),
                "{what}: {:?}",
                kinds(&e)
            );
            assert_eq!(
                cells(&e, t),
                owned(A_TABLE),
                "{what}: the table took text in"
            );
            assert!(
                e.table_at_caret().is_none(),
                "{what}: the caret is in the table"
            );
            assert_eq!(texts(&e)[0], "ab", "{what}");
            let between = texts(&e)[1..t].join("|");
            let expected = match how {
                "paste two blocks" => "X|Y",
                "paste tab-separated text" => "X\tY",
                "paste cells" => "X\u{1F}Y|",
                "soft break" => "\n",
                _ => "X",
            };
            assert_eq!(between, expected, "{what}: {:?}", kinds(&e));
            sound(&e);
            e.undo();
            assert_eq!(e.document(), &doc, "{what}: undo");
        }
    }
}

#[test]
fn text_over_a_selection_from_outside_never_goes_into_a_cell() {
    // From a paragraph's start to the table's start: the paragraph goes
    // and the text takes its place and its formatting.
    let mut e = ed(vec![para("ab"), para("cd"), table(A_TABLE)]);
    e.set_selection(Selection::new(p(1, 0), p(1, 2)));
    e.toggle_bold();
    e.set_selection(Selection::new(p(1, 0), p(2, 0)));
    e.insert_text("X");
    assert_eq!(texts(&e)[..2], ["ab", "X"]);
    assert!(e.document().blocks()[1].attrs_at(0).unwrap().bold);
    assert_eq!(cells(&e, 2), owned(A_TABLE));
    assert_eq!(caret(&e), p(1, 1));
    sound(&e);
    // The same where nothing is above it.
    let mut e = ed(vec![para("cd"), table(A_TABLE)]);
    e.set_selection(Selection::new(p(1, 0), p(0, 0)));
    e.insert_text("X");
    assert_eq!(texts(&e)[0], "X");
    assert_eq!(cells(&e, 1), owned(A_TABLE));
    sound(&e);
    // From a paragraph's start into the table's second row: the rows up
    // to there are emptied, the text goes above the table.
    let mut e = ed(vec![
        para("cd"),
        table(&[&["a1", "b1"], &["a2", "b2"], &["a3", "b3"]]),
    ]);
    let into = at(&e, 1, 1, 0, 1);
    e.set_selection(Selection::new(p(0, 0), into));
    e.paste(&Fragment::new(vec![para("X")]));
    assert_eq!(texts(&e)[0], "X");
    assert_eq!(cells(&e, 1), owned(&[&["", ""], &["", ""], &["a3", "b3"]]));
    sound(&e);
    // From after one table into the next: the second table's rows up to
    // there are emptied, the text goes between the two.
    let mut e = ed(vec![table(A_TABLE), table(A_TABLE)]);
    let end = e.document().blocks()[0].len();
    let into = at(&e, 1, 0, 1, 1);
    e.set_selection(Selection::new(p(0, end), into));
    e.insert_text("X");
    assert_eq!(e.document().block_count(), 3);
    assert_eq!(cells(&e, 0), owned(A_TABLE));
    assert_eq!(texts(&e)[1], "X");
    assert_eq!(cells(&e, 2), owned(&[&["", ""], &["a2", "b2"]]));
    sound(&e);
    // A picture right above the table, selected with the table's start.
    let mut e = ed(vec![pic(), table(A_TABLE)]);
    e.set_selection(Selection::new(p(0, 0), p(1, 0)));
    e.paste_plain_text("X");
    assert_eq!(texts(&e)[0], "X");
    assert_eq!(cells(&e, 1), owned(A_TABLE));
    sound(&e);
    // A selection that starts in the table still puts the text in its
    // first covered cell.
    let mut e = ed(vec![table(A_TABLE), para("after")]);
    e.set_selection(Selection::new(at(&e, 0, 1, 0, 1), p(1, 2)));
    e.insert_text("X");
    assert_eq!(cells(&e, 0), owned(&[&["a1", "b1"], &["X", ""]]));
    assert_eq!(texts(&e)[1], "ter");
    sound(&e);
}

#[test]
fn enter_cut_delete_and_backspace_over_blocks_right_above_a_table() {
    for backwards in [false, true] {
        // Enter: the empty line it makes is the paragraph kept above the
        // table, the caret in it.
        let mut e = dividers_above_a_table(backwards);
        e.insert_paragraph_break();
        assert_eq!(texts(&e)[..2], ["ab", ""]);
        assert_eq!(e.document().block_count(), 3);
        assert_eq!(cells(&e, 2), owned(A_TABLE));
        assert_eq!(caret(&e), p(1, 0));
        sound(&e);
        // Cut keeps the place too, so a paste of the cut puts back what it
        // took and the table's cells stay as they were.
        let mut e = dividers_above_a_table(backwards);
        let f = e.cut();
        assert_eq!(texts(&e)[..2], ["ab", ""]);
        assert_eq!(caret(&e), p(1, 0));
        e.paste(&f);
        let t = e.document().block_count() - 1;
        assert_eq!(cells(&e, t), owned(A_TABLE));
        assert_eq!(texts(&e)[2], "cd");
        assert!(e.document().blocks()[1].kind().is_void());
        assert!(e.document().blocks()[3].kind().is_void());
        sound(&e);
        // Delete and Backspace leave no paragraph behind (3.4).
        for backspace in [false, true] {
            let mut e = dividers_above_a_table(backwards);
            if backspace {
                e.backspace();
            } else {
                e.delete_forward();
            }
            assert_eq!(e.document().block_count(), 2);
            assert_eq!(texts(&e)[0], "ab");
            assert_eq!(cells(&e, 1), owned(A_TABLE));
            sound(&e);
        }
        let mut e = dividers_above_a_table(backwards);
        e.delete_selection();
        assert_eq!(e.document().block_count(), 2);
        // The public entry point for an input method keeps it.
        let mut e = dividers_above_a_table(backwards);
        assert!(e.delete_selection_to_type());
        assert_eq!(texts(&e)[..2], ["ab", ""]);
        assert_eq!(caret(&e), p(1, 0));
        sound(&e);
    }
}

// ----- the inserting paste of cells (Vim's put, review R1-F3) -----------------------

fn cells_fragment(rows: &[&[&str]]) -> Fragment {
    Fragment::new(vec![table(rows)])
}

#[test]
fn an_inserting_paste_of_cells_adds_text_and_never_replaces_any() {
    // Pieces of two cells at the caret in the first: the first piece at
    // the caret, the second at the start of the next cell, before its text.
    let mut e = ed(vec![table(&[&["one two", "three"]])]);
    let doc = e.document().clone();
    e.set_caret(at(&e, 0, 0, 0, 6));
    assert!(e.paste_inserting(&cells_fragment(&[&["o", "three"]])));
    assert_eq!(cells(&e, 0), owned(&[&["one twoo", "threethree"]]));
    assert_eq!(
        caret(&e),
        at(&e, 0, 0, 1, 5),
        "the end of the last cell put"
    );
    sound(&e);
    e.undo();
    assert_eq!(e.document(), &doc, "one undo step");
    // Its formatting goes with it.
    let mut bold_one = table(&[&["1", "2"]]);
    bold_one.apply_attrs(0..1, |a| a.bold = true);
    let mut e = ed(vec![table(&[&["a", "b"]])]);
    e.set_caret(at(&e, 0, 0, 0, 0));
    e.paste_inserting(&Fragment::new(vec![bold_one]));
    assert_eq!(cells(&e, 0), owned(&[&["1a", "2b"]]));
    assert!(e.document().blocks()[0].attrs_at(0).unwrap().bold);
    assert!(!e.document().blocks()[0].attrs_at(1).unwrap().bold);
    // The table grows to the right and down to take every cell.
    let mut e = ed(vec![table(&[&["a", "b"]])]);
    e.set_caret(end_of(&e, 0, 0, 1));
    e.paste_inserting(&cells_fragment(&[&["1", "2"], &["3", "4"]]));
    assert_eq!(cells(&e, 0), owned(&[&["a", "b1", "2"], &["", "3", "4"]]));
    sound(&e);
    // Over rows, as a motion takes them (the first row from the first
    // piece's column on, the last up to the last piece's): every piece
    // goes back where it was.
    let mut e = ed(vec![table(&[&["ab", ""], &["", "gh"]])]);
    e.set_caret(at(&e, 0, 0, 1, 0));
    e.paste_inserting(&cells_fragment(&[&["", "cd"], &["ef", ""]]));
    assert_eq!(cells(&e, 0), owned(&[&["ab", "cd"], &["ef", "gh"]]));
    // A cell that would lie left of the first column goes into the first.
    let mut e = ed(vec![table(&[&["x", "y"], &["z", "w"]])]);
    e.set_caret(at(&e, 0, 0, 0, 0));
    e.paste_inserting(&cells_fragment(&[&["", "", "cd"], &["ef", "gh", "ij"]]));
    assert_eq!(
        cells(&e, 0),
        owned(&[&["cdx", "y"], &["ef gh ijz", "w"]]),
        "joined with a space, nothing dropped"
    );
    sound(&e);
    // Past the limits what comes to one cell is joined, nothing dropped.
    let mut e = ed(vec![Block::table(1, MAX_COLUMNS, false)]);
    e.set_caret(end_of(&e, 0, 0, MAX_COLUMNS - 1));
    e.paste_inserting(&cells_fragment(&[&["a", "b", "c"]]));
    let b = &e.document().blocks()[0];
    assert_eq!(b.column_count(), MAX_COLUMNS);
    assert_eq!(cells(&e, 0)[0][MAX_COLUMNS - 1], "a b c");
    sound(&e);
    // Tab-separated text is cells too.
    let mut e = ed(vec![table(&[&["a", "b"]])]);
    e.set_caret(at(&e, 0, 0, 0, 0));
    e.paste_inserting(&Fragment::from_plain_text("1\t2"));
    assert_eq!(cells(&e, 0), owned(&[&["1a", "2b"]]));
    // What is not cells goes in as `paste` puts it.
    let mut e = ed(vec![table(&[&["a", "b"]])]);
    e.set_caret(at(&e, 0, 0, 0, 1));
    e.paste_inserting(&Fragment::new(vec![para("x")]));
    assert_eq!(cells(&e, 0), owned(&[&["ax", "b"]]));
    let mut e = ed(vec![para("ab")]);
    e.set_caret(p(0, 1));
    e.paste_inserting(&cells_fragment(&[&["1", "2"]]));
    assert_eq!(
        e.document().block_count(),
        3,
        "a table outside one is a block"
    );
    // Cells without text change nothing.
    let mut e = ed(vec![table(&[&["a", "b"]])]);
    e.set_caret(at(&e, 0, 0, 0, 0));
    assert!(!e.paste_inserting(&cells_fragment(&[&["", ""]])));
    assert_eq!(e.undo_depth(), 0);
    // Over a rectangle: its cells are emptied, then the cells go in from
    // its first, the cells beside it keeping their text.
    let mut e = ed(vec![table(&[&["ab", "cd"], &["ef", "gh"]])]);
    e.set_selection(Selection::new(at(&e, 0, 0, 0, 1), at(&e, 0, 1, 0, 1)));
    e.paste_inserting(&cells_fragment(&[&["1", "2"]]));
    assert_eq!(cells(&e, 0), owned(&[&["1", "2cd"], &["", "gh"]]));
    sound(&e);
    // `paste` itself still fills, replacing (3.6).
    let mut e = ed(vec![table(&[&["ab", "cd"]])]);
    e.set_caret(at(&e, 0, 0, 0, 0));
    e.paste(&cells_fragment(&[&["1", "2"]]));
    assert_eq!(cells(&e, 0), owned(&[&["1", "2"]]));
}
