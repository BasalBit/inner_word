#![allow(non_snake_case)]

//! Tables: one block whose text holds its cells, a separator between two
//! cells of a row and another between two rows (docs/tables-design.md,
//! 3.10). `▦ a¦b‖c¦d` is two rows of two cells. A separator is a newline
//! cell to Vim: the lines of a table are the lines of its cells, and no
//! command that works on text ever changes the shape of a table.

use crate::harness::*;
use innerword_core::{Block, Cell};

#[test]
fn the_notation_reads_back_what_it_writes() {
    for buffer in [
        "▦ |a¦b‖c¦d",
        "▦ a¦b‖|c¦d",
        "x\n▦ a↵b¦|‖c¦d\ny",
        "▦ **a**¦__|b__",
        "▦ |",
    ] {
        let s = Session::new(buffer);
        assert_eq!(s.buffer(), buffer);
        s.check_invariants().unwrap();
        assert!(s.ed.document().blocks().iter().any(|b| b.is_table()));
    }
    let s = Session::new("▦ a¦b‖c¦d");
    let table = &s.ed.document().blocks()[0];
    assert_eq!(table.row_count(), 2);
    assert_eq!(table.column_count(), 2);
}

#[test]
fn zero_and_dollar_stay_in_the_cell() {
    run(&[
        c("▦ ab|c¦def", "0", "▦ |abc¦def"),
        c("▦ ab|c¦def", "$", "▦ ab|c¦def"),
        c("▦ |abc¦def", "$", "▦ ab|c¦def"),
        c("▦ abc¦d|ef", "0", "▦ abc¦|def"),
        c("▦ abc¦|def", "$", "▦ abc¦de|f"),
        c("▦ abc¦de|f", "$", "▦ abc¦de|f"),
        c("▦ |¦b", "$", "▦ |¦b"),
        c("▦ |¦b", "0", "▦ |¦b"),
        c("▦ a↵b|c¦d", "0", "▦ a↵|bc¦d"),
        c("▦ a|b↵cd¦e", "$", "▦ a|b↵cd¦e"),
        c("▦   a|b¦c", "^", "▦   |ab¦c"),
        c("▦ a¦b‖c¦d|", "0", "▦ a¦b‖c¦|d"),
        // An operator with them stays in the cell too.
        c("▦ a|bc¦def", "d$", "▦ |a¦def"),
        c("▦ a|bc¦def", "d0", "▦ |bc¦def"),
        c("▦ abc¦d|ef", "d0", "▦ abc¦|ef"),
        c("▦ one |two¦three", "dw", "▦ one| ¦three"),
        c("▦ one t|wo¦three", "de", "▦ one |t¦three"),
        c("▦ |one two¦three", "cwX<Esc>", "▦ |X two¦three"),
        c("▦ one |two¦three", "yw", "▦ one |two¦three").regs(&[('"', "two")]),
    ]);
}

#[test]
fn the_normal_mode_caret_never_stands_on_a_separator() {
    let keys = [
        "l", "h", "w", "b", "e", "$", "0", "j", "k", "x", "X", "dd", "u", "A<Esc>", "i<Esc>", "gg",
        "G", "~", "r1", "D", "C<Esc>", "S<Esc>", "yyp", "J", "}", "{", "o<Esc>", "O<Esc>",
    ];
    for buffer in ["▦ a¦b‖c¦d", "▦ |¦‖¦", "▦ ab|c¦de↵f¦‖g¦", "x\n▦ ab¦|‖c¦d\ny"]
    {
        for first in keys {
            for second in keys {
                let mut s = Session::new(buffer);
                s.keys(first);
                s.check_invariants()
                    .unwrap_or_else(|e| panic!("{buffer:?} {first}: {e}"));
                s.keys(second);
                s.check_invariants()
                    .unwrap_or_else(|e| panic!("{buffer:?} {first}{second}: {e}"));
                let caret = s.vim.caret(&s.ed);
                let doc = s.ed.document();
                let t = doc.blocks()[caret.block].text();
                if doc.blocks()[caret.block].is_table() && caret.offset < t.len() {
                    assert!(
                        !matches!(t.as_bytes()[caret.offset], 0x1E | 0x1F)
                            || caret.offset == text_line_start(t, caret.offset),
                        "{buffer:?} {first}{second}: caret on a separator at {caret:?} in {t:?}"
                    );
                }
            }
        }
    }
}

/// The start of the line holding `offset`.
fn text_line_start(t: &str, offset: usize) -> usize {
    innerword_core::text::line_start(t, offset)
}

#[test]
fn j_and_k_move_between_cells() {
    run(&[
        // The cell below, and the line below in a cell first.
        c("▦ a|b¦cd‖ef¦gh", "j", "▦ ab¦cd‖e|f¦gh"),
        c("▦ ab¦|cd‖ef¦gh", "j", "▦ ab¦cd‖ef¦|gh"),
        c("▦ ab¦cd‖e|f¦gh", "k", "▦ a|b¦cd‖ef¦gh"),
        c("▦ a|b↵cd¦x‖ef¦gh", "j", "▦ ab↵c|d¦x‖ef¦gh"),
        c("▦ ab↵c|d¦x‖ef¦gh", "j", "▦ ab↵cd¦x‖e|f¦gh"),
        c("▦ ab↵c|d¦x‖ef¦gh", "k", "▦ a|b↵cd¦x‖ef¦gh"),
        // Out of the table at its first and last rows.
        c("x\n▦ a|b¦cd", "k", "|x\n▦ ab¦cd"),
        c("▦ ab¦cd‖e|f¦gh\ny", "j", "▦ ab¦cd‖ef¦gh\n|y"),
        c("▦ ab¦cd‖ef¦g|h\ny", "j", "▦ ab¦cd‖ef¦gh\n|y"),
        // With an operator j and k take the line they go to, the cell
        // below (above), and the rectangle between the two cells: the
        // cells beside them stay.
        c("▦ a|b¦cd‖ef¦gh", "dj", "▦ |¦cd‖¦gh"),
        c("▦ ab¦c|d‖ef¦gh", "dj", "▦ ab¦|‖ef¦"),
        c("▦ ab¦cd‖e|f¦gh", "dk", "▦ |¦cd‖¦gh"),
        c("▦ a|b↵x¦cd‖ef¦gh", "dj", "▦ |¦cd‖ef¦gh"),
        c("▦ ab↵|x¦cd‖ef¦gh", "dj", "▦ |¦cd‖¦gh"),
        c("▦ ab¦cd‖ef↵|x¦gh", "dk", "▦ ab¦cd‖|¦gh"),
        // (At the last line of the document j cannot move: nothing.)
        c("▦ ab¦cd‖ef↵|x¦gh", "dj", "▦ ab¦cd‖ef↵|x¦gh"),
        // Counted lines (`3dd`) go in reading order instead, and what was
        // counted is what changes: here the two cells, not the rectangle.
        c("▦ ab¦c|d‖ef¦gh", "2dd", "▦ ab¦|‖¦gh"),
    ]);
}

#[test]
fn o_opens_a_line_in_the_cell() {
    run(&[
        c("▦ a|b¦cd", "oX<Esc>", "▦ ab↵|X¦cd"),
        c("▦ a|b¦cd", "OX<Esc>", "▦ |X↵ab¦cd"),
        c("▦ a|b↵cd¦e", "oX<Esc>", "▦ ab↵|X↵cd¦e"),
        c("▦ ab↵c|d¦e", "oX<Esc>", "▦ ab↵cd↵|X¦e"),
        c("▦ a|b¦cd", "2oX<Esc>", "▦ ab↵X↵|X¦cd"),
        c("▦ a|b¦cd", "o", "▦ ab↵|¦cd").insert(),
        c("▦ a¦b‖c|¦d", "oX<Esc>", "▦ a¦b‖c↵|X¦d"),
        c("▦ a|b¦cd", "oX<Esc>.", "▦ ab↵X↵|X¦cd"),
    ]);
}

