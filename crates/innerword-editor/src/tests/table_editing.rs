//! Working in a table (`docs/tables-design.md`, stage 3a): the caret
//! between cells, the pointer in cells, on a row continued on the next
//! sheet and on a repeated header, the selection of cells, the drag of a
//! column's border, the input method's document, what is on screen, and
//! the commands and keys of a table.
//!
//! Glyphs are 0.6 em wide here (GPUI's test text system); body text is
//! 17 pt on 27 pt lines.

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{
    Bounds, Context, CursorStyle, Entity, EntityInputHandler, IntoElement, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, TestAppContext,
    VisualTestContext, Window, div, point, prelude::*, px,
};
use innerword_core::{
    Alignment, Block, BlockKind, Cell, CellRect, Document, EditorState, Position, Selection,
    TextRange,
    table::{MIN_COLUMN_WIDTH, equal_widths},
};

use super::{
    slice::{open, setup},
    tables::{Sheets, flowing, laid_out, lines, listing, p, paged, s, scroll_to, table},
};
use crate::{
    Editor, EditorConfig, EditorEvent, TableNotice,
    actions::{
        AlignJustify, DeleteColumn, DeleteRow, DeleteTable, EqualColumnWidths, InsertColumnLeft,
        InsertColumnRight, InsertRowAbove, InsertRowBelow, InsertTable, NarrowColumn,
        ParagraphAboveTable, ParagraphBelowTable, SelectTable, SetHeading1, SetHeading2,
        ToggleBulletList, ToggleHeaderRow, WidenColumn,
    },
    input::MarkedText,
    layout::table::SHAPED_CELLS,
    mouse::Drag,
};

// --- Helpers ------------------------------------------------------------------

/// "Cell r c" in every cell of a table of `rows` x `columns`.
fn grid(header: bool, rows: usize, columns: usize) -> Block {
    let cells: Vec<Vec<String>> = (0..rows)
        .map(|row| {
            (0..columns)
                .map(|column| format!("Cell {row} {column}"))
                .collect()
        })
        .collect();
    table(header, &cells)
}

/// The bytes of a cell of the table at block `block`.
fn cell_of(
    editor: &Entity<Editor>,
    cx: &mut VisualTestContext,
    block: usize,
    row: usize,
    column: usize,
) -> Range<usize> {
    editor.read_with(cx, |editor, _| {
        editor.document().blocks()[block]
            .cell_range(Cell::new(row, column))
            .expect("a cell")
    })
}

/// The cell the caret is in, with its block.
fn caret_cell(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Option<(usize, Cell)> {
    editor.read_with(cx, |editor, _| {
        editor
            .table_at_caret()
            .map(|table| (table.block, table.cell))
    })
}

fn caret(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Position {
    editor.read_with(cx, |editor, _| editor.selection().head)
}

fn put_caret(editor: &Entity<Editor>, cx: &mut VisualTestContext, at: Position) {
    editor.update(cx, |editor, cx| {
        editor.edit(|state| state.set_caret(at), cx);
    });
    cx.run_until_parked();
}

/// The middle of the caret line box of a position, in the window.
fn point_at(editor: &Entity<Editor>, cx: &mut VisualTestContext, at: Position) -> Point<Pixels> {
    editor.read_with(cx, |editor, _| {
        editor.position_bounds(at).expect("laid out").center()
    })
}

fn press(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    cx.run_until_parked();
}

fn drag_to(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(MouseMoveEvent {
        position: at,
        modifiers: Modifiers::none(),
        pressed_button: Some(MouseButton::Left),
    });
    cx.run_until_parked();
}

fn release(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
    });
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    press(cx, at);
    release(cx, at);
}

/// The cursor the last frame asked for at a window point: the last
/// request whose hitbox holds it.
fn cursor_at(
    editor: &Entity<Editor>,
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
) -> CursorStyle {
    editor.read_with(cx, |editor, _| {
        editor
            .painted_cursors
            .iter()
            .rev()
            .find(|(bounds, _)| bounds.contains(&at))
            .map(|(_, cursor)| *cursor)
            .expect("a cursor over the editor")
    })
}

/// The window x of the border right of column `border` of the table at
/// block `block`, as the last frame drew it, and the vertical extent of
/// its zone on the sheet nearest the top of the view.
fn border_x(editor: &Entity<Editor>, cx: &mut VisualTestContext, border: usize) -> Bounds<Pixels> {
    editor.read_with(cx, |editor, _| {
        editor
            .border_zones
            .iter()
            .find(|zone| zone.border == border)
            .expect("a border zone in view")
            .bounds
    })
}

/// The widths of the table at block `block`, and whether they were set.
fn widths(editor: &Entity<Editor>, cx: &mut VisualTestContext, block: usize) -> (Vec<u16>, bool) {
    editor.read_with(cx, |editor, _| {
        let table = editor.document().blocks()[block].as_table().unwrap();
        (table.widths().into_owned(), table.widths_set())
    })
}

/// Where the column edges of the table at block `block` are laid out,
/// as shares of the table's width.
fn laid_out_shares(editor: &Entity<Editor>, cx: &mut VisualTestContext, block: usize) -> Vec<f32> {
    laid_out(editor, cx, |lay| {
        let placed = lay.placed(block).unwrap();
        let edges = &placed.layout.table.as_ref().unwrap().edges;
        let (left, right) = (edges[0], *edges.last().unwrap());
        edges
            .windows(2)
            .map(|pair| (pair[1] - pair[0]) / (right - left))
            .collect()
    })
}

