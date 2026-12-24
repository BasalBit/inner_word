//! Tables in the model and the engine, as far as the model goes (stage 1
//! of docs/tables-design.md): the block and its invariants, the flat text,
//! and every place of the engine that merges, splits or slices blocks
//! keeping away from a table.

use super::*;
use crate::table::{CELL_END, Cell, CellRect, MAX_COLUMNS, ROW_END, Table};

/// A table of these cells, row by row, no header.
pub(super) fn table(rows: &[&[&str]]) -> Block {
    let columns = rows.iter().map(|r| r.len()).max().unwrap_or(1);
    Block::table_with_cells(
        Table::new(columns, false),
        rows.iter()
            .map(|r| r.iter().map(|t| Block::paragraph(t)).collect())
            .collect(),
    )
}

/// The cells' text of the table at `index`, row by row.
pub(super) fn cells(e: &EditorState, index: usize) -> Vec<Vec<String>> {
    grid(&e.document().blocks()[index])
}

pub(super) fn grid(b: &Block) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    for (cell, range) in b.cells() {
        if cell.column == 0 {
            out.push(Vec::new());
        }
        out.last_mut().unwrap().push(b.text()[range].to_string());
    }
    out
}

pub(super) fn owned(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|r| r.iter().map(|s| s.to_string()).collect())
        .collect()
}

/// Where cell (row, column) of the table at `block` starts, plus `offset`.
pub(super) fn at(
    e: &EditorState,
    block: usize,
    row: usize,
    column: usize,
    offset: usize,
) -> Position {
    let r = e.document().blocks()[block]
        .cell_range(Cell::new(row, column))
        .unwrap();
    p(block, r.start + offset)
}

pub(super) fn end_of(e: &EditorState, block: usize, row: usize, column: usize) -> Position {
    let r = e.document().blocks()[block]
        .cell_range(Cell::new(row, column))
        .unwrap();
    p(block, r.end)
}

/// No block but a table holds a separator, and every invariant holds.
pub(super) fn sound(e: &EditorState) {
    e.check_invariants().unwrap();
    for b in e.document().blocks() {
        if !b.is_table() {
            assert!(
                !b.text().contains([CELL_END, ROW_END]),
                "a separator outside a table: {:?}",
                b.text()
            );
        }
    }
}

pub(super) fn bold() -> InlineAttrs {
    InlineAttrs {
        bold: true,
        ..Default::default()
    }
}

#[test]
fn typed_pasted_and_imported_text_never_makes_a_separator() {
    let dirty = "a\u{1F}b\u{1E}c";
    // Typed and pasted into a paragraph.
    let mut e = ed(vec![para("")]);
    e.insert_text(dirty);
    e.paste_plain_text(dirty);
    e.paste(&Fragment::from_plain_text(dirty));
    assert_eq!(texts(&e), vec!["abcabcabc"]);
    let end = e.document().end();
    e.replace_range(TextRange::new(end, end), dirty);
    assert_eq!(texts(&e), vec!["abcabcabcabc"]);
    sound(&e);
    // Built and read.
    assert_eq!(Block::paragraph(dirty).text(), "abc");
    assert_eq!(Block::paragraph("").with_span(dirty, bold()).text(), "abc");
    let read = Document::from_json(
        r#"{"blocks":[{"text":"a\u001fb\u001ec","runs":[{"len":5,"bold":true}]}]}"#,
    )
    .unwrap();
    assert_eq!(read.blocks()[0].text(), "abc");
    read.check_invariants().unwrap();
    // Typed and pasted into a cell: the table keeps its shape.
    let mut e = ed(vec![table(&[&["", ""], &["", ""]])]);
    e.set_caret(p(0, 0));
    e.insert_text(dirty);
    e.paste_plain_text(dirty);
    e.paste(&Fragment::from_plain_text(dirty));
    assert_eq!(cells(&e, 0), owned(&[&["abcabcabc", ""], &["", ""]]));
    sound(&e);
}

#[test]
fn removing_text_across_cells_keeps_the_shape() {
    let mut e = ed(vec![table(&[&["Item", "Price"], &["Ink", "12"]])]);
    assert_eq!(
        e.document().blocks()[0].text(),
        "Item\u{1F}Price\u{1E}Ink\u{1F}12"
    );
    // From inside the first cell to inside the last: the rectangle of
    // every cell, each cell emptied whole, the caret in the first.
    let from = at(&e, 0, 0, 0, 2);
    let to = at(&e, 0, 1, 1, 1);
    assert!(e.delete_range(TextRange::new(from, to)));
    assert_eq!(cells(&e, 0), owned(&[&["", ""], &["", ""]]));
    assert_eq!(e.selection(), Selection::caret(p(0, 0)));
    sound(&e);
    e.undo();
    // Down one column: that column's cells and nothing of the other one,
    // although the bytes between the two ends run through it.
    let from = at(&e, 0, 0, 1, 1);
    let to = at(&e, 0, 1, 1, 1);
    assert!(e.delete_range(TextRange::new(from, to)));
    assert_eq!(cells(&e, 0), owned(&[&["Item", ""], &["Ink", ""]]));
    assert_eq!(e.selection(), Selection::caret(at(&e, 0, 0, 1, 0)));
    sound(&e);
    // The whole text of the block: every cell emptied, the shape kept.
    let len = e.document().blocks()[0].len();
    e.delete_range(TextRange::in_block(0, 0, len));
    assert_eq!(cells(&e, 0), owned(&[&["", ""], &["", ""]]));
    assert!(!e.document().blocks()[0].is_empty());
    sound(&e);
    e.undo();
    e.undo();
    assert_eq!(cells(&e, 0), owned(&[&["Item", "Price"], &["Ink", "12"]]));
    // Backspace at a cell's start and Delete at its end do nothing, and so
    // do the word and line deletes there.
    let start = at(&e, 0, 0, 1, 0);
    e.set_caret(start);
    assert!(!e.backspace());
    assert!(!e.delete_word_backward());
    assert!(!e.delete_to_line_start());
    let end = end_of(&e, 0, 0, 0);
    e.set_caret(end);
    assert!(!e.delete_forward());
    assert!(!e.delete_word_forward());
    assert!(!e.delete_to_line_end());
    let last = e.document().end();
    e.set_caret(last);
    assert!(!e.delete_forward());
    assert_eq!(cells(&e, 0), owned(&[&["Item", "Price"], &["Ink", "12"]]));
    // A word delete stops at the cell's edge.
    e.set_caret(at(&e, 0, 1, 0, 2));
    e.delete_word_backward();
    assert_eq!(cells(&e, 0), owned(&[&["Item", "Price"], &["k", "12"]]));
    e.set_caret(at(&e, 0, 0, 1, 1));
    e.delete_word_forward();
    assert_eq!(cells(&e, 0), owned(&[&["Item", "P"], &["k", "12"]]));
    // Inside a cell Backspace deletes as in text.
    e.set_caret(end_of(&e, 0, 1, 1));
    assert!(e.backspace());
    assert_eq!(cells(&e, 0), owned(&[&["Item", "P"], &["k", "1"]]));
    sound(&e);
    // The block itself, below the engine.
    let mut b = table(&[&["ab", "cd"], &["ef", "gh"]]);
    let len = b.len();
    b.remove(1..len - 1);
    assert_eq!(grid(&b), owned(&[&["a", ""], &["", "h"]]));
    b.check().unwrap();
}

