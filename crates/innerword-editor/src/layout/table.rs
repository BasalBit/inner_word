//! Laying out a table (`docs/tables-design.md`, 4.1 and 4.2).
//!
//! A table is one block whose text holds its cells in reading order (see
//! `innerword_core::table`). Its layout is a [`BlockLayout`] like any
//! other: each cell is shaped on its own at its column's width, and its
//! hard lines and visual rows go into the block's `lines` and `rows` in
//! reading order (table row by table row, cell by cell, line by line). So
//! the rows stay sorted by byte offset, which every offset query of the
//! layout assumes, and each row carries its own `y` (its table row's top,
//! the cell's top padding and its index in the cell) and `dx` (its cell's
//! left edge, the padding and its column's alignment).
//!
//! What is vertical in a table is the **band**: the line slot a row stands
//! in across the whole table. Table row `r` has as many bands as its
//! tallest cell has lines; two rows side by side share a band. For every
//! other block band `b` is row `b` and nothing is stored. Placement
//! (`pages::place_table_paged`) moves a table to the next sheet between
//! bands, never inside one, and the [`TableLayout`] keeps the band index:
//! each band's y and the rows standing in it.
//!
//! The vertical structure of a table, from the top of its box: each table
//! row has [`TABLE_PAD_Y`] above its first band and below its last, and
//! the header row has [`TABLE_HEADER_RULE`] more under it (the room of its
//! double rule). There is no padding around the box itself: the grid's
//! outer line is the box's edge.
//!
//! **Unchanged cells are not shaped again.** A layout keeps what each cell
//! was shaped from (its text, its fonts, its inline code, its width and the
//! text size); the next layout of the same block takes over a cell's lines
//! and rows when all of that is the same, so typing in a cell shapes that
//! cell only.

use std::{borrow::Cow, ops::Range, rc::Rc};

use gpui::{Font, Pixels, SharedString, px};
use innerword_core::{Alignment, Block, Table};
use smallvec::SmallVec;

use super::{
    block::{BlockLayout, Line, Measure, Row, Shaper, TableMeasure},
    style::{BlockMetrics, Group, TABLE_HEADER_RULE, TABLE_PAD_X, TABLE_PAD_Y},
};

#[cfg(test)]
thread_local! {
    /// Cells shaped so far (not taken over from an earlier layout).
    pub(crate) static SHAPED_CELLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The height of a table row with `bands` lines: its two paddings, its
/// lines and, for the header row, the room of the rule under it.
pub(crate) fn row_height(bands: u32, line_height: f32, header_row: bool) -> f32 {
    2. * TABLE_PAD_Y + bands as f32 * line_height + if header_row { TABLE_HEADER_RULE } else { 0. }
}

/// The heights of the rows of a table whose rows have `bands` lines each
/// (at least one row of one line).
pub(crate) fn row_heights(bands: &[u32], line_height: f32, header: bool) -> Vec<f32> {
    if bands.is_empty() {
        return vec![row_height(1, line_height, header)];
    }
    bands
        .iter()
        .enumerate()
        .map(|(row, lines)| row_height((*lines).max(1), line_height, header && row == 0))
        .collect()
}

/// The measure of a table whose rows have `bands` lines each.
pub(crate) fn measure(metrics: &BlockMetrics, header: bool, bands: &[u32]) -> Measure {
    let line_height = f32::from(metrics.line_height).max(1.);
    let rows: u32 = bands.iter().map(|bands| (*bands).max(1)).sum();
    let heights = row_heights(bands, line_height, header);
    let extra =
        bands.len().max(1) as f32 * 2. * TABLE_PAD_Y + if header { TABLE_HEADER_RULE } else { 0. };
    Measure {
        rows: rows.max(1),
        line_height,
        pad_top: 0.,
        pad_bottom: 0.,
        space_before: metrics.space_before.into(),
        space_after: metrics.space_after.into(),
        group: Group::None,
        group_gap: 0.,
        keep_with_next: false,
        keep_together: false,
        page_break: false,
        table: Some(TableMeasure {
            extra,
            header,
            first: heights[0],
            second: heights.get(1).copied(),
        }),
    }
}

/// A guess at the measure of a table that was never shaped: one line per
/// table row. Also returns those lines, as the slot keeps them.
pub(crate) fn estimate(block: &Block, metrics: &BlockMetrics) -> (Measure, Rc<[u32]>) {
    let bands = estimated_bands(block).unwrap_or_else(|| Rc::from(vec![1]));
    let header = block.as_table().is_some_and(Table::header);
    (measure(metrics, header, &bands), bands)
}

/// The bands of each row of a table that was never shaped (one each), or
/// `None` for a block that is no table.
pub(crate) fn estimated_bands(block: &Block) -> Option<Rc<[u32]>> {
    block
        .is_table()
        .then(|| Rc::from(vec![1; block.row_count().max(1)]))
}

/// One table row of a laid out table.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TableRow {
    /// Top of the row, from the top of the block's box.
    pub(crate) top: Pixels,
    /// Its height: paddings, lines and the header's rule.
    pub(crate) height: Pixels,
    /// Its bands.
    pub(crate) bands: Range<u32>,
    /// Its cells, indices into [`TableLayout::cells`].
    pub(crate) cells: Range<usize>,
}