fn dragging(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> bool {
    editor.read_with(cx, |editor, _| {
        matches!(editor.drag, Some(Drag::ResizeColumn(_)))
    })
}

fn can_undo(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> bool {
    editor.read_with(cx, |editor, _| editor.state().can_undo())
}

/// A document with a three-column table between two paragraphs.
fn three_columns() -> Document {
    flowing(vec![p("Before."), grid(false, 3, 3), p("After.")])
}

// --- The caret between cells --------------------------------------------------

#[gpui::test]
fn up_and_down_move_between_cells_at_the_goal_x(cx: &mut TestAppContext) {
    setup(cx);
    let rows = vec![
        vec![s("Alpha one"), s("Beta")],
        vec![lines("Two", 2), s("Gamma")],
        vec![s("Three"), s("Delta")],
    ];
    let (editor, cx) = open(
        flowing(vec![p("Before."), table(false, &rows), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    // In "Be|ta": down is "Ga|mma" below it, then "De|lta", whatever lies
    // between them in the text (the first column's cells).
    let beta = cell_of(&editor, cx, 1, 0, 1);
    put_caret(&editor, cx, Position::new(1, beta.start + 2));
    cx.simulate_keystrokes("down");
    let gamma = cell_of(&editor, cx, 1, 1, 1);
    assert_eq!(caret(&editor, cx), Position::new(1, gamma.start + 2));
    cx.simulate_keystrokes("down");
    let delta = cell_of(&editor, cx, 1, 2, 1);
    assert_eq!(caret(&editor, cx), Position::new(1, delta.start + 2));
    cx.simulate_keystrokes("up up");
    assert_eq!(caret(&editor, cx), Position::new(1, beta.start + 2));

    // A cell of two lines: its second line first, then the cell below.
    let two = cell_of(&editor, cx, 1, 1, 0);
    put_caret(&editor, cx, Position::new(1, two.start + 1));
    cx.simulate_keystrokes("down");
    assert_eq!(
        caret(&editor, cx),
        Position::new(1, two.start + "Two 1\n".len() + 1)
    );
    cx.simulate_keystrokes("down");
    let three = cell_of(&editor, cx, 1, 2, 0);
    assert_eq!(caret(&editor, cx), Position::new(1, three.start + 1));
    // And up from the cell below a two-line cell: its last line.
    cx.simulate_keystrokes("up");
    assert_eq!(
        caret(&editor, cx),
        Position::new(1, two.start + "Two 1\n".len() + 1)
    );
}

#[gpui::test]
fn up_from_the_first_row_leaves_the_table(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let first = cell_of(&editor, cx, 1, 0, 1);
    put_caret(&editor, cx, Position::new(1, first.start + 1));
    cx.simulate_keystrokes("up");
    assert_eq!(caret(&editor, cx).block, 0, "up leaves the table");
    // Down from the paragraph above comes in at the first row, in the
    // column under the caret ("B|efore." is over the first column).
    put_caret(&editor, cx, Position::new(0, 1));
    cx.simulate_keystrokes("down");
    assert_eq!(caret_cell(&editor, cx), Some((1, Cell::new(0, 0))));
    // Down from the last row leaves it below; up from below comes in at
    // the last row.
    let last = cell_of(&editor, cx, 1, 2, 2);
    put_caret(&editor, cx, Position::new(1, last.start));
    cx.simulate_keystrokes("down");
    assert_eq!(caret(&editor, cx).block, 2, "down leaves the table");
    cx.simulate_keystrokes("up");
    assert_eq!(caret_cell(&editor, cx).map(|(_, cell)| cell.row), Some(2));
}

#[gpui::test]
fn pageup_and_pagedown_cross_a_long_table(cx: &mut TestAppContext) {
    setup(cx);
    let mut blocks = vec![p("First."), p("Second.")];
    blocks.push(listing(200));
    blocks.extend([p("Below one."), p("Below two.")]);
    let (editor, cx) = open(flowing(blocks), EditorConfig::full(), cx);
    editor.update(cx, |editor, cx| editor.finish_layout(cx));
    put_caret(&editor, cx, Position::new(0, 0));
    // Down a page at a time, every press further on, until below the
    // table.
    let mut last = caret(&editor, cx);
    let mut presses = 0;
    while caret(&editor, cx).block < 3 {
        cx.simulate_keystrokes("pagedown");
        let now = caret(&editor, cx);
        assert!(now > last, "pagedown stood still at {last:?}");
        last = now;
        presses += 1;
        assert!(presses < 60, "pagedown never left the table");
    }
    assert!(presses > 3, "a table of 200 rows is more than a few pages");
    // And back up, until above it.
    let mut presses = 0;
    while caret(&editor, cx).block > 1 {
        cx.simulate_keystrokes("pageup");
        let now = caret(&editor, cx);
        assert!(now < last, "pageup stood still at {last:?}");
        last = now;
        presses += 1;
        assert!(presses < 60, "pageup never left the table");
    }
}

// --- The pointer in cells -------------------------------------------------------

#[gpui::test]
fn a_click_in_a_cell_puts_the_caret_there(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    for (row, column) in [(0, 0), (1, 1), (2, 2), (1, 0)] {
        let cell = cell_of(&editor, cx, 1, row, column);
        let at = Position::new(1, cell.start + 3);
        let pointer = point_at(&editor, cx, at);
        click(cx, pointer);
        assert_eq!(caret(&editor, cx), at, "cell {row} {column}");
        assert_eq!(caret_cell(&editor, cx), Some((1, Cell::new(row, column))));
    }
}

#[gpui::test]
fn a_click_under_a_short_cell_goes_to_its_end(cx: &mut TestAppContext) {
    setup(cx);
    let rows = vec![vec![lines("Tall", 3), s("Short")]];
    let (editor, cx) = open(
        flowing(vec![p("Before."), table(false, &rows), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    let tall = cell_of(&editor, cx, 1, 0, 0);
    let short = cell_of(&editor, cx, 1, 0, 1);
    // Beside the third line of the tall cell, under "S|hort".
    let third = point_at(&editor, cx, Position::new(1, tall.end - 1));
    let column = point_at(&editor, cx, Position::new(1, short.start + 1));
    click(cx, point(column.x, third.y));
    assert_eq!(caret(&editor, cx), Position::new(1, short.end));
    // On its own line the click goes where it is.
    click(cx, column);
    assert_eq!(caret(&editor, cx), Position::new(1, short.start + 1));
}

#[gpui::test]
fn a_click_on_a_row_continued_on_the_next_sheet(cx: &mut TestAppContext) {
    setup(cx);
    // One row of sixty lines in its first cell: it breaks between them
    // onto the next sheet.
    let rows = vec![vec![lines("Line", 60), s("Beside")]];
    let (editor, cx) = open(
        paged(vec![table(false, &rows), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    editor.update(cx, |editor, cx| editor.finish_layout(cx));
    let cell = cell_of(&editor, cx, 0, 0, 0);
    let text = editor.read_with(cx, |editor, _| {
        editor.document().blocks()[0].text().to_string()
    });
    let line = cell.start + text[cell.clone()].find("Line 50").unwrap();
    // Line 50 is on the second sheet.
    let (top, sheet) = laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let placed = lay.placed(0).unwrap();
        let row = placed.layout.row_for_offset(line);
        let top = placed.row_top(row);
        (top, sheets.page_at(top))
    });
    assert_eq!(sheet, 1);
    scroll_to(&editor, cx, top - px(200.));
    put_caret(&editor, cx, Position::new(0, cell.start));
    let target = Position::new(0, line + 3);
    let at = point_at(&editor, cx, target);
    click(cx, at);
    assert_eq!(caret(&editor, cx), target);
    // Beside it, in the second column, past that cell's one line: its end.
    let beside = cell_of(&editor, cx, 0, 0, 1);
    let column = laid_out(&editor, cx, |lay| {
        let view = lay.view();
        let placed = lay.placed(0).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        view.x((table.edges[1] + table.edges[2]) / 2.)
    });
    click(cx, point(column, at.y));
    assert_eq!(caret(&editor, cx), Position::new(0, beside.end));
}

/// A table with a header that repeats on the second sheet, the view on
/// the copy: the content-space top of the copy and the first band below
/// it.
fn on_the_repeated_header(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> (Pixels, usize) {
    editor.update(cx, |editor, cx| editor.finish_layout(cx));
    let (copy, first) = laid_out(editor, cx, |lay| {
        let placed = lay.placed(0).unwrap();
        let copy = placed.header_copies()[0];
        let starts = placed.segment_starts();
        (copy, starts[1])
    });
    scroll_to(editor, cx, copy - px(100.));
    (copy, first)
}

#[gpui::test]
fn a_click_on_a_repeated_header_goes_to_the_row_below_it(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(
        paged(vec![listing(80), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    let (copy, first) = on_the_repeated_header(&editor, cx);
    // The table row the second sheet starts with.
    let row = laid_out(&editor, cx, |lay| {
        let placed = lay.placed(0).unwrap();
        placed.layout.table.as_ref().unwrap().bands[first].row as usize
    });
    assert!(row > 1);
    // A point on the copy, over "Va|lue" of the second column.
    let at = laid_out(&editor, cx, |lay| {
        let view = lay.view();
        let placed = lay.placed(0).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        point(
            view.x(table.edges[1] + px(20.)),
            view.y(copy + table.header_height() / 2.),
        )
    });
    // Nothing is under the pointer there: it is no text.
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.position_under_point(at)),
        None
    );
    click(cx, at);
    assert_eq!(caret_cell(&editor, cx), Some((0, Cell::new(row, 1))));
}

#[gpui::test]
fn nothing_of_the_selection_is_drawn_on_a_repeated_header(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(
        paged(vec![listing(80), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    let (copy, _) = on_the_repeated_header(&editor, cx);
    // Every cell selected.
    put_caret(&editor, cx, Position::new(0, 0));
    editor.update(cx, |editor, cx| {
        editor.edit(|state| state.select_table(), cx);
    });
    scroll_to(&editor, cx, copy - px(100.));
    cx.run_until_parked();
    let (top, bottom) = laid_out(&editor, cx, |lay| {
        let view = lay.view();
        let placed = lay.placed(0).unwrap();
        let height = placed.layout.table.as_ref().unwrap().header_height();
        (view.y(copy), view.y(copy + height))
    });
    let painted = editor.read_with(cx, |editor, _| editor.painted_selection.clone());
    assert!(
        painted.iter().any(|rect| rect.top() >= bottom - px(1.)),
        "the rows below the copy are selected: {painted:?}"
    );
    for rect in &painted {
        assert!(
            rect.bottom() <= top + px(1.) || rect.top() >= bottom - px(1.),
            "{rect:?} lies on the copy of the header, {top:?} to {bottom:?}"
        );
    }
}

#[gpui::test]
fn a_drag_across_cells_selects_a_rectangle(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let from = cell_of(&editor, cx, 1, 0, 0);
    let to = cell_of(&editor, cx, 1, 1, 1);
    let start = point_at(&editor, cx, Position::new(1, from.start + 2));
    let end = point_at(&editor, cx, Position::new(1, to.start + 2));
    press(cx, start);
    // Inside the first cell it selects text.
    let within = point_at(&editor, cx, Position::new(1, from.start + 5));
    drag_to(cx, within);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.state().covered_cells(), None);
        assert_eq!(editor.state().selected_text(), "ll ");
    });
    drag_to(cx, end);
    release(cx, end);
    editor.read_with(cx, |editor, _| {
        assert_eq!(
            editor.state().covered_cells(),
            Some((1, CellRect::spanning(Cell::new(0, 0), Cell::new(1, 1))))
        );
    });
    // Drawn as the boxes of the cells: two rows, two columns wide each.
    let (left, middle) = laid_out(&editor, cx, |lay| {
        let view = lay.view();
        let placed = lay.placed(1).unwrap();
        let edges = &placed.layout.table.as_ref().unwrap().edges;
        (view.x(edges[0]), view.x(edges[2]))
    });
    let painted = editor.read_with(cx, |editor, _| editor.painted_selection.clone());
    assert_eq!(painted.len(), 2, "{painted:?}");
    for rect in painted {
        assert!((rect.left() - left).abs() <= px(1.), "{rect:?}");
        assert!((rect.right() - middle).abs() <= px(1.), "{rect:?}");
    }
}

fn press_times(cx: &mut VisualTestContext, at: Point<Pixels>, click_count: usize) {
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count,
        first_mouse: false,
    });
    cx.run_until_parked();
}

/// The text of a cell of the table at block `block`.
fn cell_text(
    editor: &Entity<Editor>,
    cx: &mut VisualTestContext,
    block: usize,
    row: usize,
    column: usize,
) -> String {
    editor.read_with(cx, |editor, _| {
        editor.document().blocks()[block]
            .cell_content(Cell::new(row, column))
            .expect("a cell")
            .text()
            .to_string()
    })
}

/// A table with an empty cell between two that hold words.
fn with_an_empty_cell() -> Document {
    flowing(vec![
        p("Before."),
        table(
            false,
            &[
                vec![s("One two"), s(""), s("Three")],
                vec![s("Four"), s("Five"), s("Six")],
            ],
        ),
        p("After."),
    ])
}

#[gpui::test]
fn a_double_click_selects_a_word_of_its_cell(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(with_an_empty_cell(), EditorConfig::full(), cx);
    // At a cell's end: the last word of the cell, never its separator.
    let first = cell_of(&editor, cx, 1, 0, 0);
    let end = point_at(&editor, cx, Position::new(1, first.end));
    press_times(cx, end, 2);
    release(cx, end);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.state().covered_cells(), None);
        assert_eq!(editor.state().selected_text(), "two");
    });
    cx.simulate_input("x");
    assert_eq!(cell_text(&editor, cx, 1, 0, 0), "One x");
    assert_eq!(cell_text(&editor, cx, 1, 0, 1), "");
    assert_eq!(cell_text(&editor, cx, 1, 0, 2), "Three");
    // In an empty cell: its one position, and nothing of the next cell.
    let empty = cell_of(&editor, cx, 1, 0, 1);
    let at = point_at(&editor, cx, Position::new(1, empty.start));
    press_times(cx, at, 2);
    release(cx, at);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.state().covered_cells(), None);
        assert!(editor.selection().is_collapsed());
        assert_eq!(editor.selection().head, Position::new(1, empty.start));
    });
    cx.simulate_input("y");
    assert_eq!(cell_text(&editor, cx, 1, 0, 1), "y");
    assert_eq!(cell_text(&editor, cx, 1, 0, 2), "Three");
    // Dragging on extends by the words of the cells it reaches.
    let first = cell_of(&editor, cx, 1, 0, 0);
    let on = point_at(&editor, cx, Position::new(1, first.start + 1));
    press_times(cx, on, 2);
    let target = point_at(&editor, cx, Position::new(1, first.start + 5));
    drag_to(cx, target);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.state().covered_cells(), None);
        assert_eq!(editor.state().selected_text(), "One x");
    });
    let below = cell_of(&editor, cx, 1, 1, 1);
    let to = point_at(&editor, cx, Position::new(1, below.start + 1));
    drag_to(cx, to);
    release(cx, to);
    editor.read_with(cx, |editor, _| {
        assert_eq!(
            editor.state().covered_cells(),
            Some((1, CellRect::spanning(Cell::new(0, 0), Cell::new(1, 1))))
        );
    });
}