#[test]
fn a_cut_across_cells_removes_exactly_what_it_copies() {
    let three = || {
        table(&[
            &["a0", "b0", "c0"],
            &["a1", "b1", "c1"],
            &["a2", "b2", "c2"],
        ])
    };
    let mut e = ed(vec![three()]);
    let all = owned(&[
        &["a0", "b0", "c0"],
        &["a1", "b1", "c1"],
        &["a2", "b2", "c2"],
    ]);
    // Down the first column: the bytes between the two ends run through
    // b0, c0, b1 and c1, which are neither copied nor removed.
    e.set_selection(Selection::new(at(&e, 0, 0, 0, 1), at(&e, 0, 2, 0, 1)));
    let f = e.cut();
    assert_eq!(f.to_plain_text(), "a0\na1\na2");
    assert_eq!(
        cells(&e, 0),
        owned(&[&["", "b0", "c0"], &["", "b1", "c1"], &["", "b2", "c2"]])
    );
    assert_eq!(e.selection(), Selection::caret(p(0, 0)));
    sound(&e);
    e.undo();
    assert_eq!(cells(&e, 0), all);
    // A rectangle in the middle, and the copy of it is that rectangle.
    e.set_selection(Selection::new(at(&e, 0, 1, 2, 1), at(&e, 0, 0, 1, 0)));
    let f = e.cut();
    assert_eq!(f.to_plain_text(), "b0\tc0\nb1\tc1");
    assert_eq!(
        cells(&e, 0),
        owned(&[&["a0", "", ""], &["a1", "", ""], &["a2", "b2", "c2"]])
    );
    assert_eq!(e.selection(), Selection::caret(at(&e, 0, 0, 1, 0)));
    sound(&e);
    e.undo();
    // Typing over cells empties the same rectangle and types into its
    // first cell.
    e.set_selection(Selection::new(at(&e, 0, 0, 1, 1), at(&e, 0, 1, 2, 1)));
    e.insert_text("x");
    assert_eq!(
        cells(&e, 0),
        owned(&[&["a0", "x", ""], &["a1", "", ""], &["a2", "b2", "c2"]])
    );
    sound(&e);
    e.undo();
    assert_eq!(cells(&e, 0), all);
}

#[test]
fn a_style_over_cells_toggles_off_again() {
    let mut e = ed(vec![table(&[&["one", "two"]])]);
    let len = e.document().blocks()[0].len();
    e.set_selection(Selection::new(p(0, 0), p(0, len)));
    let bold_at = |e: &EditorState, i: usize| e.document().blocks()[0].attrs_at(i).unwrap().bold;
    assert!(e.toggle_bold());
    assert!(bold_at(&e, 0) && bold_at(&e, len - 1));
    assert_eq!(e.format_state().bold, Toggle::On);
    // The separator keeps the default attributes, and it does not make
    // the cells count as "not all bold".
    assert!(e.toggle_bold());
    assert!(!bold_at(&e, 0) && !bold_at(&e, len - 1));
    sound(&e);
}

#[test]
fn a_picture_pasted_in_a_cell_goes_below_the_table() {
    let pic = || {
        Block::image(crate::block::Image::new(
            crate::block::ImageId::from_bytes([7; 16]),
            (800, 600),
            72,
        ))
    };
    let mut e = ed(vec![table(&[&["a", "b"]]), para("after")]);
    // A picture alone: below the table, the caret on it, the cells as
    // they were.
    e.set_caret(at(&e, 0, 0, 0, 1));
    assert!(e.paste(&Fragment::new(vec![pic()])));
    assert_eq!(e.document().blocks().len(), 3);
    assert!(e.document().blocks()[1].as_image().is_some());
    assert_eq!(cells(&e, 0), owned(&[&["a", "b"]]));
    assert_eq!(e.selection(), Selection::caret(p(1, 0)));
    sound(&e);
    e.undo();
    // Text and a picture: the text into the cell, the picture below.
    e.set_caret(at(&e, 0, 0, 0, 1));
    assert!(e.paste(&Fragment::new(vec![para("x"), pic(), para("y")])));
    assert_eq!(cells(&e, 0), owned(&[&["ax\ny", "b"]]));
    assert!(e.document().blocks()[1].as_image().is_some());
    assert_eq!(e.document().blocks()[2].text(), "after");
    sound(&e);
}

#[test]
fn formatting_never_lands_on_a_separator() {
    let mut e = ed(vec![table(&[&["one", "two"], &["three", "four"]])]);
    let len = e.document().blocks()[0].len();
    e.set_selection(Selection::new(p(0, 1), p(0, len - 1)));
    assert!(e.toggle_style(InlineStyle::Bold));
    e.set_highlight(Some(Highlight::Yellow));
    e.set_link("https://example.com");
    let id = e.add_comment("over cells", "Ann", 1).unwrap();
    sound(&e);
    let b = &e.document().blocks()[0];
    for (i, c) in b.text().char_indices() {
        let a = b.attrs_at(i).unwrap();
        if crate::table::is_separator(c) {
            assert_eq!(*a, InlineAttrs::default(), "the separator at {i}");
        } else if (1..len - 1).contains(&i) {
            assert!(
                a.bold && a.link.is_some() && a.comments.contains(&id),
                "{i}"
            );
        }
    }
    // The comment is anchored in each cell's text: one range per cell.
    assert_eq!(e.document().comment_ranges(id).len(), 4);
    // Clearing the formatting leaves the separators as they were too.
    e.clear_formatting();
    sound(&e);
}