/// One band: a line slot across the whole table.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Band {
    /// Top of the band, from the top of the block's box.
    pub(crate) y: Pixels,
    /// The table row it is in.
    pub(crate) row: u32,
    /// The rows standing in it, at most one per column, left to right.
    pub(crate) rows: SmallVec<[u32; 4]>,
}

/// One cell of a laid out table.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CellBox {
    /// The table row and the column.
    pub(crate) row: u32,
    pub(crate) column: u16,
    /// The block's bytes of the cell's text (no separator).
    pub(crate) range: Range<usize>,
    /// Its visual rows, indices into [`BlockLayout::rows`].
    pub(crate) rows: Range<usize>,
    /// Left edge of its text and the width it is wrapped to, from the
    /// column's left edge.
    pub(crate) text_left: Pixels,
    pub(crate) width: Pixels,
}

/// What a cell was shaped from and what that gave, with offsets from the
/// cell's start: what the next layout of the block takes over.
#[derive(Clone, Debug)]
struct ShapedCell {
    text: SharedString,
    runs: Vec<(usize, Font)>,
    code: Vec<Range<usize>>,
    width: Pixels,
    font_size: Pixels,
    lines: Vec<Line>,
    rows: Vec<Row>,
}

/// The part of a table's [`BlockLayout`] that only a table has: its
/// columns, its rows and cells, and the band index.
#[derive(Debug)]
pub(crate) struct TableLayout {
    /// The left edge of every column and, last, the table's right edge,
    /// from the column's left edge.
    pub(crate) edges: Vec<Pixels>,
    pub(crate) rows: Vec<TableRow>,
    /// Every cell, in reading order.
    pub(crate) cells: Vec<CellBox>,
    /// The band index.
    pub(crate) bands: Vec<Band>,
    /// Per visual row of the block: its band and its cell.
    pub(crate) row_band: Vec<u32>,
    pub(crate) row_cell: Vec<u32>,
    /// The first table row is the header row.
    pub(crate) header: bool,
    /// What each cell was shaped from, in reading order.
    shaped: Vec<ShapedCell>,
}

impl TableLayout {
    /// The bands of each table row: what the layout's slot keeps for
    /// placement.
    pub(crate) fn row_bands(&self) -> Rc<[u32]> {
        self.rows
            .iter()
            .map(|row| row.bands.end - row.bands.start)
            .collect()
    }

    /// How far the table row of `band` reaches below the band's bottom
    /// when `band` is the row's last one: its bottom padding, and for the
    /// header row the room of its rule. What a sheet's part of the table
    /// ends with.
    pub(crate) fn below_band(&self, band: usize) -> Pixels {
        let row = self.bands.get(band).map_or(0, |band| band.row as usize);
        if self.header && row == 0 {
            px(TABLE_PAD_Y + TABLE_HEADER_RULE)
        } else {
            px(TABLE_PAD_Y)
        }
    }

    /// The rows of the header row, in reading order (`0..0` without one).
    pub(crate) fn header_rows(&self) -> Range<usize> {
        match self.rows.first() {
            Some(row) if self.header && self.rows.len() > 1 => {
                let first = self
                    .cells
                    .get(row.cells.start)
                    .map_or(0, |cell| cell.rows.start);
                let last = row
                    .cells
                    .end
                    .checked_sub(1)
                    .and_then(|cell| self.cells.get(cell))
                    .map_or(first, |cell| cell.rows.end);
                first..last
            }
            _ => 0..0,
        }
    }