#[gpui::test]
fn a_triple_click_selects_the_text_of_its_cell(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let cell = cell_of(&editor, cx, 1, 1, 1);
    let at = point_at(&editor, cx, Position::new(1, cell.start + 2));
    press_times(cx, at, 3);
    release(cx, at);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.state().covered_cells(), None);
        assert_eq!(editor.state().selected_text(), "Cell 1 1");
        assert_eq!(
            editor.state().selection().range(),
            TextRange::in_block(1, cell.start, cell.end)
        );
    });
    // Typing replaces that cell's text and no other.
    cx.simulate_input("x");
    assert_eq!(cell_text(&editor, cx, 1, 1, 1), "x");
    assert_eq!(cell_text(&editor, cx, 1, 1, 0), "Cell 1 0");
    assert_eq!(cell_text(&editor, cx, 1, 1, 2), "Cell 1 2");
    assert_eq!(cell_text(&editor, cx, 1, 0, 1), "Cell 0 1");
    // Dragging on within the cell keeps the cell; into the next one, the
    // two cells and not the whole table.
    let cell = cell_of(&editor, cx, 1, 0, 0);
    let at = point_at(&editor, cx, Position::new(1, cell.start + 2));
    press_times(cx, at, 3);
    let target = point_at(&editor, cx, Position::new(1, cell.start + 5));
    drag_to(cx, target);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.state().selected_text(), "Cell 0 0");
    });
    let next = cell_of(&editor, cx, 1, 0, 1);
    let to = point_at(&editor, cx, Position::new(1, next.start + 2));
    drag_to(cx, to);
    release(cx, to);
    editor.read_with(cx, |editor, _| {
        assert_eq!(
            editor.state().covered_cells(),
            Some((1, CellRect::spanning(Cell::new(0, 0), Cell::new(0, 1))))
        );
    });
    // Outside a table a triple click is still the whole paragraph.
    let at = point_at(&editor, cx, Position::new(0, 2));
    press_times(cx, at, 3);
    release(cx, at);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.state().selected_text().trim_end(), "Before.");
    });
}

#[gpui::test]
fn a_right_click_on_a_cell_outside_the_rectangle_selects_there(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    // The first column of two rows: the bytes between its ends hold the
    // rest of the first row, which the rectangle leaves out.
    let from = cell_of(&editor, cx, 1, 0, 0);
    let to = cell_of(&editor, cx, 1, 1, 0);
    editor.update(cx, |editor, cx| {
        editor.edit(
            |state| {
                state.set_selection(Selection::new(
                    Position::new(1, from.start + 1),
                    Position::new(1, to.start + 1),
                ))
            },
            cx,
        );
    });
    let rect = CellRect::spanning(Cell::new(0, 0), Cell::new(1, 0));
    // A right-click inside the rectangle keeps it.
    let target = point_at(&editor, cx, Position::new(1, from.start + 2));
    super::mouse::right_click(cx, target);
    cx.run_until_parked();
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.state().covered_cells()),
        Some((1, rect.clone()))
    );
    // One on a cell of the first row that it leaves out is that cell's.
    let other = cell_of(&editor, cx, 1, 0, 2);
    let target = point_at(&editor, cx, Position::new(1, other.start + 1));
    super::mouse::right_click(cx, target);
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.state().covered_cells(), None);
        assert_eq!(
            editor.table_at_caret().map(|table| table.cell),
            Some(Cell::new(0, 2))
        );
    });
}