#[test]
fn a_replacement_across_cells_that_lines_up_keeps_each_cell_and_its_formatting() {
    let ink = Block::paragraph("")
        .with_span("i", bold())
        .with_span("nk", InlineAttrs::default());
    let mut e = ed(vec![Block::table_with_cells(
        Table::new(2, false),
        vec![
            vec![ink, Block::paragraph("pen")],
            vec![Block::paragraph("ß"), Block::paragraph("x")],
        ],
    )]);
    let first_row_end = end_of(&e, 0, 0, 1);
    // The upper case of the flat text of the first row.
    let flat = e.document().text_in(TextRange::new(p(0, 0), first_row_end));
    assert_eq!(flat, "ink\tpen");
    assert!(e.replace_range(TextRange::new(p(0, 0), first_row_end), &flat.to_uppercase()));
    assert_eq!(cells(&e, 0), owned(&[&["INK", "PEN"], &["ß", "x"]]));
    let b = &e.document().blocks()[0];
    assert!(b.attrs_at(0).unwrap().bold);
    assert!(!b.attrs_at(1).unwrap().bold);
    assert_eq!(e.selection(), Selection::caret(end_of(&e, 0, 0, 1)));
    sound(&e);
    // Any character facing a separator is dropped, and a longer character
    // in a cell is no trouble.
    let whole = e.document().blocks()[0].len();
    assert!(e.replace_range(TextRange::in_block(0, 0, whole), "abc|def|é|y"));
    assert_eq!(cells(&e, 0), owned(&[&["abc", "def"], &["é", "y"]]));
    assert_eq!(e.selection(), Selection::caret(e.document().end()));
    sound(&e);
    // One undo step each.
    e.undo();
    e.undo();
    assert_eq!(cells(&e, 0), owned(&[&["ink", "pen"], &["ß", "x"]]));
    // Find and replace inside cells.
    let opts = SearchOptions::default();
    assert_eq!(e.replace_all("n", opts, "NN"), 2);
    assert_eq!(cells(&e, 0), owned(&[&["iNNk", "peNN"], &["ß", "x"]]));
    sound(&e);
}

#[test]
fn a_replacement_across_cells_that_does_not_line_up_changes_nothing() {
    let mut e = ed(vec![table(&[&["ß", "b"], &["c", "d"]])]);
    let before = e.document().clone();
    let revision = e.revision();
    let len = e.document().blocks()[0].len();
    // The upper case of "ß" is "SS": the lengths differ.
    let flat = e.document().text_in(TextRange::in_block(0, 0, len));
    assert!(!e.replace_range(TextRange::in_block(0, 0, len), &flat.to_uppercase()));
    assert!(!e.replace_range(TextRange::in_block(0, 1, len), "x"));
    assert!(!e.replace_range(TextRange::in_block(0, 0, len), ""));
    assert_eq!(e.document(), &before);
    assert_eq!(e.revision(), revision);
    assert!(!e.can_undo());
    // The block itself refuses too.
    let mut b = before.blocks()[0].clone();
    assert!(!b.replace_text(0..len, "nothing like it", &InlineAttrs::default()));
    assert_eq!(&b, &before.blocks()[0]);
}

#[test]
fn a_tab_in_a_cell_becomes_a_space() {
    let mut e = ed(vec![table(&[&["", ""]])]);
    e.set_caret(p(0, 0));
    e.insert_text("a\tb");
    assert_eq!(cells(&e, 0), owned(&[&["a b", ""]]));
    // A paste with a tab is cells (3.6): it fills the grid from the caret's
    // cell, and no tab reaches the text.
    e.paste(&Fragment::new(vec![Block::paragraph("c\td")]));
    assert_eq!(cells(&e, 0), owned(&[&["c", "d"]]));
    sound(&e);
    // Built and read with a tab.
    assert_eq!(grid(&table(&[&["x\ty", "z"]])), owned(&[&["x y", "z"]]));
    let d = Document::from_json(
        r#"{"version":3,"blocks":[{"type":"table","rows":[[{"text":"p\tq"},"r\ts"]]}]}"#,
    )
    .unwrap();
    assert_eq!(grid(&d.blocks()[0]), owned(&[&["p q", "r s"]]));
    assert!(!d.blocks()[0].text().contains('\t'));
    d.check_invariants().unwrap();
}

#[test]
fn a_one_by_one_empty_table_is_not_an_empty_block() {
    let t = Block::table(1, 1, false);
    assert_eq!(t.text(), "");
    assert!(!t.is_empty());
    assert!(!t.has_text());
    assert!(!t.is_void());
    assert_eq!((t.row_count(), t.column_count()), (1, 1));
    t.check().unwrap();
    assert!(!Fragment::new(vec![t.clone()]).is_empty());
    assert!(!table(&[&["", ""]]).has_text());
    assert!(table(&[&["", "x"]]).has_text());
    // Backspace at the start of text below it does not remove it as an
    // empty block above text: the caret goes into it.
    let mut e = ed(vec![t.clone(), para("text")]);
    e.set_caret(p(1, 0));
    assert!(!e.backspace());
    assert_eq!(e.selection(), Selection::caret(p(0, 0)));
    assert_eq!(e.document().block_count(), 2);
    // Delete in it, with text below, keeps it.
    assert!(!e.delete_forward());
    assert_eq!(e.document().block_count(), 2);
    assert!(e.document().blocks()[0].is_table());
    // Typing in it fills its one cell.
    e.insert_text("x");
    assert_eq!(cells(&e, 0), owned(&[&["x"]]));
    sound(&e);
}