#[test]
fn dd_in_a_table_never_removes_the_table() {
    run(&[
        // A cell's only line: emptied, the cell stays.
        c("▦ a|b¦cd", "dd", "▦ |¦cd").regs(&[('"', "ab\n")]),
        c("▦ ab¦c|d", "dd", "▦ ab¦|"),
        // One line of several: the line goes with its break.
        c("▦ a↵|b↵c¦x", "dd", "▦ a↵|c¦x"),
        c("▦ |a↵b¦x", "dd", "▦ |b¦x"),
        c("▦ a↵|b¦x", "dd", "▦ |a¦x"),
        c("▦ a↵b↵|c¦x", "dd", "▦ a↵|b¦x"),
        // The table's first and last lines.
        c("▦ |a¦b‖c¦d", "dd", "▦ |¦b‖c¦d"),
        c("▦ a¦b‖c¦|d", "dd", "▦ a¦b‖c¦|"),
        // A 1x1 table.
        c("▦ a|b", "dd", "▦ |"),
        c("▦ |", "dd", "▦ |"),
        // Not a block of text around it.
        c("x\n▦ a|b¦c\ny", "dd", "x\n▦ |¦c\ny"),
        // Undo brings the line back.
        c("▦ a↵|b¦x", "ddu", "▦ a↵|b¦x"),
        // A count inside one cell.
        c("▦ |a↵b↵c¦x", "2dd", "▦ |c¦x"),
        // Past the cell: the lines go in reading order, so the next unit is
        // the cell beside it and the two cells are emptied.
        c("▦ |a↵b¦x", "5dd", "▦ |¦"),
    ]);
}

#[test]
fn a_count_of_dd_from_a_table_to_text_below_empties_its_rows() {
    // A line unit is a cell's line, in reading order: the count walks the
    // cells and then the paragraphs. The rows it reaches are emptied (a
    // table keeps its shape), the paragraphs below are removed.
    run(&[
        c("▦ a‖|b\nx\ny", "2dd", "▦ a‖|\ny"),
        c("▦ a‖|b\nx\ny", "3dd", "▦ a‖|"),
        c("▦ |a‖b\nx\ny", "3dd", "▦ |‖\ny"),
        c("▦ a¦b‖c¦|d\nx\ny", "2dd", "▦ a¦b‖|¦\ny"),
        c("▦ a¦b‖|c¦d\nx\ny", "3dd", "▦ a¦b‖|¦\ny"),
        // The rows' text is in the register as a table, the paragraph
        // after it.
        c("▦ a‖|b\nx\ny", "2dd", "▦ a‖|\ny").regs(&[('"', "▦ b\nx\n")]),
        c("▦ a‖|b\nx\ny", "2ddu", "▦ a‖|b\nx\ny"),
    ]);
}

#[test]
fn a_count_of_dd_from_above_to_below_a_table_removes_it() {
    // Both ends outside the table: it goes whole, as a block.
    run(&[
        c("|x\n▦ a¦b\ny\nz", "4dd", "|z"),
        c("|x\n▦ a¦b‖c¦d\ny\nz", "6dd", "|z"),
        c("|x\n▦ a¦b\ny", "4dd", "|"),
        c("|x\n▦ a¦b\ny\nz", "4ddu", "|x\n▦ a¦b\ny\nz"),
        // One end inside: never the table.
        c("|x\n▦ a¦b\ny", "dj", "▦ |¦\ny"),
        c("x\n▦ a¦b\n|y", "dk", "x\n▦ |¦"),
    ]);
}

#[test]
fn colon_d_in_a_table_clears_the_line_and_colon_m_says_why() {
    run(&[
        c("▦ a|b¦cd", ":d<CR>", "▦ |¦cd"),
        c("▦ a↵|b¦cd", ":d<CR>", "▦ |a¦cd"),
        // A range that names the table without the cursor in it empties
        // every cell.
        c("x\n▦ ab¦cd\ny", ":2d<CR>", "x\n▦ |¦\ny"),
        // A range from outside to outside takes the table whole.
        c("|x\n▦ ab¦cd\ny", ":1,3d<CR>", "|"),
        c("x\n▦ a|b¦cd\ny", ":m0<CR>", "x\n▦ a|b¦cd\ny").message("Not in a table"),
        c("x\n▦ a|b¦cd\ny", ":t0<CR>", "x\n▦ a|b¦cd\ny").message("Not in a table"),
        c("x\n▦ a|b¦cd\ny", ":2,3m0<CR>", "x\n▦ a|b¦cd\ny").message("Not in a table"),
        c("x\n▦ a|b¦cd\ny", ":1,2t3<CR>", "x\n▦ a|b¦cd\ny").message("Not in a table"),
        // A table inside a range with both ends outside moves as a block.
        c("|x\n▦ ab¦cd\ny\nz", ":1,3m4<CR>", "z\nx\n▦ ab¦cd\n|y").message("3 moved"),
    ]);
}

#[test]
fn gUU_g_tilde_tilde_and_tilde_over_cells_keep_every_cell_in_place() {
    // (`ß` becomes `ẞ`, as in Vim: one character, but three bytes where it
    // had two, so what follows it moves; each cell is changed on its own.)
    run(&[
        // A line is a cell's line: the other cells stay.
        c("▦ a|b¦cd", "gUU", "▦ |AB¦cd"),
        c("▦ ab¦c|d", "g~~", "▦ ab¦|CD"),
        c("▦ AB¦C|D", "guu", "▦ AB¦|cd"),
        c("▦ |ßß¦x", "gUU", "▦ |ẞẞ¦x"),
        c("▦ a¦|ß‖c¦d", "gUU", "▦ a¦|ẞ‖c¦d"),
        c("▦ |ß↵ß¦ß", "gUj", "▦ |ẞ↵ẞ¦ß"),
        // j and k go by the grid, to the cell below (above): the two
        // cells are changed and the cells beside them stay.
        c("▦ |ß¦ß‖ß¦ß", "gUj", "▦ |ẞ¦ß‖ẞ¦ß"),
        c("▦ ß¦ß‖ß¦|ß", "gUk", "▦ ß¦|ẞ‖ß¦ẞ"),
        c("▦ |ß¦ß‖ß¦ß", "gU3j", "▦ |ẞ¦ß‖ẞ¦ß"),
        // A count of lines goes in reading order, as `dd` counts.
        c("▦ |ß¦ß‖ß¦ß", "3gUU", "▦ |ẞ¦ẞ‖ẞ¦ß"),
        c("▦ |ß¦ß‖ß¦ß", "4gUU", "▦ |ẞ¦ẞ‖ẞ¦ẞ"),
        // ~ steps in the cell and stops at its end.
        c("▦ |ab¦cd", "~", "▦ A|b¦cd"),
        c("▦ a|b¦cd", "~", "▦ a|B¦cd"),
        c("▦ |ab¦cd", "5~", "▦ A|B¦cd"),
        c("▦ |ß¦cd", "~", "▦ |ẞ¦cd"),
        c("▦ |ßa¦cd", "2~", "▦ ẞ|A¦cd"),
        c("▦ a|b↵cd¦e", "5~", "▦ a|B↵cd¦e"),
        // Over text and a table.
        c("▦ |ab¦cd\nxy", "gUj", "▦ |AB¦CD\nXY"),
        c("▦ |ab¦cd\nxy", "2gUU", "▦ |AB¦CD\nxy"),
        c("▦ ab¦c|d\nxy", "gUj", "▦ AB¦C|D\nXY"),
        c("|xy\n▦ ab¦cd", "gUj", "|XY\n▦ AB¦CD"),
        // gU of a word is inside its cell.
        c("▦ |ab cd¦ef", "gUw", "▦ |AB cd¦ef"),
        c("▦ ab |cd¦ef", "gUe", "▦ ab |CD¦ef"),
    ]);
}

#[test]
fn visual_gU_over_a_rectangle_changes_each_cell() {
    run(&[
        c("▦ |ß¦ß‖ß¦ß", "VjU", "▦ |ẞ¦ß‖ẞ¦ß"),
        // `w` goes into the next cell, `j` down: all four corners.
        c("▦ |ß¦ß‖ß¦ß", "vwjU", "▦ |ẞ¦ẞ‖ẞ¦ẞ"),
        c("▦ |ab¦cd‖ef¦gh", "vwjU", "▦ |AB¦CD‖EF¦GH"),
        c("▦ |ab¦cd‖ef¦gh", "vwjl~", "▦ |AB¦CD‖EF¦GH"),
        c("▦ |ab¦cd‖ef¦gh", "vwjrx", "▦ |xx¦xx‖xx¦xx"),
        c("▦ |AB¦CD‖EF¦GH", "vwju", "▦ |ab¦cd‖ef¦gh"),
        // One column, one row, one cell.
        c("▦ |ab¦cd‖ef¦gh", "vjU", "▦ |AB¦cd‖EF¦gh"),
        c("▦ |ab¦cd‖ef¦gh", "vwU", "▦ |AB¦CD‖ef¦gh"),
        c("▦ a|b¦cd‖ef¦gh", "vU", "▦ a|B¦cd‖ef¦gh"),
        c("▦ |ab¦cd‖ef¦gh", "Vrx", "▦ |xx¦cd‖ef¦gh"),
        // A line selection from outside into the table: the rows to it.
        c("x\n▦ |ab¦cd‖ef¦gh", "kVjU", "|X\n▦ AB¦CD‖ef¦gh"),
        c("x\n▦ |ab¦cd‖ef¦gh", "kVjjU", "|X\n▦ AB¦CD‖EF¦GH"),
    ]);
}