#[gpui::test]
fn paste_as_plain_text_past_the_limits_of_a_table_says_so(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let notices = Rc::new(RefCell::new(Vec::new()));
    let seen = notices.clone();
    cx.update(|_, cx| {
        cx.subscribe(&editor, move |_, event: &EditorEvent, _| {
            if let EditorEvent::TableNotice(notice) = event {
                seen.borrow_mut().push(*notice);
            }
        })
        .detach();
    });
    let cell = cell_of(&editor, cx, 1, 0, 0);
    put_caret(&editor, cx, Position::new(1, cell.start));
    // Twenty-five columns into a table that can have twenty.
    let wide = (0..25)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("\t");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(wide));
    cx.simulate_keystrokes("cmd-shift-v");
    assert_eq!(*notices.borrow(), [TableNotice::PasteJoined]);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.document().blocks()[1].column_count(), 20);
    });
    // Within the limits nothing is said.
    notices.borrow_mut().clear();
    put_caret(&editor, cx, Position::new(1, cell.start));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("a\tb".into()));
    cx.simulate_keystrokes("cmd-shift-v");
    assert_eq!(*notices.borrow(), Vec::<TableNotice>::new());
}

// --- The drag of a column's border -------------------------------------------------

#[gpui::test]
fn the_cursor_over_an_inner_border_is_the_resize_cursor_and_over_a_repeated_header_the_arrow(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let (editor, cx) = open(
        paged(vec![listing(80), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    let (copy, first) = on_the_repeated_header(&editor, cx);
    let (border, on_copy, in_row) = laid_out(&editor, cx, |lay| {
        let view = lay.view();
        let placed = lay.placed(0).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        (
            view.x(table.edges[1]),
            view.y(copy + table.header_height() / 2.),
            view.y(placed.band_top(first) + px(10.)),
        )
    });
    let middle_of_column = border - px(40.);
    // In a cell: text.
    assert_eq!(
        cursor_at(&editor, cx, point(middle_of_column, in_row)),
        CursorStyle::IBeam
    );
    // Within three pixels of the inner border: the resize cursor, in a
    // row and on the copy of the header.
    for dx in [-2.5, 0., 2.5] {
        assert_eq!(
            cursor_at(&editor, cx, point(border + px(dx), in_row)),
            CursorStyle::ResizeColumn
        );
        assert_eq!(
            cursor_at(&editor, cx, point(border + px(dx), on_copy)),
            CursorStyle::ResizeColumn
        );
    }
    assert_eq!(
        cursor_at(&editor, cx, point(border + px(5.), in_row)),
        CursorStyle::IBeam
    );
    // Elsewhere on the copy: the arrow.
    assert_eq!(
        cursor_at(&editor, cx, point(middle_of_column, on_copy)),
        CursorStyle::Arrow
    );
    // Not the table's outer edges.
    let outer = laid_out(&editor, cx, |lay| {
        let view = lay.view();
        let placed = lay.placed(0).unwrap();
        view.x(placed.layout.table.as_ref().unwrap().edges[0])
    });
    assert_eq!(
        cursor_at(&editor, cx, point(outer + px(1.), in_row)),
        CursorStyle::IBeam
    );
    // Read-only: no border to drag, the copy still the arrow.
    editor.update(cx, |editor, cx| {
        editor.update_config(|config| config.read_only = true, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        cursor_at(&editor, cx, point(border, in_row)),
        CursorStyle::IBeam
    );
    assert_eq!(
        cursor_at(&editor, cx, point(middle_of_column, on_copy)),
        CursorStyle::Arrow
    );
}

/// The pointer on the border right of column `border`, in the middle of
/// the first row.
fn on_border(editor: &Entity<Editor>, cx: &mut VisualTestContext, border: usize) -> Point<Pixels> {
    let zone = border_x(editor, cx, border);
    let row = cell_of(editor, cx, 1, 0, 0);
    let y = point_at(editor, cx, Position::new(1, row.start)).y;
    point(zone.center().x, y)
}

/// How wide the table at block 1 is, in window pixels.
fn table_width(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Pixels {
    laid_out(editor, cx, |lay| {
        let view = lay.view();
        let placed = lay.placed(1).unwrap();
        let edges = &placed.layout.table.as_ref().unwrap().edges;
        view.len(*edges.last().unwrap() - edges[0])
    })
}

#[gpui::test]
fn dragging_a_column_border_previews_and_is_one_undo_step(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let equal = equal_widths(3);
    let before = laid_out_shares(&editor, cx, 1);
    let start = on_border(&editor, cx, 0);
    let width = table_width(&editor, cx);
    press(cx, start);
    assert!(dragging(&editor, cx));
    // A tenth of the table to the right.
    drag_to(cx, start + point(width * 0.1, px(0.)));
    let shown = laid_out_shares(&editor, cx, 1);
    assert!(shown[0] > before[0] + 0.08, "{shown:?} {before:?}");
    assert!(
        (shown[2] - before[2]).abs() < 0.001,
        "the third column stays"
    );
    // The document knows nothing of it yet, and the chip says the two.
    assert_eq!(widths(&editor, cx, 1), (equal.clone(), false));
    assert!(!can_undo(&editor, cx));
    let chip = editor.read_with(cx, |editor, _| editor.painted_chip.clone());
    let percent = |share: f32| (share * 100.).round() as u32;
    assert_eq!(
        chip.as_deref(),
        Some(format!("{} % \u{00B7} {} %", percent(shown[0]), percent(shown[1])).as_str())
    );
    // The cursor says what is going on wherever the pointer is.
    assert_eq!(
        editor.read_with(cx, |editor, _| editor
            .painted_cursors
            .last()
            .map(|(_, c)| *c)),
        Some(CursorStyle::ResizeColumn)
    );
    release(cx, start + point(width * 0.1, px(0.)));
    assert!(!dragging(&editor, cx));
    let (stored, set) = widths(&editor, cx, 1);
    assert!(set);
    assert!(
        stored[0] > equal[0] + 80 && (stored[0] - equal[0]) % 5 == 0,
        "{stored:?}"
    );
    assert_eq!(stored[2], equal[2]);
    assert_eq!(stored.iter().map(|w| u32::from(*w)).sum::<u32>(), 1000);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.painted_chip.clone()),
        None
    );
    // One step of undo takes it back.
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(widths(&editor, cx, 1), (equal, false));
    assert!(!can_undo(&editor, cx));
    assert_eq!(laid_out_shares(&editor, cx, 1), before);
}

#[gpui::test]
fn escape_during_a_border_drag_changes_nothing(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let before = laid_out_shares(&editor, cx, 1);
    let start = on_border(&editor, cx, 1);
    let width = table_width(&editor, cx);
    press(cx, start);
    drag_to(cx, start - point(width * 0.15, px(0.)));
    assert_ne!(laid_out_shares(&editor, cx, 1), before);
    cx.simulate_keystrokes("escape");
    assert!(!dragging(&editor, cx));
    assert_eq!(laid_out_shares(&editor, cx, 1), before);
    // Moving on and letting go changes nothing either.
    drag_to(cx, start - point(width * 0.2, px(0.)));
    release(cx, start - point(width * 0.2, px(0.)));
    assert_eq!(widths(&editor, cx, 1), (equal_widths(3), false));
    assert!(!can_undo(&editor, cx));
    assert_eq!(laid_out_shares(&editor, cx, 1), before);
}

#[gpui::test]
fn a_border_drag_stops_at_the_minimum_width(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let equal = equal_widths(3);
    let start = on_border(&editor, cx, 0);
    let width = table_width(&editor, cx);
    press(cx, start);
    drag_to(cx, start + point(width, px(0.)));
    release(cx, start + point(width, px(0.)));
    let (stored, _) = widths(&editor, cx, 1);
    assert_eq!(
        stored,
        vec![
            equal[0] + equal[1] - MIN_COLUMN_WIDTH,
            MIN_COLUMN_WIDTH,
            equal[2]
        ]
    );
    // And to the left.
    let start = on_border(&editor, cx, 0);
    press(cx, start);
    drag_to(cx, start - point(width, px(0.)));
    release(cx, start - point(width, px(0.)));
    let (stored, _) = widths(&editor, cx, 1);
    assert_eq!(
        stored,
        vec![
            MIN_COLUMN_WIDTH,
            equal[0] + equal[1] - MIN_COLUMN_WIDTH,
            equal[2]
        ]
    );
}

#[gpui::test]
fn a_border_drag_released_where_it_started_adds_no_undo_step(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let start = on_border(&editor, cx, 0);
    let width = table_width(&editor, cx);
    press(cx, start);
    drag_to(cx, start + point(width * 0.2, px(0.)));
    drag_to(cx, start);
    release(cx, start);
    assert_eq!(widths(&editor, cx, 1), (equal_widths(3), false));
    assert!(!can_undo(&editor, cx));
    // A press without a move neither.
    press(cx, start);
    release(cx, start);
    assert!(!can_undo(&editor, cx));

    // Widths off the grid of steps, as Wider Column leaves them: a drag
    // back to the start, and a move of a pixel, keep them as they are.
    let cell = cell_of(&editor, cx, 1, 0, 0);
    put_caret(&editor, cx, Position::new(1, cell.start));
    cx.dispatch_action(WidenColumn);
    let (widened, set) = widths(&editor, cx, 1);
    assert!(set);
    assert!(widened.iter().any(|width| width % 5 != 0), "{widened:?}");
    let shares = laid_out_shares(&editor, cx, 1);
    let start = on_border(&editor, cx, 0);
    press(cx, start);
    drag_to(cx, start + point(px(1.), px(0.)));
    assert_eq!(
        laid_out_shares(&editor, cx, 1),
        shares,
        "a pixel moves nothing"
    );
    drag_to(cx, start + point(width * 0.2, px(0.)));
    drag_to(cx, start);
    release(cx, start);
    assert_eq!(widths(&editor, cx, 1), (widened, true));
    // One step of undo is Wider Column's.
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(widths(&editor, cx, 1), (equal_widths(3), false));
    assert!(!can_undo(&editor, cx));
}

#[gpui::test]
fn a_border_drag_shapes_only_the_cells_of_its_two_columns(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(
        flowing(vec![p("Before."), grid(true, 4, 4), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    editor.update(cx, |editor, cx| editor.finish_layout(cx));
    let start = on_border(&editor, cx, 1);
    let width = table_width(&editor, cx);
    press(cx, start);
    let shaped = || SHAPED_CELLS.with(|count| count.get());
    let before = shaped();
    drag_to(cx, start + point(width * 0.1, px(0.)));
    editor.update(cx, |editor, cx| editor.finish_layout(cx));
    assert_eq!(shaped() - before, 2 * 4, "the cells of columns 1 and 2");
    let before = shaped();
    release(cx, start + point(width * 0.1, px(0.)));
    editor.update(cx, |editor, cx| editor.finish_layout(cx));
    // The release stores the widths that were shown: nothing to shape.
    assert_eq!(shaped() - before, 0);
}

#[gpui::test]
fn a_border_drag_ends_when_the_table_changes_shape_meanwhile(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let start = on_border(&editor, cx, 0);
    let width = table_width(&editor, cx);
    press(cx, start);
    drag_to(cx, start + point(width * 0.1, px(0.)));
    // A column comes in from elsewhere (an agent's change).
    let changed = editor.read_with(cx, |editor, _| {
        let mut state = EditorState::new(editor.document().clone());
        let cell = editor.document().blocks()[1]
            .cell_range(Cell::new(0, 2))
            .unwrap();
        state.set_caret(Position::new(1, cell.start));
        assert!(state.insert_columns_right());
        state.document().clone()
    });
    editor.update(cx, |editor, cx| {
        editor.adopt_document(changed, cx);
    });
    cx.run_until_parked();
    assert!(!dragging(&editor, cx), "the drag ended");
    // No widths were stored, the preview is gone and the table is as the
    // change left it.
    let (stored, set) = widths(&editor, cx, 1);
    assert!(!set);
    assert_eq!(stored, equal_widths(4));
    let shares = laid_out_shares(&editor, cx, 1);
    assert!(
        shares.iter().all(|share| (share - 0.25).abs() < 0.01),
        "{shares:?}"
    );
    drag_to(cx, start + point(width * 0.2, px(0.)));
    release(cx, start + point(width * 0.2, px(0.)));
    assert_eq!(widths(&editor, cx, 1), (equal_widths(4), false));
}

#[gpui::test]
fn a_border_drag_ends_when_its_table_is_removed(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let start = on_border(&editor, cx, 0);
    let width = table_width(&editor, cx);
    press(cx, start);
    drag_to(cx, start + point(width * 0.1, px(0.)));
    editor.update(cx, |editor, cx| {
        editor.edit(
            |state| {
                state.set_caret(Position::new(1, 0));
                state.delete_table()
            },
            cx,
        );
    });
    cx.run_until_parked();
    assert!(!dragging(&editor, cx));
    drag_to(cx, start + point(width * 0.2, px(0.)));
    release(cx, start + point(width * 0.2, px(0.)));
    editor.read_with(cx, |editor, _| {
        assert!(
            editor
                .document()
                .blocks()
                .iter()
                .all(|block| !block.is_table())
        );
        assert_eq!(editor.document().plain_text(), "Before.\nAfter.");
    });
    // One undo brings the table back as it was, with no widths.
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(widths(&editor, cx, 1), (equal_widths(3), false));
}

// --- The input method ---------------------------------------------------------------

#[gpui::test]
fn the_input_method_sees_only_the_cell(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let cell = cell_of(&editor, cx, 1, 1, 1);
    put_caret(&editor, cx, Position::new(1, cell.start + 3));
    let elsewhere = cell_of(&editor, cx, 1, 2, 0);
    let other = point_at(&editor, cx, Position::new(1, elsewhere.start + 2));
    let inside = point_at(&editor, cx, Position::new(1, cell.start + 2));
    editor.update_in(cx, |editor, window, cx| {
        let mut adjusted = None;
        assert_eq!(
            editor
                .text_for_range(0..100, &mut adjusted, window, cx)
                .as_deref(),
            Some("Cell 1 1")
        );
        assert_eq!(adjusted, Some(0..8));
        let selected = editor.selected_text_range(false, window, cx).unwrap();
        assert_eq!(selected.range, 3..3);
        // A point in another cell is not in the input method's document;
        // one in this cell is, counted from the cell's start.
        assert_eq!(editor.character_index_for_point(other, window, cx), None);
        assert_eq!(
            editor.character_index_for_point(inside, window, cx),
            Some(2)
        );
        // Typing goes in at the caret, in the cell.
        editor.replace_text_in_range(Some(8..8), "!", window, cx);
        assert_eq!(
            editor.document().blocks()[1]
                .cell_content(Cell::new(1, 1))
                .unwrap()
                .text(),
            "Cell 1 1!"
        );
        // A composition is marked in the cell's own units.
        editor.replace_and_mark_text_in_range(None, "\u{304b}", None, window, cx);
        assert_eq!(editor.marked_text_range(window, cx), Some(9..10));
        editor.replace_text_in_range(None, "\u{82b1}", window, cx);
    });
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.document().blocks()[1]
            .cell_content(Cell::new(1, 1))
            .unwrap()
            .text()
            .to_string()),
        "Cell 1 1!\u{82b1}"
    );
}

#[gpui::test]
fn a_composition_over_covered_cells_clears_them_and_composes_in_the_first(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let original = editor.read_with(cx, |editor, _| editor.document().clone());
    let from = cell_of(&editor, cx, 1, 0, 0);
    let to = cell_of(&editor, cx, 1, 1, 1);
    editor.update(cx, |editor, cx| {
        editor.edit(
            |state| {
                state.set_selection(Selection::new(
                    Position::new(1, from.start + 1),
                    Position::new(1, to.start + 1),
                ))
            },
            cx,
        );
    });
    let content = |editor: &Entity<Editor>, cx: &mut VisualTestContext, row, column| {
        editor.read_with(cx, |editor, _| {
            editor.document().blocks()[1]
                .cell_content(Cell::new(row, column))
                .unwrap()
                .text()
                .to_string()
        })
    };
    editor.update_in(cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "\u{304b}", None, window, cx);
        assert_eq!(editor.marked_text_range(window, cx), Some(0..1));
    });
    assert_eq!(content(&editor, cx, 0, 0), "\u{304b}");
    for (row, column) in [(0, 1), (1, 0), (1, 1)] {
        assert_eq!(content(&editor, cx, row, column), "", "cell {row} {column}");
    }
    assert_eq!(content(&editor, cx, 2, 2), "Cell 2 2");
    editor.update_in(cx, |editor, window, cx| {
        editor.replace_text_in_range(None, "\u{82b1}", window, cx);
        assert_eq!(editor.marked_range(), None);
    });
    assert_eq!(content(&editor, cx, 0, 0), "\u{82b1}");
    // The whole of it, the emptied cells included, is one undo step.
    cx.simulate_keystrokes("cmd-z");
    editor.read_with(cx, |editor, _| {
        assert_eq!(
            editor.document().blocks()[1].text(),
            original.blocks()[1].text()
        );
    });
}

#[gpui::test]
fn a_composition_over_blocks_above_a_table_stays_out_of_its_cells(cx: &mut TestAppContext) {
    setup(cx);
    // From the first divider to the second: the deletion removes every
    // block it touches, which would leave the caret in the table's first
    // cell. A composition is typing: an empty paragraph stays above the
    // table and takes it, as `EditorState::delete_selection_to_type` says.
    let divider = || Block::new(BlockKind::Divider);
    let cells = vec![
        vec!["a1".to_string(), "b1".to_string()],
        vec!["a2".to_string(), "b2".to_string()],
    ];
    let (editor, cx) = open(
        flowing(vec![
            p("ab"),
            divider(),
            p("cd"),
            divider(),
            table(true, &cells),
        ]),
        EditorConfig::full(),
        cx,
    );
    let original = editor.read_with(cx, |editor, _| editor.document().clone());
    editor.update(cx, |editor, cx| {
        editor.edit(
            |state| state.set_selection(Selection::new(Position::new(1, 0), Position::new(3, 0))),
            cx,
        );
    });
    editor.update_in(cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "\u{304b}", None, window, cx);
        editor.replace_text_in_range(None, "\u{82b1}", window, cx);
    });
    editor.read_with(cx, |editor, _| {
        let blocks = editor.document().blocks();
        assert_eq!(blocks.len(), 3, "ab, the kept paragraph, the table");
        assert_eq!(blocks[0].text(), "ab");
        assert_eq!(blocks[1].kind(), &BlockKind::Paragraph);
        assert_eq!(blocks[1].text(), "\u{82b1}");
        assert_eq!(
            blocks[2].text(),
            original.blocks()[4].text(),
            "the cells are as they were"
        );
    });
    // The deletion and the composition are one undo step.
    cx.simulate_keystrokes("cmd-z");
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.document().blocks().len(), original.blocks().len());
        assert_eq!(
            editor.document().blocks()[4].text(),
            original.blocks()[4].text()
        );
    });
}