    /// The height of the header row (0 without one).
    pub(crate) fn header_height(&self) -> Pixels {
        match self.rows.first() {
            Some(row) if self.header => row.height,
            _ => px(0.),
        }
    }

    /// The cell whose column holds column-local `x` in table row `row`.
    pub(crate) fn cell_at_x(&self, row: usize, x: Pixels) -> Option<&CellBox> {
        let row = self.rows.get(row)?;
        let cells = &self.cells[row.cells.clone()];
        let at = cells
            .iter()
            .position(|cell| x < self.edges[usize::from(cell.column) + 1])
            .unwrap_or(cells.len().checked_sub(1)?);
        cells.get(at)
    }
}

/// The font runs of `runs` (ends from the block's start) inside `range`,
/// with ends from the range's start.
fn runs_in(runs: &[(usize, Font)], range: &Range<usize>) -> Vec<(usize, Font)> {
    let first = runs.partition_point(|(end, _)| *end <= range.start);
    let mut out = Vec::new();
    for (end, font) in &runs[first..] {
        let end = (*end).min(range.end);
        out.push((end - range.start, font.clone()));
        if end >= range.end {
            break;
        }
    }
    out
}

/// The stretches of inline code inside `range`, from the range's start.
fn code_in(code: &[Range<usize>], range: &Range<usize>) -> Vec<Range<usize>> {
    let first = code.partition_point(|code| code.end <= range.start);
    code[first..]
        .iter()
        .take_while(|code| code.start < range.end)
        .map(|code| {
            code.start.max(range.start) - range.start..code.end.min(range.end) - range.start
        })
        .collect()
}

/// Where the columns' edges are in a table `column_width` wide, for the
/// widths (thousandths) in force: the last edge is exactly the width, so
/// the columns sum to the table's width.
pub(crate) fn column_edges(widths: &[u16], column_width: Pixels) -> Vec<Pixels> {
    let mut edges = Vec::with_capacity(widths.len() + 1);
    edges.push(px(0.));
    let mut sum = 0u32;
    for (ix, width) in widths.iter().enumerate() {
        sum += u32::from(*width);
        edges.push(if ix + 1 == widths.len() {
            column_width
        } else {
            column_width * (sum as f32 / 1000.)
        });
    }
    edges
}