#[test]
fn visual_mode_across_cells_is_a_rectangle() {
    run(&[
        c("▦ |ab¦cd‖ef¦gh", "vwjd", "▦ |¦‖¦"),
        c("▦ |ab¦cd‖ef¦gh", "vjd", "▦ |¦cd‖¦gh"),
        c("▦ |ab¦cd‖ef¦gh", "vjy", "▦ |ab¦cd‖ef¦gh").regs(&[('"', "▦ ab‖ef")]),
        c("▦ |ab¦cd‖ef¦gh", "vwjx", "▦ |¦‖¦"),
        c("▦ ab¦|cd‖ef¦gh", "vjd", "▦ ab¦|‖ef¦"),
        c("▦ ab¦cd‖|ef¦gh", "vkd", "▦ |¦cd‖¦gh"),
        c("▦ ab¦cd‖ef¦g|h", "vkd", "▦ ab¦|‖ef¦"),
        // A selection from one cell to another cell of the same row.
        c("▦ a|b¦cd‖ef¦gh", "vwd", "▦ |¦‖ef¦gh"),
        // Inside a cell it is a plain selection.
        c("▦ |abc¦d", "vld", "▦ |c¦d"),
        c("▦ |abc¦d", "v$d", "▦ |¦d"),
        c("▦ a↵b|c¦d", "vkd", "▦ |¦d"),
        c("▦ a↵b|c¦d", "vyP", "▦ a↵b|cc¦d"),
    ]);
}

#[test]
fn J_stops_at_the_last_line_of_a_cell() {
    run(&[
        // Lines of a cell join as lines of a code block do.
        c("▦ |a↵b¦x", "J", "▦ a| b¦x"),
        c("▦ |a↵b↵c¦x", "3J", "▦ a b| c¦x"),
        c("▦ |a↵b↵c¦x", "5J", "▦ a b| c¦x"),
        c("▦ |a↵  b¦x", "J", "▦ a| b¦x"),
        c("▦ |a↵b↵c¦x", "gJ", "▦ a|b↵c¦x"),
        // The last line of a cell: nothing to join, the next cell is not
        // the next line of a paragraph.
        c("▦ |a¦b", "J", "▦ |a¦b").bell(true),
        c("▦ a↵|b¦c", "J", "▦ a↵|b¦c").bell(true),
        c("▦ |ab¦cd‖ef¦gh", "3J", "▦ |ab¦cd‖ef¦gh"),
        // A table's last line, with a paragraph below: not joined.
        c("▦ a¦|b\nx", "J", "▦ a¦|b\nx").bell(true),
        // The paragraph above is not joined to the table.
        c("|x\n▦ a¦b", "J", "|x\n▦ a¦b").bell(true),
        // Undo.
        c("▦ |a↵b¦x", "Ju", "▦ |a↵b¦x"),
        // Visual J inside a cell.
        c("▦ |a↵b↵c¦x", "VjjJ", "▦ a b| c¦x"),
    ]);
}

#[test]
fn p_of_a_cell_line_in_a_cell() {
    run(&[
        // yy in a cell, p below the current line of the cell.
        c("▦ |a↵b¦x", "yyp", "▦ a↵|a↵b¦x"),
        c("▦ a↵|b¦x", "yyp", "▦ a↵b↵|b¦x"),
        c("▦ |a↵b¦x", "yyP", "▦ |a↵a↵b¦x"),
        c("▦ a↵|b¦x", "yyP", "▦ a↵|b↵b¦x"),
        c("▦ |a↵b¦x", "yy2p", "▦ a↵|a↵a↵b¦x"),
        // A cell's only line goes into another cell below its line.
        c("▦ |ab¦x‖cd¦y", "yyjp", "▦ ab¦x‖cd↵|ab¦y"),
        c("▦ |ab¦x‖cd¦y", "yyjP", "▦ ab¦x‖|ab↵cd¦y"),
        // dd then p moves a line within a cell.
        c("▦ |a↵b↵c¦x", "ddp", "▦ b↵|a↵c¦x"),
        c("▦ |a↵b↵c¦x", "jddkP", "▦ |b↵a↵c¦x"),
        // Several lines, with their formatting.
        c("▦ |a↵b↵c¦x", "2yyjjp", "▦ a↵b↵c↵|a↵b¦x"),
        c("▦ **a**↵|b¦x", "kyyjp", "▦ **a**↵b↵**|a**¦x"),
        // gp puts the caret after the lines.
        c("▦ |a↵b¦x", "yygp", "▦ a↵a↵|b¦x"),
        // The register is lines of a cell.
        c("▦ |a↵b¦x", "yy", "▦ |a↵b¦x").regs(&[('"', "a\n")]),
        // The paste is one undo step.
        c("▦ |a↵b¦x", "yypu", "▦ |a↵b¦x"),
        // The last line of the cell, and the cell's end is never passed.
        c("▦ a↵|b¦x", "yy3p", "▦ a↵b↵|b↵b↵b¦x"),
    ]);
}

#[test]
fn p_of_a_cell_line_outside_a_table_makes_paragraphs() {
    run(&[
        c("▦ |a↵b¦x\nz", "yyGp", "▦ a↵b¦x\nz\n|a"),
        c("▦ |a↵b¦x\nz", "yyGP", "▦ a↵b¦x\n|a\nz"),
        c("▦ |a↵b¦x\nz", "2yyGp", "▦ a↵b¦x\nz\n|a\nb"),
        c("▦ **a**↵b¦x\nz", "yyGp", "▦ **a**↵b¦x\nz\n**|a**"),
        // A cell's line put in a code block goes in as paragraphs below it.
        c("▦ |a¦x\n~ c", "yyGp", "▦ a¦x\n~ c\n|a"),
        // And a line put into another table goes into its cell.
        c("▦ |a¦x\n▦ b¦y", "yyjp", "▦ a¦x\n▦ b↵|a¦y"),
    ]);
}

#[test]
fn p_of_whole_blocks_in_a_cell_goes_below_the_table() {
    run(&[
        // yy outside a table is whole blocks: below (above) the table.
        c("|x\n▦ a¦b", "yyjp", "x\n▦ a¦b\n|x"),
        c("|x\n▦ a¦b", "yyjP", "x\n|x\n▦ a¦b"),
        c("|x\n▦ a¦b‖c¦d", "yyjjp", "x\n▦ a¦b‖c¦d\n|x"),
        c("|x\ny\n▦ a¦b", "2yyjjp", "x\ny\n▦ a¦b\n|x\ny"),
        c("|x\n▦ a¦b", "yyj2p", "x\n▦ a¦b\n|x\nx"),
        // The caret of a one-cell table too.
        c("|x\n▦ a", "yyjp", "x\n▦ a\n|x"),
        // The clipboard's lines (a linewise plain text) are whole blocks.
        c("▦ |a¦b", "\"+p", "▦ a¦b\n|new").clip("new\n"),
        c("▦ |a¦b", "\"+P", "|new\n▦ a¦b").clip("new\n"),
        // A yanked row (a table of its own) put in another table goes
        // below that table, whole.
        c(
            "|x\n▦ a¦b\ny\n▦ c¦d",
            "yjGp",
            "x\n▦ a¦b\ny\n▦ c¦d\n|x\n▦ a¦b",
        ),
    ]);
}