#[gpui::test]
fn a_refused_replacement_marks_nothing(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let original = editor.read_with(cx, |editor, _| editor.document().clone());
    let first = cell_of(&editor, cx, 1, 0, 0);
    let second = cell_of(&editor, cx, 1, 0, 1);
    put_caret(&editor, cx, Position::new(1, first.start + 2));
    // A composition whose marked range runs across the separator (as a
    // change of the text underneath it could leave it): the engine
    // refuses to replace it.
    editor.update_in(cx, |editor, window, cx| {
        editor.state.begin_undo_group();
        editor.marked = Some(MarkedText {
            block: 1,
            range: first.start + 2..second.start + 2,
        });
        editor.replace_and_mark_text_in_range(None, "\u{304b}", None, window, cx);
        assert_eq!(editor.marked_range(), None);
        assert_eq!(editor.marked_text_range(window, cx), None);
    });
    editor.read_with(cx, |editor, _| {
        assert_eq!(
            editor.document().blocks()[1].text(),
            original.blocks()[1].text()
        );
    });
    // The next key types as ever.
    cx.simulate_input("x");
    editor.read_with(cx, |editor, _| {
        assert_eq!(
            editor.document().blocks()[1]
                .cell_content(Cell::new(0, 0))
                .unwrap()
                .text(),
            "Cexll 0 0"
        );
    });
}