#[test]
fn the_flat_text_of_a_table_has_the_length_of_its_text() {
    let mut e = ed(vec![
        para("Before"),
        table(&[&["a", "b"], &["c", ""]]),
        para("After"),
    ]);
    // A line break in a cell.
    e.set_caret(end_of(&e, 1, 0, 0));
    e.insert_soft_break();
    e.insert_text("z");
    assert_eq!(cells(&e, 1), owned(&[&["a\nz", "b"], &["c", ""]]));
    let b = &e.document().blocks()[1];
    assert_eq!(b.flat_text(), "a z\tb\nc\t");
    assert_eq!(b.flat_text().len(), b.len());
    let doc = e.document();
    assert_eq!(doc.plain_text(), "Before\na z\tb\nc\t\nAfter");
    assert_eq!(doc.plain_text().len(), doc.flat_offset(doc.end()));
    // Every position maps to the same byte of the flat text.
    let flat = doc.plain_text();
    let pos = at(&e, 1, 1, 0, 0);
    assert!(flat[doc.flat_offset(pos)..].starts_with("c\t\nAfter"));
    assert_eq!(doc.position_from_flat(doc.flat_offset(pos)), pos);
    // The text between two positions and the clipboard's text.
    assert_eq!(
        doc.text_in(TextRange::new(p(0, 3), p(2, 2))),
        "ore\na z\tb\nc\t\nAf"
    );
    let f = Fragment::new(vec![doc.blocks()[1].clone(), para("x")]);
    assert_eq!(f.to_plain_text(), "a z\tb\nc\t\nx");
    // Any other block's flat text is its text.
    assert_eq!(doc.blocks()[0].flat_text(), "Before");
    // As a paragraph: the same text, runs and id, and a sound block.
    let flat = b.as_flat_paragraph();
    assert_eq!(flat.kind(), &BlockKind::Paragraph);
    assert_eq!(flat.text(), b.flat_text());
    assert_eq!(flat.id(), b.id());
    flat.check().unwrap();
    assert_eq!(&*doc.blocks()[0].as_flat_paragraph(), &doc.blocks()[0]);
}

#[test]
fn the_title_never_comes_from_a_table() {
    let d = Document::from_blocks(vec![
        table(&[&["Name", "Age"], &["Ann", "41"]]),
        para(""),
        para("Hello world"),
    ]);
    assert_eq!(d.title().as_deref(), Some("Hello world"));
    let d = Document::from_blocks(vec![
        table(&[&["Name", "Age"]]),
        kb(BlockKind::heading(2), "People"),
    ]);
    assert_eq!(d.title().as_deref(), Some("People"));
    let d = Document::from_blocks(vec![table(&[&["Name", "Age"]])]);
    assert_eq!(d.title(), None);
}

#[test]
fn a_table_counts_its_words_and_not_its_separators() {
    let d = Document::from_blocks(vec![table(&[&["one two", "three"], &["", "four"]])]);
    let s = d.stats();
    assert_eq!(s.words, 4);
    assert_eq!(s.characters, "one two".len() + "three".len() + "four".len());
    assert_eq!(s.characters_no_spaces, s.characters - 1);
    assert_eq!(s.paragraphs, 1);
    // Words never run across a cell edge, not even between two letters.
    let d = Document::from_blocks(vec![table(&[&["ab", "cd"]])]);
    assert_eq!(d.stats().words, 2);
    assert_eq!(d.stats().characters, 4);
    // An empty table counts nothing.
    let d = Document::from_blocks(vec![Block::table(3, 4, true)]);
    assert_eq!(d.stats(), crate::Stats::default());
    // A separator is a word's edge for the engine's classes too.
    assert_eq!(
        crate::text::char_class(CELL_END),
        crate::text::CharClass::Space
    );
    assert_eq!(
        crate::text::char_class(ROW_END),
        crate::text::CharClass::Space
    );
}

#[test]
fn a_search_never_matches_across_a_cell_edge() {
    let d = Document::from_blocks(vec![table(&[&["ab", "cd"], &["ef", "ab"]])]);
    for case_sensitive in [false, true] {
        for whole_word in [false, true] {
            let opts = SearchOptions {
                case_sensitive,
                whole_word,
            };
            for q in ["bc", "b\tc", "b c", "b\nc", "d\ne", "d\u{1E}e", "b\u{1F}c"] {
                assert!(d.find_all(q, opts).is_empty(), "{q:?}");
            }
            assert_eq!(d.find_all("ab", opts).len(), 2);
            assert_eq!(d.find_all("cd", opts).len(), 1);
        }
    }
    let found = d.find_all("ef", SearchOptions::default());
    assert_eq!(d.text_in(found[0]), "ef");
}

#[test]
fn left_and_right_cross_a_cell_edge_in_one_step() {
    let d = Document::from_blocks(vec![
        para("x"),
        table(&[&["ab", "cd"], &["e f", ""]]),
        para("y z"),
    ]);
    let t = &d.blocks()[1];
    let c = |row, column| t.cell_range(Cell::new(row, column)).unwrap();
    // Left from a cell's start: the end of the cell before, in one step.
    assert_eq!(
        d.moved(p(1, c(0, 1).start), Movement::Left),
        p(1, c(0, 0).end)
    );
    assert_eq!(
        d.moved(p(1, c(1, 0).start), Movement::Left),
        p(1, c(0, 1).end)
    );
    // Right from a cell's end: the start of the next.
    assert_eq!(
        d.moved(p(1, c(0, 0).end), Movement::Right),
        p(1, c(0, 1).start)
    );
    assert_eq!(
        d.moved(p(1, c(0, 1).end), Movement::Right),
        p(1, c(1, 0).start)
    );
    // Into and out of the table as into and out of a block.
    assert_eq!(d.moved(p(0, 1), Movement::Right), p(1, 0));
    assert_eq!(d.moved(p(1, t.len()), Movement::Right), p(2, 0));
    assert_eq!(d.moved(p(2, 0), Movement::Left), p(1, t.len()));
    // Through an empty cell in one step each.
    assert_eq!(
        d.moved(p(1, c(1, 1).start), Movement::Left),
        p(1, c(1, 0).end)
    );
    // Word moves go by cell: no word runs across an edge, and where a
    // cell has no word left the move goes on into the next cell.
    assert_eq!(
        d.moved(p(1, c(0, 0).start), Movement::WordRight),
        p(1, c(0, 0).end)
    );
    assert_eq!(
        d.moved(p(1, c(0, 0).end), Movement::WordRight),
        p(1, c(0, 1).end)
    );
    assert_eq!(
        d.moved(p(1, c(0, 1).end), Movement::WordRight),
        p(1, c(1, 0).start + 1)
    );
    assert_eq!(d.moved(p(1, c(1, 0).end), Movement::WordRight), p(2, 1));
    assert_eq!(
        d.moved(p(1, c(0, 1).start), Movement::WordLeft),
        p(1, c(0, 0).start)
    );
    assert_eq!(
        d.moved(p(1, c(1, 1).start), Movement::WordLeft),
        p(1, c(1, 0).start + 2)
    );
    assert_eq!(d.moved(p(1, 0), Movement::WordLeft), p(0, 0));
    // Line moves stay in the cell.
    assert_eq!(
        d.moved(p(1, c(0, 1).start + 1), Movement::LineStart),
        p(1, c(0, 1).start)
    );
    assert_eq!(
        d.moved(p(1, c(0, 1).start + 1), Movement::LineEnd),
        p(1, c(0, 1).end)
    );
    // The engine moves the caret the same way.
    let mut e = EditorState::new(d.clone());
    e.set_caret(p(1, c(1, 0).start));
    e.move_caret(Movement::Left, false);
    assert_eq!(e.selection(), Selection::caret(p(1, c(0, 1).end)));
    e.move_caret(Movement::Right, false);
    assert_eq!(e.selection(), Selection::caret(p(1, c(1, 0).start)));
}