#[test]
fn appending_to_a_register_never_merges_a_table() {
    // A yanked table (a rectangle of two rows), then a word appended: two
    // blocks, the word never in a cell.
    let mut s = Session::new("▦ |a¦b‖c¦d\nx");
    s.keys("vwj\"ay");
    assert_eq!(s.reg('a'), "▦ a¦b‖c¦d");
    s.keys("G\"Ayiw");
    assert_eq!(s.reg('a'), "▦ a¦b‖c¦d\nx");
    s.check_invariants().unwrap();
    // The other way round: a word, then a table.
    let mut s = Session::new("|x\n▦ a¦b‖c¦d");
    s.keys("\"ayiwjvwj\"Ay");
    assert_eq!(s.reg('a'), "x\n▦ a¦b‖c¦d");
    s.check_invariants().unwrap();
    // Two tables.
    let mut s = Session::new("▦ |a¦b\n▦ c¦d");
    s.keys("vw\"ay");
    s.keys("jvw\"Ay");
    assert_eq!(s.reg('a'), "▦ a¦b\n▦ c¦d");
    s.check_invariants().unwrap();
    // Putting it never makes a cell hold a table's text.
    s.keys("G\"ap");
    s.check_invariants().unwrap();
    assert!(
        s.ed.document()
            .blocks()
            .iter()
            .all(|b| !b.is_table() || b.column_count() == 2)
    );
    // Whole blocks, with a cell's line between: a paragraph each.
    let mut s = Session::new("|x\n▦ a¦b\ny");
    s.keys("\"ayyj\"Ayyj\"Ayy");
    assert_eq!(s.reg('a'), "x\na\ny\n");
    s.check_invariants().unwrap();
    // A table row taken with `yj` (whole blocks), then appended to.
    let mut s = Session::new("|x\n▦ a¦b\ny");
    s.keys("\"ayyjvw\"Ay");
    assert_eq!(s.reg('a'), "x\n▦ a¦b\n");
    s.check_invariants().unwrap();
}

#[test]
fn appending_cell_lines_keeps_them_cell_lines() {
    let mut s = Session::new("▦ |a↵b¦x");
    s.keys("\"ayyj\"Ayy");
    assert_eq!(s.reg('a'), "a↵b\n");
    s.check_invariants().unwrap();
    // Put in a cell: both lines go in as lines of the cell.
    s.keys("\"ap");
    assert_eq!(s.buffer(), "▦ a↵b↵|a↵b¦x");
    // A cell's line appended to whole blocks makes whole blocks: the
    // cell-lines flag goes.
    let mut s = Session::new("|x\n▦ a↵b¦x");
    s.keys("\"ayyjj\"Ayy");
    assert_eq!(s.reg('a'), "x\nb\n");
    s.keys("Gp");
    assert_eq!(s.buffer(), "x\n▦ a↵b¦x\n|x\nb");
    // Whole blocks appended to lines of a cell: whole blocks too.
    let mut s = Session::new("▦ |a↵b¦x\ny");
    s.keys("\"ayyG\"Ayy");
    assert_eq!(s.reg('a'), "a\ny\n");
    s.keys("gg\"ap");
    assert_eq!(s.buffer(), "▦ a↵b¦x\n|a\ny\ny");
    // Lines of one cell appended to lines of another cell.
    let mut s = Session::new("▦ |a¦b‖c¦d");
    s.keys("\"ayyj\"Ayy");
    assert_eq!(s.reg('a'), "a↵c\n");
    s.keys("\"ap");
    assert_eq!(s.buffer(), "▦ a¦b‖c↵|a↵c¦d");
}

#[test]
fn a_linewise_range_from_a_cell_to_text_below() {
    run(&[
        // `2dd` on a table's last row: the row emptied, the paragraph below
        // removed, the table's shape the same.
        c("▦ a¦b‖c¦|d\nx\ny", "2dd", "▦ a¦b‖|¦\ny"),
        c("▦ a‖|b\nx\ny", "2dd", "▦ a‖|\ny"),
        // `yy` of the same range, then `p` elsewhere: a table of that row
        // and the paragraph.
        c("▦ a¦b‖c¦|d\nx\ny", "2yyGp", "▦ a¦b‖c¦d\nx\ny\n▦ |c¦d\nx"),
        c("▦ a¦b‖c¦|d\nx\ny", "2yyGP", "▦ a¦b‖c¦d\nx\n▦ |c¦d\nx\ny"),
        // The rows of the register are a table of the row.
        c("▦ a¦b‖c¦|d\nx\ny", "2yy", "▦ a¦b‖c¦|d\nx\ny").regs(&[('"', "▦ c¦d\nx\n")]),
        // The same from a paragraph above into the table's first row.
        c("x\n▦ |a¦b‖c¦d\ny", "kyj", "|x\n▦ a¦b‖c¦d\ny").regs(&[('"', "x\n▦ a¦b\n")]),
        c("x\n▦ |a¦b‖c¦d\ny", "kdj", "▦ |¦‖c¦d\ny"),
        // And a delete that is undone is one step.
        c("▦ a¦b‖c¦|d\nx\ny", "2ddu", "▦ a¦b‖c¦|d\nx\ny"),
        // Visual Line from the table's last row to the paragraph below.
        c("▦ a¦b‖c¦|d\nx\ny", "Vjd", "▦ a¦b‖|¦\ny"),
        c("▦ a¦b‖c¦|d\nx\ny", "Vjy", "▦ a¦b‖|c¦d\nx\ny").regs(&[('"', "▦ c¦d\nx\n")]),
    ]);
}

#[test]
fn colon_s_with_backslash_r_in_a_cell_breaks_the_line_in_the_cell() {
    run(&[
        // The cell gains a line, the next block is the one after the table.
        c("▦ |a-b¦c\nx-y", ":s/-/\\r/<CR>", "▦ |a↵b¦c\nx-y"),
        c("▦ |a-b-c¦d\nx", ":s/-/\\r/g<CR>", "▦ |a↵b↵c¦d\nx"),
        c("▦ a¦|c-d‖e¦f\nx-y", ":s/-/\\r/<CR>", "▦ a¦|c↵d‖e¦f\nx-y"),
        // %s over a table and the paragraphs below changes each once.
        c(
            "▦ |a-b¦c-d\nx-y\nz-w",
            ":%s/-/\\r/<CR>",
            "▦ a↵b¦c↵d\nx\ny\nz\n|w",
        ),
        c(
            "|x-y\n▦ a-b¦c\nz-w",
            ":%s/-/\\r/<CR>",
            "x\ny\n▦ a↵b¦c\nz\n|w",
        ),
        // The same without \r is the same everywhere.
        c("▦ |a-b¦c-d\nx-y", ":%s/-/+/g<CR>", "▦ a+b¦c+d\n|x+y"),
        // Undo takes it all back.
        c("▦ |a-b¦c-d\nx-y", ":%s/-/\\r/g<CR>u", "▦ |a-b¦c-d\nx-y"),
    ]);
}

#[test]
fn replace_mode_at_a_cells_end_types_on() {
    run(&[
        // At a cell's end Replace mode appends, as at a line's end; it
        // never overwrites the separator.
        c("▦ a|b¦cd", "RXYZ<Esc>", "▦ aXY|Z¦cd"),
        c("▦ a|b¦cd", "RX<CR>Y<Esc>", "▦ aX↵|Y¦cd"),
        c("▦ a|b¦cd", "RXYZ<BS><BS><BS><Esc>", "▦ |ab¦cd"),
        c("▦ a|b↵cd¦e", "RXYZ<Esc>", "▦ aXY|Z↵cd¦e"),
        c("▦ ab¦|cd‖ef¦gh", "RXYZW<Esc>", "▦ ab¦XYZ|W‖ef¦gh"),
    ]);
}

#[test]
fn the_other_line_commands_stay_in_the_cell() {
    run(&[
        // Change a line: the cell's line, not the table.
        c("▦ a↵|bc↵d¦x", "ccX<Esc>", "▦ a↵|X↵d¦x"),
        c("▦ a|b¦cd", "SX<Esc>", "▦ |X¦cd"),
        c("▦ ab¦c|d", "ccX<Esc>", "▦ ab¦|X"),
        c("▦ a|b¦cd", "ccX<Esc>u", "▦ |ab¦cd"),
        // Indent in a cell.
        c("▦ a|b¦cd", ">>", "▦     |ab¦cd"),
        c("▦     a|b¦cd", "<<", "▦ |ab¦cd"),
        c("▦ |ab¦cd‖ef¦gh", ">j", "▦     |ab¦cd‖    ef¦gh"),
        c("▦ |ab¦cd‖ef¦gh", "3>>", "▦     |ab¦    cd‖    ef¦gh"),
        // r and x keep to the cell.
        c("▦ a|b¦cd", "rX", "▦ a|X¦cd"),
        c("▦ ab¦|cd", "3rX", "▦ ab¦|cd"),
        c("▦ a|b¦cd", "x", "▦ |a¦cd"),
        c("▦ a|b¦cd", "2x", "▦ |a¦cd"),
        c("▦ |ab¦cd", "$x", "▦ |a¦cd"),
        c("▦ a|b¦cd", "X", "▦ |b¦cd"),
        c("▦ ab¦|cd", "X", "▦ ab¦|cd"),
        // The cell as a paragraph.
        c("▦ a|b↵cd¦x", "dip", "▦ |¦x"),
        c("▦ a|b↵cd¦x", "yip", "▦ |ab↵cd¦x").regs(&[('"', "ab↵cd\n")]),
        c("▦ a|b↵cd¦x", "vipd", "▦ |¦x"),
        c("▦ a|b↵cd¦x", "cipX<Esc>", "▦ |X¦x"),
        // A yank of a line of a cell.
        c("▦ a↵|b¦x", "yy", "▦ a↵|b¦x").regs(&[('"', "b\n")]),
        c("▦ a|b¦cd", ":y<CR>", "▦ a|b¦cd").regs(&[('"', "ab\n")]),
        c("▦ a|b¦cd", ":s/b/X/<CR>", "▦ |aX¦cd"),
        // Deleting the first word of a cell, a motion that stops at its
        // end.
        c("▦ |ab cd¦ef", "d2w", "▦ |¦ef"),
        c("▦ ab |cd¦ef", "dw", "▦ ab| ¦ef"),
    ]);
}