// --- What is on screen ------------------------------------------------------------

/// One row of three cells of 150 lines each ("A 1" ... "C 150"), the
/// view cutting through it: from line 10 down.
fn a_tall_row(cx: &mut TestAppContext) -> (Entity<Editor>, &mut VisualTestContext, String) {
    let rows = vec![vec![lines("A", 150), lines("B", 150), lines("C", 150)]];
    let (editor, cx) = open(
        flowing(vec![p("Before."), table(false, &rows), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    editor.update(cx, |editor, cx| editor.finish_layout(cx));
    let text = editor.read_with(cx, |editor, _| {
        editor.document().blocks()[1].text().to_string()
    });
    let tenth = text.find("A 10\n").unwrap();
    let top = laid_out(&editor, cx, |lay| {
        let placed = lay.placed(1).unwrap();
        placed.row_top(placed.layout.row_for_offset(tenth))
    });
    scroll_to(&editor, cx, top);
    (editor, cx, text)
}

fn find_in(text: &str, what: &str) -> TextRange {
    let start = text.find(what).unwrap();
    TextRange::in_block(1, start, start + what.len())
}

#[gpui::test]
fn a_match_in_the_second_column_of_a_tall_row_in_view_is_on_screen(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx, text) = a_tall_row(cx);
    let height = laid_out(&editor, cx, |lay| lay.env().view_height());
    assert!(height < px(27. * 130.), "the view shows part of the row");
    editor.read_with(cx, |editor, _| {
        assert!(editor.is_on_screen(find_in(&text, "B 12\n")));
        assert!(editor.is_on_screen(find_in(&text, "C 11\n")));
        assert!(editor.is_on_screen(find_in(&text, "A 10\n")));
        // Above the view, in the same column.
        assert!(!editor.is_on_screen(find_in(&text, "B 2\n")));
    });
}

#[gpui::test]
fn an_offscreen_line_of_the_first_column_is_not_on_screen(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx, text) = a_tall_row(cx);
    editor.read_with(cx, |editor, _| {
        let late = find_in(&text, "A 145\n");
        // The visible range runs from the first column to the third, so
        // it holds the line; it is not on screen all the same.
        let visible = editor.visible_range().unwrap();
        assert!(visible.start <= late.start && late.end <= visible.end);
        assert!(!editor.is_on_screen(late));
        assert!(!editor.is_on_screen(find_in(&text, "A 1\n")));
        // A range from a line in view to one out of view is not on screen.
        let from = find_in(&text, "A 12\n");
        assert!(!editor.is_on_screen(TextRange::new(from.start, late.end)));
    });
}

// --- Commands and keys ----------------------------------------------------------------

#[gpui::test]
fn tab_is_next_cell_in_a_table_and_indent_elsewhere(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(
        flowing(vec![
            Block::with_text(BlockKind::BulletItem, "An item"),
            grid(false, 2, 2),
            p("After."),
        ]),
        EditorConfig::full(),
        cx,
    );
    let first = cell_of(&editor, cx, 1, 0, 0);
    put_caret(&editor, cx, Position::new(1, first.start));
    cx.simulate_keystrokes("tab");
    assert_eq!(caret_cell(&editor, cx), Some((1, Cell::new(0, 1))));
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(caret_cell(&editor, cx), Some((1, Cell::new(0, 0))));
    // In the last cell a new row, the caret in its first cell.
    let last = cell_of(&editor, cx, 1, 1, 1);
    put_caret(&editor, cx, Position::new(1, last.end));
    cx.simulate_keystrokes("tab");
    assert_eq!(caret_cell(&editor, cx), Some((1, Cell::new(2, 0))));
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.document().blocks()[1].row_count()),
        3
    );
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.document().blocks()[1].row_count()),
        2
    );
    // Outside a table it indents, as ever.
    put_caret(&editor, cx, Position::new(0, 2));
    cx.simulate_keystrokes("tab");
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.document().blocks()[0].indent()),
        1
    );
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.document().blocks()[0].indent()),
        0
    );
    // cmd-enter in a table: a paragraph below it, no page break in it.
    put_caret(&editor, cx, Position::new(1, first.start));
    cx.simulate_keystrokes("cmd-enter");
    editor.read_with(cx, |editor, _| {
        let blocks = editor.document().blocks();
        assert!(blocks[1].is_table());
        assert_eq!(blocks[2].kind(), &BlockKind::Paragraph);
        assert!(blocks[2].is_empty());
        assert_eq!(editor.selection().head, Position::new(2, 0));
    });
}