#[test]
fn a_fragment_of_one_table_is_not_inline() {
    let t = table(&[&["a", "b"]]);
    assert!(!Fragment::new(vec![t.clone()]).is_inline());
    assert!(t.kind().stands_apart());
    assert!(Fragment::new(vec![para("x")]).is_inline());
    assert!(!Fragment::new(vec![Block::new(BlockKind::Divider)]).is_inline());
    // Pasted into the middle of a paragraph it goes in as a block of its
    // own, the paragraph split around it, the caret at the text after it.
    let mut e = ed(vec![para("left right")]);
    e.set_caret(p(0, 5));
    assert!(e.paste(&Fragment::new(vec![t.clone()])));
    assert_eq!(e.document().block_count(), 3);
    assert_eq!(e.document().blocks()[0].text(), "left ");
    assert_eq!(cells(&e, 1), owned(&[&["a", "b"]]));
    assert_eq!(e.document().blocks()[2].text(), "right");
    assert_eq!(e.selection(), Selection::caret(p(2, 0)));
    sound(&e);
    // Into an empty paragraph.
    let mut e = ed(vec![para("")]);
    e.paste(&Fragment::new(vec![t]));
    assert!(e.document().blocks()[0].is_table());
    sound(&e);
}

/// One case for each row of section 2.7 of docs/tables-design.md: every
/// place of the engine that merges, splits or slices blocks keeps away
/// from a table.
#[test]
fn no_merge_split_or_slice_reaches_into_a_table() {
    let t = || table(&[&["a1", "b1"], &["a2", "b2"]]);
    let shape = |e: &EditorState, i: usize| {
        let b = &e.document().blocks()[i];
        assert!(b.is_table(), "block {i} is not a table");
        (b.row_count(), b.column_count())
    };

    // `join`, used by the multi-block paste: a table is never merged; an
    // empty paragraph beside it gives way to it.
    let mut e = ed(vec![para("ab")]);
    e.set_caret(p(0, 1));
    e.paste(&Fragment::new(vec![t(), para("y")]));
    assert_eq!(texts(&e)[0], "a");
    assert_eq!(shape(&e, 1), (2, 2));
    assert_eq!(texts(&e)[2], "yb");
    sound(&e);
    let mut e = ed(vec![para("")]);
    e.paste(&Fragment::new(vec![t(), para("y")]));
    assert_eq!(shape(&e, 0), (2, 2));
    assert_eq!(texts(&e)[1], "y");
    sound(&e);

    // The inline path: one table never goes into the caret's block.
    let mut e = ed(vec![para("ab")]);
    e.set_caret(p(0, 1));
    e.paste(&Fragment::new(vec![t()]));
    assert_eq!(e.document().block_count(), 3);
    sound(&e);

    // The split of the caret's block: never with the caret in a table, a
    // paste there goes into the cell as running text (and a void block
    // below the table).
    let mut e = ed(vec![t()]);
    e.set_caret(end_of(&e, 0, 0, 0));
    e.paste(&Fragment::new(vec![
        Block::paragraph("x").with_span("y", bold()),
        kb(BlockKind::heading(1), "h"),
        Block::new(BlockKind::Divider),
        table(&[&["p", "q"]]),
    ]));
    assert_eq!(e.document().block_count(), 2);
    assert_eq!(e.document().blocks()[1].kind(), &BlockKind::Divider);
    assert_eq!(
        cells(&e, 0),
        owned(&[&["a1xy\nh\np q", "b1"], &["a2", "b2"]])
    );
    assert!(e.document().blocks()[0].attrs_at(3).unwrap().bold);
    assert_eq!(e.selection(), Selection::caret(p(1, 0)));
    sound(&e);

    // The paste's last block: a table last is placed as a void block is,
    // the tail of the caret's block after it.
    let mut e = ed(vec![para("ab")]);
    e.set_caret(p(0, 1));
    e.paste(&Fragment::new(vec![para("x"), t()]));
    assert_eq!(texts(&e)[0], "ax");
    assert_eq!(shape(&e, 1), (2, 2));
    assert_eq!(texts(&e)[2], "b");
    assert_eq!(e.selection(), Selection::caret(p(2, 0)));
    sound(&e);

    // `Fragment::is_inline`.
    assert!(!Fragment::new(vec![t()]).is_inline());

    // Turn Into code over a selection: a table ends the run and stays, first,
    // in the middle and last.
    // (Two paragraphs side by side become one code block.)
    for (blocks, table_at, count) in [
        (vec![t(), para("p"), para("q")], 0, 2),
        (vec![para("p"), t(), para("q")], 1, 3),
        (vec![para("p"), para("q"), t()], 1, 2),
    ] {
        let mut e = ed(blocks);
        e.select_all();
        e.set_block_kind(BlockKind::code());
        assert_eq!(e.document().block_count(), count);
        assert_eq!(shape(&e, table_at), (2, 2));
        assert_eq!(cells(&e, table_at), owned(&[&["a1", "b1"], &["a2", "b2"]]));
        for (i, b) in e.document().blocks().iter().enumerate() {
            if i != table_at {
                assert!(b.kind().is_code(), "{i}");
            }
        }
        sound(&e);
        // A table alone is not turned into anything.
        let mut e = ed(vec![t()]);
        e.select_all();
        assert!(!e.set_block_kind(BlockKind::heading(1)));
        assert!(!e.set_block_kind(BlockKind::code()));
    }

    // `split_pieces`, behind Enter: never for a table. Enter, a typed line
    // break and shift-enter are line breaks in the cell.
    let mut e = ed(vec![t()]);
    e.set_caret(at(&e, 0, 0, 0, 1));
    assert!(e.insert_paragraph_break());
    e.insert_text("x\ny");
    e.insert_soft_break();
    assert_eq!(e.document().block_count(), 1);
    assert_eq!(cells(&e, 0), owned(&[&["a\nx\ny\n1", "b1"], &["a2", "b2"]]));
    sound(&e);
    // At the start of a table that opens the document Enter makes a
    // paragraph above it (3.2); the table is not split.
    e.set_caret(p(0, 0));
    e.insert_paragraph_break();
    assert_eq!(e.document().block_count(), 2);
    assert_eq!(cells(&e, 1), owned(&[&["a\nx\ny\n1", "b1"], &["a2", "b2"]]));
    sound(&e);

    // `delete_range_impl`'s merge: an end inside a table empties the rows it
    // covers there, the rest goes, nothing is merged.
    let mut e = ed(vec![para("above"), t(), para("below")]);
    let into = at(&e, 1, 1, 0, 1);
    e.set_selection(Selection::new(p(0, 2), into));
    assert!(e.delete_selection());
    assert_eq!(texts(&e)[0], "ab");
    assert_eq!(cells(&e, 1), owned(&[&["", ""], &["", ""]]));
    assert_eq!(texts(&e)[2], "below");
    sound(&e);
    let mut e = ed(vec![para("above"), t(), para("below")]);
    let from = at(&e, 1, 1, 1, 1);
    e.set_selection(Selection::new(from, p(2, 2)));
    e.delete_selection();
    assert_eq!(cells(&e, 1), owned(&[&["a1", "b1"], &["", ""]]));
    assert_eq!(texts(&e)[2], "low");
    assert_eq!(e.selection(), Selection::caret(at(&e, 1, 1, 0, 0)));
    sound(&e);
    // From outside to outside: the table goes whole.
    let mut e = ed(vec![para("above"), t(), para("below")]);
    e.set_selection(Selection::new(p(0, 2), p(2, 2)));
    e.delete_selection();
    assert_eq!(texts(&e), vec!["ablow"]);
    sound(&e);
    // A range from a table's start to text below covers it; one from text
    // above to its start leaves it.
    let mut e = ed(vec![para("above"), t(), para("below")]);
    e.set_selection(Selection::new(p(1, 0), p(2, 2)));
    e.delete_selection();
    assert_eq!(texts(&e), vec!["above", "low"]);
    let mut e = ed(vec![para("above"), t(), para("below")]);
    e.set_selection(Selection::new(p(0, 2), p(1, 0)));
    e.delete_selection();
    assert_eq!(texts(&e)[0], "ab");
    assert_eq!(cells(&e, 1), owned(&[&["a1", "b1"], &["a2", "b2"]]));
    sound(&e);
    // Select All and Delete in a document that begins and ends with a table.
    let mut e = ed(vec![t(), para("middle"), t()]);
    e.select_all();
    e.delete_selection();
    assert_eq!(e.document().block_count(), 1);
    assert!(!e.document().blocks()[0].is_table());
    sound(&e);
    // Two tables, a range from inside one to inside the other.
    let mut e = ed(vec![t(), t()]);
    let from = at(&e, 0, 1, 1, 1);
    let to = at(&e, 1, 0, 0, 1);
    e.set_selection(Selection::new(from, to));
    e.delete_selection();
    assert_eq!(cells(&e, 0), owned(&[&["a1", "b1"], &["", ""]]));
    assert_eq!(cells(&e, 1), owned(&[&["", ""], &["a2", "b2"]]));
    sound(&e);

    // `merge_with_next`: Backspace at the start of the paragraph below a
    // table goes into its last cell, Delete at the end of the block above
    // into its first; an empty paragraph goes in the same step.
    let mut e = ed(vec![para("above"), t(), para("below")]);
    e.set_caret(p(2, 0));
    assert!(!e.backspace());
    assert_eq!(
        e.selection(),
        Selection::caret(p(1, e.document().blocks()[1].len()))
    );
    e.set_caret(p(0, 5));
    assert!(!e.delete_forward());
    assert_eq!(e.selection(), Selection::caret(p(1, 0)));
    assert_eq!(texts(&e)[0], "above");
    assert_eq!(texts(&e)[2], "below");
    let mut e = ed(vec![t(), para("")]);
    e.set_caret(p(1, 0));
    assert!(e.backspace());
    assert_eq!(e.document().block_count(), 1);
    assert_eq!(
        e.selection(),
        Selection::caret(p(0, e.document().blocks()[0].len()))
    );
    sound(&e);

    // `delete_forward`'s removal of an empty block above text: Delete in an
    // empty one-cell table above text keeps the table; in an empty
    // paragraph above a table the paragraph goes, the caret into the table.
    let mut e = ed(vec![Block::table(1, 1, false), para("text")]);
    e.set_caret(p(0, 0));
    assert!(!e.delete_forward());
    assert!(e.document().blocks()[0].is_table());
    let mut e = ed(vec![para(""), t()]);
    e.set_caret(p(0, 0));
    assert!(e.delete_forward());
    assert_eq!(e.document().block_count(), 1);
    assert_eq!(e.selection(), Selection::caret(p(0, 0)));
    sound(&e);

    // `Block::replace_text`'s same-length branch: per cell.
    let mut b = t();
    let len = b.len();
    assert!(b.replace_text(0..len, "A1|B1|A2|B2", &InlineAttrs::default()));
    assert_eq!(grid(&b), owned(&[&["A1", "B1"], &["A2", "B2"]]));
    b.check().unwrap();

    // A fragment from a range: a range inside one cell is a paragraph, one
    // across cells of one table the rectangle of them, a table at an end
    // its covered rows, a table in the middle whole.
    let d = Document::from_blocks(vec![para("above"), t(), para("below"), t()]);
    let tb = &d.blocks()[1];
    let c = |row, column| tb.cell_range(Cell::new(row, column)).unwrap();
    let f = d.fragment(TextRange::in_block(1, c(1, 1).start, c(1, 1).end));
    assert_eq!(f.blocks().len(), 1);
    assert_eq!(f.blocks()[0].kind(), &BlockKind::Paragraph);
    assert_eq!(f.blocks()[0].text(), "b2");
    let f = d.fragment(TextRange::in_block(1, c(0, 1).start + 1, c(1, 1).start + 1));
    assert_eq!(grid(&f.blocks()[0]), owned(&[&["b1"], &["b2"]]));
    let f = d.fragment(TextRange::new(p(0, 2), p(1, c(0, 1).start)));
    assert_eq!(f.blocks()[0].text(), "ove");
    assert_eq!(grid(&f.blocks()[1]), owned(&[&["a1", "b1"]]));
    let f = d.fragment(TextRange::new(p(1, c(1, 0).start), p(2, 2)));
    assert_eq!(grid(&f.blocks()[0]), owned(&[&["a2", "b2"]]));
    assert_eq!(f.blocks()[1].text(), "be");
    let f = d.fragment(TextRange::new(p(0, 2), p(3, 0)));
    assert_eq!(f.blocks().len(), 3);
    assert_eq!(grid(&f.blocks()[1]), owned(&[&["a1", "b1"], &["a2", "b2"]]));
    let f = d.fragment(TextRange::new(p(2, 0), d.end()));
    assert_eq!(grid(&f.blocks()[1]), owned(&[&["a1", "b1"], &["a2", "b2"]]));
    let f = d.fragment(TextRange::new(p(1, d.blocks()[1].len()), p(2, 3)));
    assert_eq!(f.blocks().len(), 1);
    assert_eq!(f.blocks()[0].text(), "bel");
    for b in f.blocks() {
        b.check().unwrap();
    }
    // Copied and pasted back elsewhere the rows come in as a table.
    let mut e = EditorState::new(d.clone());
    e.set_selection(Selection::new(p(0, 2), p(1, c(0, 1).start)));
    let copied = e.copy();
    e.set_caret(p(2, 5));
    e.paste(&copied);
    sound(&e);

    // Turn Into a paragraph splits a code block into lines; a table beside
    // it is not touched.
    let mut e = ed(vec![kb(BlockKind::code(), "x\ny"), t()]);
    e.select_all();
    e.set_block_kind(BlockKind::Paragraph);
    assert_eq!(texts(&e)[..2], ["x", "y"]);
    assert_eq!(shape(&e, 2), (2, 2));
    sound(&e);

    // `set_kind` never makes or unmakes a table.
    let mut b = t();
    b.set_kind(BlockKind::Paragraph);
    assert!(b.is_table());
    let mut b = para("x");
    b.set_kind(BlockKind::Table(Table::new(2, false)));
    assert!(!b.is_table());
}