#[test]
fn ip_ap_and_cip_from_a_paragraph_never_take_the_table() {
    run(&[
        // The table next to a paragraph is a paragraph of its own.
        c("|x\n▦ a¦b", "dip", "▦ |a¦b").regs(&[('"', "x\n")]),
        c("▦ a¦b\n|x", "dip", "▦ a¦|b").regs(&[('"', "x\n")]),
        c("|x\n▦ a¦b", "dap", "▦ |a¦b").regs(&[('"', "x\n")]),
        c("▦ a¦b\n|x", "dap", "▦ a¦|b").regs(&[('"', "x\n")]),
        c("|x\n▦ a¦b", "cipZ<Esc>", "|Z\n▦ a¦b"),
        c("▦ a¦b\nx\n|y", "dap", "▦ a¦|b"),
        c("x\n|y\n▦ a¦b‖c¦d", "dip", "▦ |a¦b‖c¦d"),
        // Undo brings the paragraph back and the table never moved.
        c("|x\n▦ a¦b", "dipu", "|x\n▦ a¦b"),
        // A count that reaches the table from a paragraph empties its rows,
        // it never removes it.
        c("|x\n\n▦ a¦b", "3dip", "▦ |¦"),
        // Visual mode: the object is the paragraph.
        c("|x\n▦ a¦b", "vipd", "▦ |a¦b"),
    ]);
}

#[test]
fn colon_s_works_on_the_lines_of_the_cells_it_names() {
    run(&[
        // No range: the line of the cell the caret is in.
        c("▦ ab¦c|b", ":s/b/X/<CR>", "▦ ab¦|cX"),
        c("▦ a|b¦cb", ":s/b/X/<CR>", "▦ |aX¦cb"),
        c("▦ b↵|b¦x", ":s/b/X/<CR>", "▦ b↵|X¦x"),
        // A Visual selection names its own cells.
        c("▦ |ab¦ab‖ab¦ab", "vl:s/a/X/g<CR>", "▦ |Xb¦ab‖ab¦ab"),
        c("▦ |ab¦ab‖ab¦ab", "vj:s/a/X/g<CR>", "▦ Xb¦ab‖|Xb¦ab"),
        c("▦ |a↵a↵a¦x", "Vj:s/a/X/<CR>", "▦ X↵|X↵a¦x"),
        // A range that names the table without the caret in it takes
        // every cell, a line of a cell at a time: the first match of each
        // line without g.
        c(
            "x\n▦ bb↵bb¦bb‖x¦b\ny",
            ":2s/b/X/<CR>",
            "x\n▦ Xb↵Xb¦Xb‖x¦|X\ny",
        ),
        c(
            "x\n▦ bb↵bb¦bb‖x¦b\ny",
            ":2s/b/X/g<CR>",
            "x\n▦ XX↵XX¦XX‖x¦|X\ny",
        )
        .message("7 substitutions on 4 lines"),
        // What was not named stays: the paragraph below, and a cell the
        // selection did not reach.
        c("▦ |a¦a‖a¦a\na", "Vj:s/a/X/<CR>", "▦ X¦a‖|X¦a\na").message("2 substitutions on 2 lines"),
    ]);
}

#[test]
fn colon_s_can_turn_a_cells_line_break_into_a_space() {
    run(&[
        c("▦ |a↵b¦x", ":s/\\n/ /<CR>", "▦ |a b¦x").message("1 substitution"),
        c("▦ |a↵b¦x", ":s/a\\nb/a b/<CR>", "▦ |a b¦x"),
        c("▦ |a↵b¦x", ":s/\\n/-/<CR>", "▦ |a-b¦x"),
        c("▦ |a↵b¦x", ":s/\\n/ /<CR>u", "▦ |a↵b¦x"),
    ]);
}

#[test]
fn colon_d_and_colon_y_over_a_visual_line_selection_take_the_lines_selected() {
    run(&[
        c("▦ |a↵b↵c¦x", "Vj:d<CR>", "▦ |c¦x").regs(&[('"', "a↵b\n")]),
        c("▦ a↵|b↵c¦x", "Vj:d<CR>", "▦ |a¦x").regs(&[('"', "b↵c\n")]),
        c("▦ a↵|b↵c¦x", "Vk:d<CR>", "▦ |c¦x").regs(&[('"', "a↵b\n")]),
        c("▦ |a↵b↵c¦x", "Vj:y<CR>", "▦ a↵|b↵c¦x").regs(&[('"', "a↵b\n")]),
        c("▦ |a↵b↵c¦x", "Vj:><CR>", "▦     |a↵    b↵c¦x"),
        // The caret alone is the caret's line.
        c("▦ a↵|b↵c¦x", ":d<CR>", "▦ a↵|c¦x"),
        // A line number names the whole table, wherever the caret is.
        c("▦ a↵|b¦x\ny", ":1d<CR>", "▦ |¦\ny"),
    ]);
}

#[test]
fn a_count_of_dd_changes_what_it_counted() {
    run(&[
        // Four lines in reading order: a, b, cd and e. The cell f is not
        // counted, so it stays; none of the four is skipped.
        c("▦ |a↵b¦cd‖e¦f", "4dd", "▦ |¦‖¦f"),
        c("▦ |a↵b¦cd‖e¦f", "3dd", "▦ |¦‖e¦f"),
        c("▦ |ab¦cd‖ef¦gh", "3dd", "▦ |¦‖¦gh"),
        c("▦ |ab¦cd‖ef¦gh", "2dd", "▦ |¦‖ef¦gh"),
        c("▦ |ab¦cd‖ef¦gh", "3gUU", "▦ |AB¦CD‖EF¦gh"),
        c("▦ |ab¦cd‖ef¦gh", "3>>", "▦     |ab¦    cd‖    ef¦gh"),
        // The register is the rows with the counted cells only.
        c("▦ |ab¦cd‖ef¦gh", "3yy", "▦ |ab¦cd‖ef¦gh").regs(&[('"', "▦ ab¦cd‖ef¦\n")]),
        c("▦ |ab¦cd‖ef¦gh", "3ddu", "▦ |ab¦cd‖ef¦gh"),
    ]);
}

#[test]
fn a_register_of_rows_keeps_the_widths_and_the_text_size() {
    let mut s = Session::changed("▦ a¦b‖c¦|d\nx\ny", |blocks| {
        let table = blocks[0].as_table().expect("a table").clone();
        let table = table.with_widths(Some(&[300, 700]));
        let grid: Vec<Vec<Block>> = (0..2)
            .map(|row| {
                (0..2)
                    .map(|column| blocks[0].cell_content(Cell::new(row, column)).unwrap())
                    .collect()
            })
            .collect();
        blocks[0] = Block::table_with_cells(table, grid).with_text_size(Some(20.0));
    });
    s.keys("2yy");
    let register = s.vim.register('"').expect("a register");
    let kept: Vec<&Block> = register
        .fragment
        .blocks()
        .iter()
        .filter(|b| b.is_table())
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(&*kept[0].as_table().unwrap().widths(), &[300, 700]);
    assert_eq!(kept[0].text_size(), Some(20.0));
}

#[test]
fn enter_at_the_start_of_the_first_table_stays_in_the_cell() {
    // Core's Enter makes a paragraph above a table that opens the document;
    // a line of Vim's Insert and Replace mode is a cell's, and nothing is
    // put above the table.
    run(&[
        c("▦ |ab¦cd", "R<CR>X<Esc>", "▦ ↵|Xb¦cd"),
        c("▦ |ab¦cd", "i<CR>X<Esc>", "▦ ↵|Xab¦cd"),
        c("▦ |ab¦cd", "cc<CR>z<Esc>", "▦ ↵|z¦cd"),
        c("▦ |ab¦cd", "i<CR>X<Esc>u", "▦ |ab¦cd"),
        // Anywhere else in a cell it was a line break already.
        c("▦ a|b¦cd", "R<CR>X<Esc>", "▦ a↵|X¦cd"),
        c("x\n▦ |ab¦cd", "i<CR>X<Esc>", "x\n▦ ↵|Xab¦cd"),
    ]);
}