/// A parent of the editor that counts the table commands that reach it.
struct Host {
    editor: Entity<Editor>,
    reached: Rc<RefCell<Vec<&'static str>>>,
}

impl Host {
    fn seen<A: gpui::Action>(
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> impl Fn(&A, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |host: &mut Host, _: &A, _, _| host.reached.borrow_mut().push(name))
    }
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .on_action::<InsertRowAbove>(Self::seen("row above", cx))
            .on_action::<InsertRowBelow>(Self::seen("row below", cx))
            .on_action::<InsertColumnLeft>(Self::seen("column left", cx))
            .on_action::<InsertColumnRight>(Self::seen("column right", cx))
            .on_action::<DeleteRow>(Self::seen("delete row", cx))
            .on_action::<DeleteColumn>(Self::seen("delete column", cx))
            .on_action::<DeleteTable>(Self::seen("delete table", cx))
            .on_action::<ToggleHeaderRow>(Self::seen("header", cx))
            .on_action::<WidenColumn>(Self::seen("wider", cx))
            .on_action::<NarrowColumn>(Self::seen("narrower", cx))
            .on_action::<EqualColumnWidths>(Self::seen("equal", cx))
            .on_action::<SelectTable>(Self::seen("select", cx))
            .on_action::<ParagraphAboveTable>(Self::seen("above", cx))
            .on_action::<ParagraphBelowTable>(Self::seen("below", cx))
            .on_action::<InsertTable>(Self::seen("insert", cx))
            .on_action::<SetHeading1>(Self::seen("heading 1", cx))
            .on_action::<SetHeading2>(Self::seen("heading 2", cx))
            .on_action::<ToggleBulletList>(Self::seen("bullets", cx))
            .on_action::<AlignJustify>(Self::seen("justify", cx))
            .child(self.editor.clone())
    }
}

#[gpui::test]
fn a_table_command_outside_a_table_travels_on(cx: &mut TestAppContext) {
    setup(cx);
    let reached = Rc::new(RefCell::new(Vec::new()));
    let (host, cx) = cx.add_window_view(|window, cx| {
        let editor = cx.new(|cx| Editor::new(three_columns(), EditorConfig::full(), window, cx));
        editor.read(cx).focus(window);
        Host {
            editor,
            reached: reached.clone(),
        }
    });
    cx.update(|window, _| window.activate_window());
    let editor = host.read_with(cx, |host, _| host.editor.clone());
    cx.run_until_parked();
    let notices = Rc::new(RefCell::new(Vec::new()));
    let seen = notices.clone();
    cx.update(|_, cx| {
        cx.subscribe(&editor, move |_, event: &EditorEvent, _| {
            if let EditorEvent::TableNotice(notice) = event {
                seen.borrow_mut().push(*notice);
            }
        })
        .detach();
    });
    let revision =
        |cx: &mut VisualTestContext| editor.read_with(cx, |editor, _| editor.state().revision());

    // Outside a table: nothing changes, and every one of the fourteen
    // that need a table goes on.
    put_caret(&editor, cx, Position::new(0, 2));
    let before = revision(cx);
    cx.dispatch_action(InsertRowAbove);
    cx.dispatch_action(InsertRowBelow);
    cx.dispatch_action(InsertColumnLeft);
    cx.dispatch_action(InsertColumnRight);
    cx.dispatch_action(DeleteRow);
    cx.dispatch_action(DeleteColumn);
    cx.dispatch_action(DeleteTable);
    cx.dispatch_action(ToggleHeaderRow);
    cx.dispatch_action(WidenColumn);
    cx.dispatch_action(NarrowColumn);
    cx.dispatch_action(EqualColumnWidths);
    cx.dispatch_action(SelectTable);
    cx.dispatch_action(ParagraphAboveTable);
    cx.dispatch_action(ParagraphBelowTable);
    assert_eq!(revision(cx), before);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.selection().head),
        Position::new(0, 2)
    );
    assert_eq!(
        *reached.borrow(),
        [
            "row above",
            "row below",
            "column left",
            "column right",
            "delete row",
            "delete column",
            "delete table",
            "header",
            "wider",
            "narrower",
            "equal",
            "select",
            "above",
            "below"
        ]
    );
    // Turn Into is the text's outside a table.
    reached.borrow_mut().clear();
    cx.dispatch_action(SetHeading1);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.document().blocks()[0].kind().clone()),
        BlockKind::heading(1)
    );
    assert_eq!(*reached.borrow(), Vec::<&str>::new());

    // In a table Turn Into changes nothing and goes on, so that whoever
    // holds the editor can say why; with a paragraph under the selection
    // too it is the text's.
    let cell = cell_of(&editor, cx, 1, 0, 0);
    put_caret(&editor, cx, Position::new(1, cell.start + 1));
    let before = revision(cx);
    cx.dispatch_action(SetHeading1);
    cx.dispatch_action(ToggleBulletList);
    assert_eq!(revision(cx), before);
    assert_eq!(*reached.borrow(), ["heading 1", "bullets"]);
    reached.borrow_mut().clear();
    editor.update(cx, |editor, cx| {
        editor.edit(
            |state| state.set_selection(Selection::new(Position::new(0, 1), Position::new(1, 2))),
            cx,
        );
    });
    cx.dispatch_action(ToggleBulletList);
    editor.read_with(cx, |editor, _| {
        let blocks = editor.document().blocks();
        assert_eq!(blocks[0].kind(), &BlockKind::BulletItem);
        assert!(blocks[1].is_table());
    });
    assert_eq!(*reached.borrow(), Vec::<&str>::new());
    // A selection from a cell to the start of the paragraph below does not
    // touch the paragraph: the core finds nothing to change, so the
    // command goes on as with the caret in a cell.
    let select = |editor: &Entity<Editor>, cx: &mut VisualTestContext, a: Position, z: Position| {
        editor.update(cx, |editor, cx| {
            editor.edit(|state| state.set_selection(Selection::new(a, z)), cx);
        });
    };
    let cell = cell_of(&editor, cx, 1, 2, 0);
    select(
        &editor,
        cx,
        Position::new(1, cell.start + 1),
        Position::new(2, 0),
    );
    let before = revision(cx);
    cx.dispatch_action(SetHeading1);
    cx.dispatch_action(ToggleBulletList);
    assert_eq!(revision(cx), before);
    assert_eq!(*reached.borrow(), ["heading 1", "bullets"]);
    reached.borrow_mut().clear();
    // A table and the divider right below it: a void block is never
    // turned into anything either, so the command goes on.
    let cell = cell_of(&editor, cx, 1, 2, 0);
    put_caret(&editor, cx, Position::new(1, cell.start + 1));
    editor.update(cx, |editor, cx| {
        editor.edit(|state| state.insert_divider(), cx);
    });
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        let blocks = editor.document().blocks();
        assert!(blocks[1].is_table());
        assert_eq!(blocks[2].kind(), &BlockKind::Divider);
    });
    let cell = cell_of(&editor, cx, 1, 2, 0);
    select(
        &editor,
        cx,
        Position::new(1, cell.start + 1),
        Position::new(2, 0),
    );
    let before = revision(cx);
    cx.dispatch_action(SetHeading2);
    assert_eq!(revision(cx), before);
    assert_eq!(*reached.borrow(), ["heading 2"]);
    reached.borrow_mut().clear();
    // From the divider into the paragraph below it: the paragraph is
    // touched, and it is the text's.
    let after = editor.read_with(cx, |editor, _| editor.document().blocks().len() - 1);
    select(
        &editor,
        cx,
        Position::new(1, cell.start + 1),
        Position::new(after, 2),
    );
    cx.dispatch_action(SetHeading2);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.document().blocks()[after]
            .kind()
            .clone()),
        BlockKind::heading(2)
    );
    assert_eq!(*reached.borrow(), Vec::<&str>::new());
    editor.update(cx, |editor, cx| {
        editor.edit(
            |state| {
                state.undo();
                state.undo();
            },
            cx,
        );
    });
    cx.run_until_parked();

    // In a table they are the table's, and go no further.
    reached.borrow_mut().clear();
    let cell = cell_of(&editor, cx, 1, 1, 1);
    put_caret(&editor, cx, Position::new(1, cell.start));
    cx.dispatch_action(InsertRowAbove);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.document().blocks()[1].row_count()),
        4
    );
    assert_eq!(caret_cell(&editor, cx), Some((1, Cell::new(1, 1))));
    cx.dispatch_action(WidenColumn);
    assert!(widths(&editor, cx, 1).1);
    cx.dispatch_action(SelectTable);
    editor.read_with(cx, |editor, _| {
        let table = editor.table_at_caret().unwrap();
        assert_eq!(
            table.covered,
            Some(CellRect::spanning(Cell::new(0, 0), Cell::new(3, 2)))
        );
    });
    put_caret(&editor, cx, Position::new(1, cell.start));
    cx.dispatch_action(ParagraphBelowTable);
    assert_eq!(caret(&editor, cx), Position::new(2, 0));
    // Insert Table works anywhere in a document editor.
    cx.dispatch_action(InsertTable);
    assert_eq!(caret_cell(&editor, cx).map(|(block, _)| block), Some(2));
    assert_eq!(*reached.borrow(), Vec::<&str>::new());

    // At a limit the writer is told why nothing happened.
    let first = cell_of(&editor, cx, 1, 0, 0);
    put_caret(&editor, cx, Position::new(1, first.start));
    for _ in 0..30 {
        cx.dispatch_action(WidenColumn);
    }
    assert_eq!(notices.borrow().last(), Some(&TableNotice::CannotWiden));
}