#[test]
fn the_shape_changes_keep_every_invariant_and_every_cells_text() {
    let mut b = table(&[&["a", "b"], &["c", "d"]]);
    assert_eq!(b.insert_rows(1, 2), 2);
    assert_eq!(
        grid(&b),
        owned(&[&["a", "b"], &["", ""], &["", ""], &["c", "d"]])
    );
    assert!(b.remove_rows(1..3));
    assert!(!b.remove_rows(0..2), "never the last row");
    assert_eq!(b.insert_columns(1, 1), 1);
    assert_eq!(grid(&b), owned(&[&["a", "", "b"], &["c", "", "d"]]));
    assert!(!b.as_table().unwrap().widths_set());
    assert!(b.remove_columns(1..2));
    assert!(!b.remove_columns(0..2), "never the last column");
    assert!(b.move_rows(1..2, 0));
    assert_eq!(grid(&b), owned(&[&["c", "d"], &["a", "b"]]));
    b.check().unwrap();
    // Widths: set, kept through a new column (an equal share for it, the
    // others giving way in proportion) and a removed one, and cleared.
    assert!(b.set_column_widths(Some(&[700, 300])));
    assert_eq!(&*b.as_table().unwrap().widths(), &[700, 300]);
    b.insert_columns(2, 1);
    assert_eq!(&*b.as_table().unwrap().widths(), &[466, 200, 334]);
    b.check().unwrap();
    b.remove_columns(0..1);
    assert_eq!(&*b.as_table().unwrap().widths(), &[374, 626]);
    assert!(b.set_column_widths(None));
    assert!(!b.as_table().unwrap().widths_set());
    assert_eq!(&*b.as_table().unwrap().widths(), &[500, 500]);
    // Widths below the minimum or not summing are rescaled.
    b.set_column_widths(Some(&[1, 5000]));
    assert_eq!(&*b.as_table().unwrap().widths(), &[25, 975]);
    // Alignment and the header row.
    assert!(b.set_column_align(1..2, Alignment::Right));
    b.set_column_align(0..1, Alignment::Justify);
    assert_eq!(
        b.as_table().unwrap().aligns(),
        &[Alignment::Left, Alignment::Right]
    );
    assert!(b.set_header(true));
    assert!(!b.set_header(true));
    b.check().unwrap();
    // Filling grows the table and replaces what the cells held.
    let mut b = table(&[&["a", "b"]]);
    assert!(b.fill_cells(
        Cell::new(0, 1),
        vec![vec![para("x"), para("y")], vec![para("z")],],
    ));
    assert_eq!(grid(&b), owned(&[&["a", "x", "y"], &["", "z", ""]]));
    b.check().unwrap();
    // Past the limits what does not fit is joined into the last column.
    let mut b = table(&[&["a"]]);
    let wide: Vec<Block> = (0..MAX_COLUMNS + 2).map(|i| para(&i.to_string())).collect();
    assert!(!b.fill_cells(Cell::new(0, 0), vec![wide]));
    assert_eq!(b.column_count(), MAX_COLUMNS);
    assert_eq!(grid(&b)[0][MAX_COLUMNS - 1], "19 20 21");
    b.check().unwrap();
    // A sub-table of a rectangle keeps its columns' alignment and widths.
    let mut b = table(&[&["a", "b", "c"], &["d", "e", "f"]]);
    b.set_column_widths(Some(&[200, 300, 500]));
    b.set_column_align(2..3, Alignment::Center);
    b.set_header(true);
    let part = b
        .sub_table(&CellRect {
            rows: 1..2,
            columns: 1..3,
        })
        .unwrap();
    assert_eq!(grid(&part), owned(&[&["e", "f"]]));
    let pt = part.as_table().unwrap();
    assert_eq!(&*pt.widths(), &[375, 625]);
    assert_eq!(pt.aligns(), &[Alignment::Left, Alignment::Center]);
    assert!(!pt.header(), "the header row is not among them");
    part.check().unwrap();
}