#[test]
fn visual_p_in_a_cell_with_lines_keeps_the_line_breaks_around_them() {
    run(&[
        // The selection is replaced by the lines, between two line breaks:
        // what stood before it stays on its line, what followed it on
        // another.
        c("▦ a|b¦cd", "yyvp", "▦ a↵|ab↵¦cd"),
        c("▦ |ab¦cd", "yyvp", "▦ ↵|ab↵b¦cd"),
        c("▦ |x‖ab", "yyjvp", "▦ x‖↵|x↵b"),
        c("▦ |x‖ab", "yyj$vp", "▦ x‖a↵|x↵"),
        c("▦ a|b¦cd", "yyvpu", "▦ a|b¦cd"),
    ]);
}

#[test]
fn visual_p_in_a_cell_never_puts_whole_blocks_into_it() {
    // Whole blocks (a paragraph's `yy`, rows of a table, the clipboard's
    // lines) never go into a cell (3.10): the selection is deleted, they go
    // below the table, and no cell beside the selection is written over
    // (a paste of a table or of a line with a tab would fill the grid).
    run(&[
        // A paragraph's line.
        c("|x\n▦ ab¦cd", "yyjvp", "x\n▦ b¦cd\n|x").regs(&[('"', "a")]),
        c("|x\n▦ ab¦cd", "yyj$vp", "x\n▦ a¦cd\n|x"),
        // Lines with a tab in them.
        c(
            "|para one\nx\tz\n▦ hello world↵second¦keep‖c¦d",
            "jyyjwviwp",
            "para one\nx\tz\n▦ hello ↵second¦keep‖c¦d\n|x\tz",
        )
        .regs(&[('"', "world")]),
        // Cells of a table (a Visual Line yank over a column).
        c(
            "▦ hello world¦keep\n▦ |a¦b‖c¦d",
            "Vjyggwviwp",
            "▦ hello ¦keep\n▦ |a‖c\n▦ a¦b‖c¦d",
        )
        .regs(&[('"', "world")]),
        // Counted lines over several cells: a table of the rows.
        c(
            "▦ hello world¦keep\n▦ |a¦b‖c¦d",
            "j2yyggwviwp",
            "▦ hello ¦keep\n▦ |c¦d\n▦ a¦b‖c¦d",
        ),
        // The clipboard's lines with a tab (cells copied in a spreadsheet).
        c("▦ hello |world¦keep", "viw\"+p", "▦ hello ¦keep\n|x\ty").clip("x\ty\n"),
        // Visual Line over lines of a cell: they go as `dd` takes them.
        c("|x\n▦ a↵b¦cd", "yyjVp", "x\n▦ b¦cd\n|x"),
        c("|x\n▦ a¦cd", "yyjVp", "x\n▦ ¦cd\n|x"),
        // Visual Line over cells: emptied, the blocks below the table.
        c("|x\n▦ a¦b‖c¦d", "yyjVjp", "x\n▦ ¦b‖¦d\n|x"),
        // One undo step brings it all back.
        c("|x\n▦ ab¦cd", "yyjvpu", "x\n▦ |ab¦cd"),
    ]);
}

#[test]
fn r_enter_at_the_start_of_the_first_table_breaks_the_line_in_the_cell() {
    run(&[
        c("▦ |ab¦cd‖ef¦gh\nz", "r<CR>", "▦ ↵|b¦cd‖ef¦gh\nz"),
        c("▦ |ab¦cd‖ef¦gh\nz", "2r<CR>", "▦ ↵|¦cd‖ef¦gh\nz"),
        c("▦ a|b¦cd‖ef¦gh\nz", "r<CR>", "▦ a↵|¦cd‖ef¦gh\nz"),
    ]);
}

#[test]
fn a_repeated_enter_typed_at_the_start_of_the_first_table_breaks_the_line_elsewhere() {
    // The Enter stays in the cell where it was typed, and is an Enter where
    // `.` repeats it: a new line, not a line break inside a paragraph.
    run(&[
        c("▦ |ab¦c\nzz", "i<CR><Esc>j0.", "▦ ↵ab¦c\n\n|zz"),
        c("▦ |ab¦c\nzz\nyy", "i<CR>k<Esc>jj0.", "▦ ↵kab¦c\nzz\n\n|kyy"),
        // (Repeated in the cell, past its start, it is the cell's line break.)
        c("▦ |ab¦c\nzz", "i<CR><Esc>.", "▦ ↵↵|ab¦c\nzz"),
    ]);
}

#[test]
fn ex_counts_and_offsets_count_the_lines_of_cells() {
    // `:d` is `dd` (3.10): a count and an offset from the caret count the
    // lines of cells in reading order, as `3dd` does.
    let buffer = "▦ |a1↵a2¦b‖c¦d\np1\np2\np3";
    run(&[
        c(buffer, ":d 2<CR>", "▦ |¦b‖c¦d\np1\np2\np3"),
        c(buffer, "2dd", "▦ |¦b‖c¦d\np1\np2\np3"),
        c(buffer, ":d3<CR>", "▦ |¦‖c¦d\np1\np2\np3"),
        c(buffer, "3dd", "▦ |¦‖c¦d\np1\np2\np3"),
        c(buffer, ":.,.+1d<CR>", "▦ |¦b‖c¦d\np1\np2\np3"),
        c(buffer, ":.,.+2d<CR>", "▦ |¦‖c¦d\np1\np2\np3"),
        c(buffer, ":y3<CR>", buffer).regs(&[('"', "▦ a1↵a2¦b\n")]),
        c(buffer, ":>3<CR>", "▦     |a1↵    a2¦    b‖c¦d\np1\np2\np3"),
        // Past the table's end the paragraphs below are lines too; the rows
        // reached are emptied, never removed.
        c(buffer, ":d6<CR>", "▦ |¦‖¦\np2\np3"),
        // An offset back from below enters the table at its last line.
        // (One end in the table: its rows from there are emptied, as `dk`
        // does from below.)
        c("▦ a¦b‖c¦d↵e\n|p1\np2", ":.-1,.d<CR>", "▦ a¦b‖|¦\np2"),
        c("▦ a¦b‖c¦d↵e\n|p1\np2", ":.-1<CR>", "▦ a¦b‖c¦d↵|e\np1\np2"),
        // Outside tables nothing changes: blocks.
        c("|x\ny\nz\nw", ":d3<CR>", "|w"),
        c("|x\ny\nz\nw", ":.,.+1d<CR>", "|z\nw"),
        // A line number still names a table whole.
        c("▦ a↵|b¦x\ny", ":1d<CR>", "▦ |¦\ny"),
        c("▦ a↵|b¦x\ny\nz", ":1d2<CR>", "▦ |¦\nz"),
        // :.+1 goes to that line of the cell.
        c(buffer, ":.+1<CR>", "▦ a1↵|a2¦b‖c¦d\np1\np2\np3"),
    ]);
}

#[test]
fn ctrl_r_of_lines_in_a_cell_types_them_into_the_cell() {
    run(&[
        c("|x\tz\n▦ ab¦cd", "yyjA<C-r>\"<Esc>", "x\tz\n▦ abx z↵|¦cd"),
        c("|x\n▦ ab¦cd", "yyji<C-r>\"<Esc>", "x\n▦ x↵|ab¦cd"),
    ]);
}