/// Justify, like Turn Into, goes on when the selection touches a table and
/// no block it could justify: whoever holds the editor then says why
/// nothing changed (review R2-F4).
#[gpui::test]
fn justify_in_a_table_travels_on_where_nothing_else_can_be_justified(cx: &mut TestAppContext) {
    setup(cx);
    let reached = Rc::new(RefCell::new(Vec::new()));
    let (host, cx) = cx.add_window_view(|window, cx| {
        let editor = cx.new(|cx| Editor::new(three_columns(), EditorConfig::full(), window, cx));
        editor.read(cx).focus(window);
        Host {
            editor,
            reached: reached.clone(),
        }
    });
    cx.update(|window, _| window.activate_window());
    let editor = host.read_with(cx, |host, _| host.editor.clone());
    cx.run_until_parked();
    let revision =
        |cx: &mut VisualTestContext| editor.read_with(cx, |editor, _| editor.state().revision());
    let select = |editor: &Entity<Editor>, cx: &mut VisualTestContext, a: Position, z: Position| {
        editor.update(cx, |editor, cx| {
            editor.edit(|state| state.set_selection(Selection::new(a, z)), cx);
        });
    };
    let alignment = |editor: &Entity<Editor>, cx: &mut VisualTestContext, block: usize| {
        editor.read_with(cx, |editor, _| {
            editor.document().blocks()[block].alignment()
        })
    };

    // With the caret in a cell: nothing changes and the command goes on.
    let cell = cell_of(&editor, cx, 1, 0, 0);
    put_caret(&editor, cx, Position::new(1, cell.start + 1));
    let before = revision(cx);
    cx.dispatch_action(AlignJustify);
    assert_eq!(revision(cx), before);
    assert_eq!(*reached.borrow(), ["justify"]);
    reached.borrow_mut().clear();

    // A rectangle of cells: the same.
    let last = cell_of(&editor, cx, 1, 2, 2);
    select(
        &editor,
        cx,
        Position::new(1, cell.start),
        Position::new(1, last.start),
    );
    cx.dispatch_action(AlignJustify);
    assert_eq!(revision(cx), before);
    assert_eq!(*reached.borrow(), ["justify"]);
    reached.borrow_mut().clear();

    // From a cell to the start of the paragraph below, which the command
    // does not touch: the same.
    select(
        &editor,
        cx,
        Position::new(1, last.start + 1),
        Position::new(2, 0),
    );
    cx.dispatch_action(AlignJustify);
    assert_eq!(revision(cx), before);
    assert_eq!(*reached.borrow(), ["justify"]);
    reached.borrow_mut().clear();

    // A paragraph and a table under the selection: the paragraph is
    // justified, nothing goes on.
    select(
        &editor,
        cx,
        Position::new(0, 1),
        Position::new(1, last.start + 1),
    );
    cx.dispatch_action(AlignJustify);
    assert_eq!(alignment(&editor, cx, 0), Alignment::Justify);
    assert_eq!(*reached.borrow(), Vec::<&str>::new());

    // Outside a table it is the text's, as it always was.
    put_caret(&editor, cx, Position::new(2, 1));
    cx.dispatch_action(AlignJustify);
    assert_eq!(alignment(&editor, cx, 2), Alignment::Justify);
    assert_eq!(*reached.borrow(), Vec::<&str>::new());
}

#[gpui::test]
fn copy_of_cells_writes_tab_separated_text_and_the_fragment(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(three_columns(), EditorConfig::full(), cx);
    let from = cell_of(&editor, cx, 1, 0, 1);
    let to = cell_of(&editor, cx, 1, 1, 2);
    editor.update(cx, |editor, cx| {
        editor.edit(
            |state| {
                state.set_selection(Selection::new(
                    Position::new(1, from.start + 1),
                    Position::new(1, to.start + 1),
                ))
            },
            cx,
        );
    });
    cx.simulate_keystrokes("cmd-c");
    let item = cx.read_from_clipboard().expect("something was copied");
    assert_eq!(
        item.text().as_deref(),
        Some("Cell 0 1\tCell 0 2\nCell 1 1\tCell 1 2")
    );
    assert!(item.metadata().is_some(), "the fragment travels along");
    // Pasted back into another cell, it fills the grid from there.
    let target = cell_of(&editor, cx, 1, 1, 0);
    put_caret(&editor, cx, Position::new(1, target.start));
    cx.simulate_keystrokes("cmd-v");
    editor.read_with(cx, |editor, _| {
        let block = &editor.document().blocks()[1];
        let text = |row, column| {
            block
                .cell_content(Cell::new(row, column))
                .unwrap()
                .text()
                .to_string()
        };
        assert_eq!(text(1, 0), "Cell 0 1");
        assert_eq!(text(1, 1), "Cell 0 2");
        assert_eq!(text(2, 0), "Cell 1 1");
        assert_eq!(text(2, 1), "Cell 1 2");
        assert_eq!(text(2, 2), "Cell 2 2");
    });
}