/// A table of `rows` rows and `columns` columns, a bold word and a plain one in every cell.
fn a_bold_word_in_every_cell(rows: usize, columns: usize) -> Block {
    let bold = InlineAttrs::default().with(crate::InlineStyle::Bold);
    let cells: Vec<Vec<Block>> = (0..rows)
        .map(|r| {
            (0..columns)
                .map(|c| {
                    Block::new(BlockKind::Paragraph)
                        .with_span("Row", bold.clone())
                        .with_span(&format!(" {r}.{c}"), InlineAttrs::default())
                })
                .collect()
        })
        .collect();
    let table = Block::table_with_cells(Table::new(columns, false), cells);
    assert_eq!(table.runs().len(), 2 * rows * columns);
    table
}

/// A table of many cells with formatting in every cell is read and written in time linear in
/// its cells and runs. Cutting it into cells walked the runs from the start for every cell,
/// at every load (`repair_table`) and every JSON save (`cell_runs_of`): 50,000 cells of
/// 100,000 runs were saved in 13.2 s and loaded in 13.5 s in a debug build, 0.1 s and 0.3 s
/// since they are walked once.
#[test]
fn a_table_of_many_cells_with_marks_loads_and_saves_in_linear_time() {
    let table = a_bold_word_in_every_cell(2_500, 20);
    let d = Document::from_blocks(vec![Block::paragraph("before"), table]);
    let t = std::time::Instant::now();
    let json = d.to_json();
    let saved = t.elapsed();
    let t = std::time::Instant::now();
    let back = Document::from_json(&json).expect("loads");
    let loaded = t.elapsed();
    eprintln!("saved in {saved:?}, loaded in {loaded:?}");
    assert_eq!(back.blocks()[1].text(), d.blocks()[1].text());
    assert_eq!(back.blocks()[1].runs(), d.blocks()[1].runs());
    assert!(
        saved < std::time::Duration::from_secs(5) && loaded < std::time::Duration::from_secs(5),
        "saved in {saved:?}, loaded in {loaded:?}"
    );
}