/// A characterwise operator whose motion or text object crosses a cell edge
/// takes the piece it covers of each cell and nothing more (the rule is at
/// `Vim::delete_by_pieces`): a cell edge is a line end that is never joined.
/// Each case: the buffer, the keys, what is left, the register.
const ACROSS_CELL_EDGES: &[(&str, &str, &str, &str)] = &[
    // `de` on a cell's last character goes into the next cell, as at the
    // end of a line in Vim; `one tw` stays.
    ("▦ one tw|o¦three", "de", "▦ one t|w¦", "▦ o¦three"),
    ("▦ |ab cd¦ef gh", "d3w", "▦ |¦gh", "▦ ab cd¦ef "),
    ("▦ ab¦c|d", "2db", "▦ |¦d", "▦ ab¦c"),
    ("▦ ab. C|d¦ef. Gh", "d)", "▦ ab. |C¦Gh", "▦ d¦ef. "),
    ("▦ a|b¦cd¦ef", "d/e<CR>", "▦ |a¦¦ef", "▦ b¦cd"),
    ("▦ x|ab¦cd¦eb", "/b<CR>dn", "▦ x|a¦¦b", "▦ b¦cd¦e"),
    ("▦ |(a¦b) c", "d%", "▦ |¦ c", "▦ (a¦b)"),
    ("▦ x. A|b¦cd. y", "das", "▦ x.| ¦y", "▦ Ab¦cd. "),
    ("▦ (a|b¦cd) e", "di(", "▦ |(¦) e", "▦ ab¦cd"),
    ("▦ a|b¦cd\n\nx", "d}", "▦ |a¦\n\nx", "▦ b¦cd"),
    ("▦ a|b↵c¦cd\n\nx", "d}", "▦ |a¦\n\nx", "▦ b↵c¦cd"),
    ("x\n\n▦ ab¦c|d", "d{", "x\n▦ |¦d", "\n▦ ab¦c"),
    // Over rows, in reading order: the cells beside the span stay.
    ("▦ ab¦|cd‖ef¦gh", "d2e", "▦ ab¦|‖¦gh", "▦ ¦cd‖ef¦"),
    // Vim makes an exclusive motion that ends at a line's start linewise:
    // never whole cells or rows over a cell edge.
    ("▦ a↵|b¦cd‖ef¦g", "d/e<CR>", "▦ a↵|¦‖ef¦g", "▦ b¦cd"),
    // From a table into the text below and from above into a table: the
    // text outside goes as text, nothing is merged, the rest of the rows
    // stays.
    ("▦ a|b\nxy", "d/y<CR>", "▦ |a\ny", "▦ b\nx"),
    ("x|y\n▦ ab¦cd", "d/c<CR>", "|x\n▦ ¦cd", "y\n▦ ab"),
    ("|xy\n▦ ab¦cd", "d/c<CR>", "▦ |¦cd", "xy\n▦ ab"),
    ("|xy\n▦ ab¦cd", "d2e", "▦ |¦cd", "xy\n▦ ab"),
];

#[test]
fn a_characterwise_operator_across_a_cell_edge_takes_only_what_it_spans() {
    let cases: Vec<Case> = ACROSS_CELL_EDGES
        .iter()
        .map(|(buffer, keys, after, reg)| {
            c(buffer, keys, after).regs(Box::leak(Box::new([('"', *reg)])))
        })
        .collect();
    run(&cases);
}

#[test]
fn a_change_a_yank_and_a_case_change_across_a_cell_edge_take_only_what_they_span() {
    run(&[
        c("▦ one tw|o¦three", "ceX<Esc>", "▦ one tw|X¦").regs(&[('"', "▦ o¦three")]),
        // (`cw` is `ce`, as in Vim.)
        c("▦ |ab cd¦ef gh", "c3wX<Esc>", "▦ |X¦ gh"),
        c("▦ |ab cd¦ef gh", "y3w", "▦ |ab cd¦ef gh").regs(&[('"', "▦ ab cd¦ef ")]),
        // 3.10: case changes go cell by cell over the covered parts.
        c("▦ one tw|o¦three", "gUe", "▦ one tw|O¦THREE"),
        c("▦ |ab cd¦ef gh", "g~3w", "▦ |AB CD¦EF gh"),
        c("▦ ab¦c|d", "gU2b", "▦ |AB¦Cd"),
        c("▦ (a|b¦cd) e", "gUi(", "▦ (|AB¦CD) e"),
        c("▦ a|b¦ßd¦ef", "gU/e<CR>", "▦ a|B¦ẞD¦ef"),
    ]);
}

#[test]
fn an_operator_across_a_cell_edge_is_undone_in_one_step() {
    for (buffer, keys, _, _) in ACROSS_CELL_EDGES {
        let mut s = Session::new(buffer);
        let before = s.text();
        let depth = s.ed.undo_depth();
        s.keys(keys);
        assert_ne!(s.text(), before, "{buffer:?} {keys:?} changed nothing");
        assert_eq!(
            s.ed.undo_depth(),
            depth + 1,
            "{buffer:?} {keys:?}: one undo step"
        );
        s.keys("u");
        assert_eq!(s.text(), before, "{buffer:?} {keys:?} then u");
        s.check_invariants().unwrap();
    }
}

#[test]
fn colon_j_joins_the_caret_s_line_of_the_cell() {
    // `:j` is `J` (3.10): it addresses the line of the cell the caret is on,
    // as `:d`, `:y`, `:>` and `:s` do, never the table's first line.
    run(&[
        c("▦ a↵b¦|c↵d", ":j<CR>", "▦ a↵b¦|c d"),
        c("▦ |a↵b↵c¦d", ":j<CR>", "▦ |a b↵c¦d"),
        c("▦ a↵|b↵c¦d", ":j<CR>", "▦ a↵|b c¦d"),
        c("x\n▦ a¦b‖|c↵d¦e\ny", ":j<CR>", "x\n▦ a¦b‖|c d¦e\ny"),
        // A count joins that many lines from the caret's.
        c("▦ a↵|b↵c↵d¦e", ":j 3<CR>", "▦ a↵|b c d¦e"),
        c("▦ a↵|b↵c↵d¦e", ":j3<CR>", "▦ a↵|b c d¦e"),
        // A range counted from the caret.
        c("▦ a↵|b↵c↵d¦e", ":.,.+1j<CR>", "▦ a↵|b c↵d¦e"),
        c("▦ a↵|b↵c↵d¦e", ":.,.+2j<CR>", "▦ a↵|b c d¦e"),
        // A cell's last line: nothing to join, the next cell is not a line.
        c("▦ a↵b¦|c", ":j<CR>", "▦ a↵b¦|c"),
        // `:j!` keeps the white space.
        c("▦ x¦|c↵  d", ":j!<CR>", "▦ x¦|c  d"),
        // Undo brings the line break back.
        c("▦ a↵b¦|c↵d", ":j<CR>u", "▦ a↵b¦|c↵d"),
    ]);
}

#[test]
fn a_count_of_j_or_k_from_a_table_goes_on_by_lines_past_its_edge() {
    // `dNj` takes the N lines `Nj` passes over: by the grid in the table,
    // then by lines; the rows reached are emptied, the paragraphs removed.
    let buffer = "▦ |a‖b\np1\np2\np3";
    run(&[
        c(buffer, "d2j", "▦ |‖\np2\np3"),
        c(buffer, "d3j", "▦ |‖\np3"),
        c(buffer, "d4j", "▦ |‖"),
        c(buffer, "d5j", "▦ |‖"),
        c(buffer, "d3ju", buffer),
        c(buffer, "gU3j", "▦ |A‖B\nP1\nP2\np3"),
        c(buffer, "y3j", buffer).regs(&[('"', "▦ a‖b\np1\np2\n")]),
        c("p1\np2\np3\n▦ a‖|b", "d2k", "p1\np2\n▦ |‖"),
        c("p1\np2\np3\n▦ a‖|b", "d4k", "▦ |‖"),
        c("p1\np2\np3\n▦ a‖|b", "gU3k", "p1\n|P2\nP3\n▦ A‖B"),
        // A second table below: entered by lines, its rows to the line.
        c("▦ |a‖b\np\n▦ c‖d", "d3j", "▦ |‖\n▦ ‖d"),
    ]);
}

#[test]
fn colon_pu_puts_a_register_as_p_does_by_its_kind() {
    run(&[
        // Lines of a cell put in a cell: lines of the cell, below the
        // caret's line (`!`: above), the caret on the last of them.
        c("▦ |a↵b¦c", "yy:pu<CR>", "▦ a↵|a↵b¦c"),
        c("▦ |a↵b¦c", "yy:pu!<CR>", "▦ |a↵a↵b¦c"),
        c("▦ |a↵b¦c", "2yy:pu<CR>", "▦ a↵a↵|b↵b¦c"),
        c("▦ |x¦c↵d", "yyw:pu<CR>", "▦ x¦c↵|x↵d"),
        c("▦ |x¦c↵d", "yyw:.pu<CR>", "▦ x¦c↵|x↵d"),
        c("▦ |a↵b¦c", "yy:pu<CR>u", "▦ |a↵b¦c"),
        // Outside a table: whole blocks, one paragraph per line.
        c("▦ |a↵b¦c\nz", "2yyG:pu<CR>", "▦ a↵b¦c\nz\na\n|b"),
        c("▦ |a↵b¦c\nz", "2yyG:pu!<CR>", "▦ a↵b¦c\na\n|b\nz"),
        // A line number names the table whole: below it, as paragraphs.
        c("▦ |a↵b¦c\nz", "2yy:1pu<CR>", "▦ a↵b¦c\na\n|b\nz"),
        // Whole blocks never go into a cell: below the table, `!` above.
        c("|z\n▦ a¦b", "yyj:pu<CR>", "z\n▦ a¦b\n|z"),
        c("|z\n▦ a¦b", "yyj:pu!<CR>", "z\n|z\n▦ a¦b"),
    ]);
}