/// Lays out `block`, a table, into `layout` (which has its metrics and is
/// otherwise empty): every cell shaped at its column's width with
/// `shaper` (over the block's whole text), or taken over from `previous`.
/// `widths` are the column widths to lay it out at instead of its own
/// (the preview of a drag, 4.11).
#[allow(clippy::too_many_arguments)]
pub(super) fn shape_table(
    layout: &mut BlockLayout,
    block: &Block,
    table: &Table,
    widths: Option<&[u16]>,
    shaper: Shaper,
    column_width: Pixels,
    metrics: &BlockMetrics,
    previous: Option<&TableLayout>,
) {
    let own = table.widths();
    let widths: Cow<[u16]> = match widths {
        Some(widths) if widths.len() == own.len() => Cow::Borrowed(widths),
        _ => own,
    };
    let columns = widths.len().max(1);
    let edges = column_edges(&widths, column_width);
    let line_height = metrics.line_height;
    let text = block.text();

    let mut cells: Vec<CellBox> = Vec::new();
    let mut shaped: Vec<ShapedCell> = Vec::new();
    for (cell, range) in block.cells() {
        let column = cell.column.min(columns - 1);
        let text_left = edges[column] + px(TABLE_PAD_X);
        let width = (edges[column + 1] - edges[column] - px(2. * TABLE_PAD_X)).max(px(1.));
        let runs = runs_in(shaper.runs, &range);
        let code = code_in(shaper.code, &range);
        let index = shaped.len();
        let kept = previous
            .and_then(|previous| previous.shaped.get(index))
            .filter(|old| {
                old.width == width
                    && old.font_size == shaper.font_size
                    && old.text.as_ref() == &text[range.clone()]
                    && old.runs == runs
                    && old.code == code
            })
            .cloned();
        let cell_shape = match kept {
            Some(kept) => kept,
            None => {
                #[cfg(test)]
                SHAPED_CELLS.with(|count| count.set(count.get() + 1));
                let fresh = Shaper {
                    text_width: width,
                    ..shaper
                }
                .shape(range.clone());
                let start = range.start;
                ShapedCell {
                    text: text[range.clone()].to_string().into(),
                    runs,
                    code,
                    width,
                    font_size: shaper.font_size,
                    lines: fresh
                        .lines
                        .into_iter()
                        .map(|line| Line {
                            start: line.start - start,
                            ..line
                        })
                        .collect(),
                    rows: fresh
                        .rows
                        .into_iter()
                        .map(|mut row| {
                            row.range = row.range.start - start..row.range.end - start;
                            row
                        })
                        .collect(),
                }
            }
        };
        // Into the block's lines and rows, at the cell's place.
        let start = range.start;
        let line_base = layout.lines.len();
        layout
            .lines
            .extend(cell_shape.lines.iter().map(|line| Line {
                start: line.start + start,
                ..line.clone()
            }));
        let row_base = layout.rows.len();
        layout.rows.extend(cell_shape.rows.iter().map(|row| {
            let mut row = row.clone();
            row.range = row.range.start + start..row.range.end + start;
            row.line += line_base;
            row.y = px(0.);
            row.dx = px(0.);
            row.justify = None;
            row
        }));
        if layout.rows.len() == row_base {
            // (Shaping failed: an empty row keeps "a cell has a row".)
            layout.rows.push(Row::empty(start));
        }
        cells.push(CellBox {
            row: cell.row as u32,
            column: column as u16,
            range,
            rows: row_base..layout.rows.len(),
            text_left,
            width,
        });
        shaped.push(cell_shape);
    }

    // Rows, bands and where every visual row stands.
    let header = table.header();
    let mut rows: Vec<TableRow> = Vec::new();
    let mut bands: Vec<Band> = Vec::new();
    let mut row_band = vec![0u32; layout.rows.len()];
    let mut row_cell = vec![0u32; layout.rows.len()];
    let mut top = px(0.);
    let mut at = 0;
    while at < cells.len() {
        let table_row = cells[at].row;
        let end = at
            + cells[at..]
                .iter()
                .take_while(|cell| cell.row == table_row)
                .count();
        let lines = cells[at..end]
            .iter()
            .map(|cell| cell.rows.len())
            .max()
            .unwrap_or(1)
            .max(1) as u32;
        let first_band = bands.len() as u32;
        let header_row = header && rows.is_empty();
        let index = rows.len() as u32;
        for line in 0..lines {
            bands.push(Band {
                y: top + px(TABLE_PAD_Y) + line_height * line as f32,
                row: index,
                rows: SmallVec::new(),
            });
        }
        for (cell_ix, cell) in cells.iter().enumerate().take(end).skip(at) {
            let align = table.align(usize::from(cell.column));
            for (line, row_ix) in cell.rows.clone().enumerate() {
                let band = first_band as usize + line;
                layout.rows[row_ix].y = top + px(TABLE_PAD_Y) + line_height * line as f32;
                let visible = layout.visible_width(row_ix);
                let slack = cell.width - visible;
                let shift = match align {
                    Alignment::Center => slack / 2.,
                    Alignment::Right => slack,
                    Alignment::Left | Alignment::Justify => px(0.),
                };
                layout.rows[row_ix].dx = cell.text_left + shift.max(px(0.));
                row_band[row_ix] = band as u32;
                row_cell[row_ix] = cell_ix as u32;
                bands[band].rows.push(row_ix as u32);
            }
        }
        let height = px(row_height(lines, f32::from(line_height), header_row));
        rows.push(TableRow {
            top,
            height,
            bands: first_band..first_band + lines,
            cells: at..end,
        });
        top += height;
        at = end;
    }
    let row_lines: Vec<u32> = rows
        .iter()
        .map(|row| row.bands.end - row.bands.start)
        .collect();
    layout.measure = measure(metrics, header, &row_lines);
    layout.table = Some(Box::new(TableLayout {
        edges,
        rows,
        cells,
        bands,
        row_band,
        row_cell,
        header,
        shaped,
    }));
}