/// A row of many more cells than its table has columns, each with a mark, is joined into its
/// last cell in linear time (each join normalized every run already there).
#[test]
fn many_extra_cells_with_marks_are_joined_in_linear_time() {
    let bold = InlineAttrs::default().with(crate::InlineStyle::Bold);
    let n = 30_000;
    let row: Vec<Block> = (0..n)
        .map(|_| Block::new(BlockKind::Paragraph).with_span("x", bold.clone()))
        .collect();
    let t = std::time::Instant::now();
    let b = Block::table_with_cells(Table::new(2, false), vec![row]);
    let took = t.elapsed();
    eprintln!("joined in {took:?}");
    // The second cell holds every extra cell, a plain space between two.
    let run = |attrs: &InlineAttrs| crate::Run {
        len: 1,
        attrs: attrs.clone(),
    };
    let plain = InlineAttrs::default();
    let mut text = format!("x{CELL_END}x");
    let mut runs = vec![run(&bold), run(&plain), run(&bold)];
    for _ in 2..n {
        text.push_str(" x");
        runs.push(run(&plain));
        runs.push(run(&bold));
    }
    assert_eq!(b.text(), text);
    assert_eq!(b.runs(), runs);
    b.check().expect("a whole table");
    assert!(
        took < std::time::Duration::from_secs(5),
        "joined in {took:?}"
    );
}

/// A block built span by span (an answer with formatting, a cell an agent rewrites) takes
/// time linear in its spans: each one normalized every run already there.
#[test]
fn a_block_of_many_spans_is_built_in_linear_time() {
    let bold = InlineAttrs::default().with(crate::InlineStyle::Bold);
    let n = 30_000;
    let t = std::time::Instant::now();
    let mut b = Block::new(BlockKind::Paragraph);
    for i in 0..n {
        let attrs = if i % 2 == 0 {
            &bold
        } else {
            &InlineAttrs::default()
        };
        b = b.with_span("x", attrs.clone());
    }
    let took = t.elapsed();
    eprintln!("built in {took:?}");
    assert_eq!(b.runs().len(), n);
    assert!(
        took < std::time::Duration::from_secs(5),
        "built in {took:?}"
    );
}

/// What the load and the JSON save of the largest table the app makes cost, a bold word in
/// every cell: `cargo test --release -p innerword-core -- --ignored --nocapture
/// the_load_and_the_save_of_a_large_table`.
#[test]
#[ignore = "a measurement, for a release build"]
fn the_load_and_the_save_of_a_large_table() {
    for (rows, columns) in [(250, 20), (500, 20), (1_000, 20)] {
        let table = a_bold_word_in_every_cell(rows, columns);
        let d = Document::from_blocks(vec![Block::paragraph("before"), table]);
        let json = d.to_json();
        let median = |f: &dyn Fn()| {
            let mut times: Vec<_> = (0..7)
                .map(|_| {
                    let t = std::time::Instant::now();
                    f();
                    t.elapsed()
                })
                .collect();
            times.sort();
            times[3]
        };
        let saved = median(&|| assert_eq!(d.to_json().len(), json.len()));
        let loaded = median(&|| {
            Document::from_json(&json).expect("loads");
        });
        eprintln!(
            "{rows} x {columns}, {} runs, {} bytes: saved in {saved:.1?}, loaded in {loaded:.1?}",
            d.blocks()[1].runs().len(),
            json.len()
        );
    }
}