// ----- a put adds text and never removes any (review R1-F3) -------------------------

#[test]
fn a_put_of_pieces_of_cells_inserts_and_loses_nothing() {
    run(&[
        // The first piece at the caret, every later one at the start of the
        // cell it maps to, before that cell's text.
        c("▦ one tw|o¦three", "yeP", "▦ one tw|oo¦threethree"),
        c("▦ one tw|o¦three", "yep", "▦ one two|o¦threethree"),
        c("▦ one tw|o¦three", "deP", "▦ one t|ow¦three"),
        c("▦ |ab cd¦ef gh", "y3wP", "▦ |ab cdab cd¦ef ef gh"),
        // Put in another row: the cells there keep their text.
        c(
            "▦ |ab cd¦ef gh‖ij¦kl",
            "y3wjP",
            "▦ ab cd¦ef gh‖|ab cdij¦ef kl",
        ),
        // Over rows.
        c("▦ a|b¦cd‖ef¦gh", "d/f<CR>P", "▦ |ba¦cd‖ef¦gh"),
        // Into another table, which grows to take the last piece.
        c("▦ ab¦c|d\n▦ 1¦2‖3¦4", "d2bGP", "▦ ¦d\n▦ 1¦2¦‖3¦|ab4¦c"),
        // A count puts them one after the other, as Vim joins the copies.
        c(
            "▦ one tw|o¦three¦x",
            "ye2p",
            "▦ one two|o¦threeothree¦threex",
        ),
        // `gp` leaves the caret after what was put.
        c("▦ one tw|o¦three¦x", "yegp", "▦ one twoo¦three|three¦x"),
    ]);
}

#[test]
fn a_put_of_what_a_motion_deleted_across_cells_puts_back_every_piece() {
    // The delete, then the put at the place it left the caret: `p` where
    // the cell's rest was taken (the caret is on the character before),
    // `P` where nothing of the cell is left before the caret.
    for (buffer, keys, after, register) in ACROSS_CELL_EDGES {
        if register.contains('\n') {
            // From a table into the text, or the other way: the register
            // has a paragraph, which is no cells.
            continue;
        }
        let put = match *keys {
            "d3w" | "2db" | "d%" | "d2e" => "P",
            "d/e<CR>" if buffer.contains('↵') => "P",
            "d}" | "d)" | "de" | "d/e<CR>" | "/b<CR>dn" | "das" | "di(" => "p",
            other => panic!("{other:?}: which put puts it back?"),
        };
        let mut s = Session::new(buffer);
        s.keys(keys);
        assert_eq!(s.buffer(), *after, "{buffer:?} {keys:?}");
        s.keys(put);
        let back = s.buffer().replace('|', "");
        assert_eq!(
            back,
            buffer.replace('|', ""),
            "{buffer:?} {keys:?} then {put}"
        );
        s.check_invariants().unwrap();
    }
}

#[test]
fn a_put_of_a_rectangle_of_cells_inserts() {
    run(&[
        // In Normal mode the cells go in before the text of the cells they
        // come to.
        c("▦ |ab¦cd‖ef¦gh", "vjywP", "▦ ab¦|abcd‖ef¦efgh"),
        c("▦ |ab¦cd‖ef¦gh", "vjywp", "▦ ab¦c|abd‖ef¦efgh"),
    ]);
}

#[test]
fn a_put_over_a_visual_selection_loses_nothing_outside_it() {
    // The register holds pieces of two cells; the selection is a rectangle
    // of one column: it is emptied and the pieces go in from its first
    // cell, the cell beside it keeping its text.
    let mut s = Session::new("▦ x|1¦2‖ab¦cd‖ef¦gh");
    s.keys("ye");
    assert_eq!(s.reg('"'), "▦ 1¦2");
    s.keys("j0vjp");
    assert_eq!(s.buffer(), "▦ x1¦2‖|1¦2cd‖¦gh");
    s.check_invariants().unwrap();
    // `ctrl-r` in Insert mode inserts too.
    let mut s = Session::new("▦ x|1¦2‖ab¦cd");
    s.keys("yeji<C-r>\"<Esc>");
    assert_eq!(s.buffer().replace('|', ""), "▦ x1¦2‖a1b¦2cd");
    s.check_invariants().unwrap();
}

// ----- a Visual selection selects characters (review R1-F4) -------------------------

#[test]
fn a_visual_selection_from_a_tables_first_character_or_to_its_last_keeps_the_table() {
    run(&[
        // From the table's first character into the text below: the
        // character is selected, so the end is inside the table, whose
        // rows are emptied, as from its second character.
        c("x\n▦ |ab¦cd‖ef¦gh\nxy\nzw", "vjjd", "x\n▦ |¦‖¦\ny\nzw"),
        c("x\n▦ a|b¦cd‖ef¦gh\nxy\nzw", "vjjd", "x\n▦ |¦‖¦\n\nzw"),
        // From the text above to the table's last character.
        c("x|y\n▦ ab¦cd‖ef¦gh\nzw", "v/h<CR>d", "|x\n▦ ¦‖¦\nzw"),
        c("x|y\n▦ ab¦cd‖ef¦gh\nzw", "v/g<CR>d", "|x\n▦ ¦‖¦\nzw"),
        // From the first character to the last of a table between text.
        c("x\n▦ |ab¦cd\ny", "v/d<CR>d", "x\n▦ |¦\ny"),
        // The same for a change and a put over the selection.
        c(
            "x\n▦ |ab¦cd‖ef¦gh\nxy\nzw",
            "vjjcQ<Esc>",
            "x\n▦ |Q¦‖¦\ny\nzw",
        ),
        c(
            "x|y\n▦ ab¦cd‖ef¦gh\nzw",
            "Gyiwggl",
            "x|y\n▦ ab¦cd‖ef¦gh\nzw",
        ),
        c(
            "x|y\n▦ ab¦cd‖ef¦gh\nzw",
            "Gyiwgglv/h<CR>p",
            "xz|w\n▦ ¦‖¦\nzw",
        ),
    ]);
    // One undo step.
    for (buffer, keys) in [
        ("x\n▦ |ab¦cd‖ef¦gh\nxy\nzw", "vjjd"),
        ("x|y\n▦ ab¦cd‖ef¦gh\nzw", "v/h<CR>d"),
    ] {
        let mut s = Session::new(buffer);
        let before = s.text();
        let depth = s.ed.undo_depth();
        s.keys(keys);
        assert_eq!(s.ed.undo_depth(), depth + 1, "{buffer:?} {keys:?}");
        s.keys("u");
        assert_eq!(s.text(), before, "{buffer:?} {keys:?} then u");
        s.check_invariants().unwrap();
    }
}

#[test]
fn a_visual_change_from_outside_a_table_types_above_it() {
    // Text typed over a selection that starts outside a table never goes
    // into a cell (review K1): over blocks right above a table an empty
    // line stays there for it.
    run(&[
        c(
            "ab\n|---\ncd\n---\n▦ a1¦b1",
            "vjjcX<Esc>",
            "ab\n|X\n▦ a1¦b1",
        ),
        c("ab\n|cd\n▦ a1¦b1‖a2¦b2", "vjcX<Esc>", "ab\n|X\n▦ ¦‖a2¦b2"),
        // From inside the table the text goes into its first cell.
        c("▦ a|1¦b1\nxy", "vjcX<Esc>", "▦ |X¦\n"),
        // A put over such a selection: the same.
        c("|ab\n---\ncd\n---\n▦ a1¦b1", "yiwjvjjp", "ab\na|b\n▦ a1¦b1"),
        c("|ab\ncd\n▦ a1¦b1‖a2¦b2", "yiwjvjp", "ab\na|b\n▦ ¦‖a2¦b2"),
        // A motion is not a selection: `c` over pieces is as before.
        c("ab\n|cd\n▦ a1¦b1", "c/a1<CR>X<Esc>", "ab\n|X\n▦ a1¦b1"),
    ]);
}
