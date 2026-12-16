//! Tables in the editing engine (section 3 of docs/tables-design.md): what a
//! selection covers of a table, the commands that change a table's shape,
//! its widths and its columns' alignment, moving between cells and rows,
//! and making a table.
//!
//! **What "inside" is** (3.4). A position in a table block is in a cell,
//! and a caret there types into that cell. For a *range* whose other end
//! lies outside the table, the table's very first position is *before* it
//! and its very last *after* it; in an empty one-cell table (one position)
//! a range's start there is after the table and its end before it, so a
//! range that only touches it never covers it. [`table_end`] is that rule,
//! and [`covered_rect`] what follows from it; the deletion
//! (`delete_range_impl`), the selected ranges, the selected text and the
//! cells drawn selected ([`EditorState::covered_cells`]) all read them, so
//! they always agree.

use std::ops::Range;

use crate::block::{Alignment, Block, BlockKind};
use crate::document::Document;
use crate::fragment::Fragment;
use crate::history::EditKind;
use crate::position::{Position, Selection};
use crate::table::{
    COLUMN_WIDTH_STEP, Cell, CellRect, MAX_COLUMNS, MAX_ROWS, MIN_COLUMN_WIDTH, NEW_TABLE_COLUMNS,
    NEW_TABLE_ROWS,
};

use super::EditorState;

/// Where one end of a range lies in a table block whose other end lies
/// outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TableEnd {
    /// Before the table: nothing of it is covered on this side.
    Before,
    /// In this cell.
    Inside(Cell),
    /// After the table.
    After,
}

/// Where the end of a range at `offset` of the table `b` lies, the range's
/// other end being outside the table; `is_start` says which end it is.
/// Offset 0 is before the table and its length after it; in an empty
/// one-cell table (where the two are one) a start is after it and an end
/// before it.
pub(crate) fn table_end(b: &Block, offset: usize, is_start: bool) -> TableEnd {
    let len = b.len();
    if offset == 0 && len == 0 {
        return if is_start {
            TableEnd::After
        } else {
            TableEnd::Before
        };
    }
    if offset == 0 {
        return TableEnd::Before;
    }
    if offset >= len {
        return TableEnd::After;
    }
    TableEnd::Inside(b.cell_at(offset).map_or(Cell::new(0, 0), |(c, _)| c))
}

/// What the range `s..e` (clamped, ordered) covers of the table at block
/// `i` as cells: the rectangle between two cells when both ends are in it
/// (each cell whole), the rows from an end inside it to its edge when the
/// other end is outside, every cell when it lies between the ends or an
/// end is before (as the start) or after (as the end) it. `None` when `i`
/// is no table, lies outside the range, or the range covers nothing of it
/// as cells (it ends before it, starts after it, or lies in one cell).
pub(crate) fn covered_rect(doc: &Document, s: Position, e: Position, i: usize) -> Option<CellRect> {
    let b = doc.blocks.get(i)?;
    if !b.kind.is_table() || i < s.block || i > e.block {
        return None;
    }
    let rows = b.row_count();
    let columns = b.column_count();
    let whole = CellRect {
        rows: 0..rows,
        columns: 0..columns,
    };
    if s.block == e.block {
        let (a, _) = b.cell_at(s.offset)?;
        let (z, _) = b.cell_at(e.offset)?;
        return (a != z).then(|| CellRect::spanning(a, z));
    }
    if i == s.block {
        return match table_end(b, s.offset, true) {
            TableEnd::Before => Some(whole),
            TableEnd::After => None,
            TableEnd::Inside(c) => Some(CellRect {
                rows: c.row..rows,
                columns: 0..columns,
            }),
        };
    }
    if i == e.block {
        return match table_end(b, e.offset, false) {
            TableEnd::Before => None,
            TableEnd::After => Some(whole),
            TableEnd::Inside(c) => Some(CellRect {
                rows: 0..c.row + 1,
                columns: 0..columns,
            }),
        };
    }
    Some(whole)
}

/// The byte ranges of the cells of `rect` in the table `b`, in reading
/// order, empty cells left out.
pub(crate) fn rect_pieces(b: &Block, rect: &CellRect) -> Vec<Range<usize>> {
    b.cells()
        .filter(|(c, r)| rect.contains(*c) && !r.is_empty())
        .map(|(_, r)| r)
        .collect()
}

/// The parts of block `i` the range `s..e` (clamped, ordered) covers, as
/// byte ranges in reading order: in a table the covered cells whole
/// ([`covered_rect`]) or, with both ends in one cell, the text between
/// them; in any other block the range's part of its text. Never a
/// separator, never an empty range.
pub(crate) fn covered_pieces(
    doc: &Document,
    s: Position,
    e: Position,
    i: usize,
) -> Vec<Range<usize>> {
    let b = &doc.blocks[i];
    let from = if i == s.block { s.offset } else { 0 };
    let to = if i == e.block { e.offset } else { b.len() };
    if b.kind.is_table() {
        if let Some(rect) = covered_rect(doc, s, e, i) {
            return rect_pieces(b, &rect);
        }
        if s.block == e.block {
            return b.cell_pieces(from..to);
        }
        return Vec::new();
    }
    if from < to {
        std::iter::once(from..to).collect()
    } else {
        Vec::new()
    }
}

/// The new widths after the columns `cols` grew (`grow`) or shrank by
/// [`COLUMN_WIDTH_STEP`] each: taken from or given to the other columns in
/// proportion to what they have above [`MIN_COLUMN_WIDTH`] (equal shares
/// when none has anything above it). `None` at the limit: nothing to take,
/// or every covered column at the minimum, or no other column.
fn stepped_widths(widths: &[u16], cols: Range<usize>, grow: bool) -> Option<Vec<u16>> {
    let n = widths.len();
    let cols = cols.start.min(n)..cols.end.min(n);
    if cols.is_empty() || cols.len() == n {
        return None;
    }
    let others: Vec<usize> = (0..n).filter(|i| !cols.contains(i)).collect();
    let above = |w: u16| u32::from(w - MIN_COLUMN_WIDTH.min(w));
    let mut out: Vec<u32> = widths.iter().map(|w| u32::from(*w)).collect();
    let step = u32::from(COLUMN_WIDTH_STEP);
    if grow {
        let room: u32 = others.iter().map(|&i| above(widths[i])).sum();
        let want = step * cols.len() as u32;
        let gain = want.min(room);
        if gain == 0 {
            return None;
        }
        // The gain, shared among the covered columns (the first ones take
        // the remainder), and taken from the others by what they have
        // above the minimum.
        let per = gain / cols.len() as u32;
        let mut rest = gain - per * cols.len() as u32;
        for i in cols.clone() {
            let extra = u32::from(rest > 0);
            rest -= extra;
            out[i] += per + extra;
        }
        let weights: Vec<u32> = others.iter().map(|&i| above(widths[i])).collect();
        for (k, take) in share(gain, &weights).into_iter().enumerate() {
            out[others[k]] -= take;
        }
    } else {
        let mut freed = 0u32;
        for i in cols.clone() {
            let give = step.min(above(widths[i]));
            out[i] -= give;
            freed += give;
        }
        if freed == 0 {
            return None;
        }
        let mut weights: Vec<u32> = others.iter().map(|&i| above(widths[i])).collect();
        if weights.iter().all(|w| *w == 0) {
            weights = vec![1; others.len()];
        }
        for (k, add) in share(freed, &weights).into_iter().enumerate() {
            out[others[k]] += add;
        }
    }
    Some(out.into_iter().map(|w| w as u16).collect())
}

/// `total` split in proportion to `weights`, in whole parts that sum to
/// `total` (the largest remainders take the rest, one each; all zero when
/// every weight is). A part is never more than its weight when the weights
/// sum to at least `total`.
fn share(total: u32, weights: &[u32]) -> Vec<u32> {
    let sum: u64 = weights.iter().map(|w| u64::from(*w)).sum();
    if sum == 0 {
        return vec![0; weights.len()];
    }
    let mut parts: Vec<u32> = Vec::with_capacity(weights.len());
    let mut rems: Vec<(u64, usize)> = Vec::with_capacity(weights.len());
    for (i, w) in weights.iter().enumerate() {
        let exact = u64::from(total) * u64::from(*w);
        parts.push((exact / sum) as u32);
        rems.push((exact % sum, i));
    }
    let mut left = total - parts.iter().sum::<u32>();
    rems.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, i) in rems {
        if left == 0 {
            break;
        }
        if weights[i] > 0 {
            parts[i] += 1;
            left -= 1;
        }
    }
    parts
}

impl EditorState {
    // ----- what the selection covers -------------------------------------------------

    /// The table the caret is in and the caret's cell: the selection's head
    /// is in a table block. What the table commands ask before they act.
    pub fn table_at_caret(&self) -> Option<(usize, Cell)> {
        let h = self.selection.head;
        let b = &self.doc.blocks[h.block];
        b.kind.is_table().then_some(())?;
        b.cell_at(h.offset).map(|(c, _)| (h.block, c))
    }

    /// The cells the selection covers as cells, with the index of their
    /// table: with both ends in one table, in two different cells, the
    /// rectangle between them (each cell whole); with one end inside a
    /// table and the other outside it, the whole rows from the inside end
    /// to the table's edge on the side of the outside end (the start's
    /// table when both ends are in tables). `None` for a caret, for a
    /// selection inside one cell and for one with no end inside a table.
    /// What the editor draws as selected cells and what the commands act
    /// on (3.5).
    pub fn covered_cells(&self) -> Option<(usize, CellRect)> {
        let r = self.selection.range();
        if r.is_empty() {
            return None;
        }
        let (s, e) = (r.start, r.end);
        if s.block == e.block {
            return covered_rect(&self.doc, s, e, s.block).map(|rect| (s.block, rect));
        }
        for (i, offset, is_start) in [(s.block, s.offset, true), (e.block, e.offset, false)] {
            let b = &self.doc.blocks[i];
            if b.kind.is_table()
                && matches!(table_end(b, offset, is_start), TableEnd::Inside(_))
                && let Some(rect) = covered_rect(&self.doc, s, e, i)
            {
                return Some((i, rect));
            }
        }
        None
    }

    /// Every table the selection covers cells of, with what it covers, in
    /// order: the rectangle or the rows of [`EditorState::covered_cells`]
    /// and every table it covers whole (between its ends, or from before
    /// it or to after it).
    pub fn covered_tables(&self) -> Vec<(usize, CellRect)> {
        let r = self.selection.range();
        if r.is_empty() {
            return Vec::new();
        }
        (r.start.block..=r.end.block)
            .filter_map(|i| covered_rect(&self.doc, r.start, r.end, i).map(|rect| (i, rect)))
            .collect()
    }

    /// The table the table commands act on and the cells they act on:
    /// with the head in a table, the rectangle between the anchor's cell
    /// and the head's when both are in it (one cell for a caret), the rows
    /// the selection covers there when the anchor is outside it.
    pub fn table_target(&self) -> Option<(usize, CellRect)> {
        let (i, head) = self.table_at_caret()?;
        let a = self.selection.anchor;
        if a.block == i {
            let anchor = self.doc.blocks[i]
                .cell_at(a.offset)
                .map_or(head, |(c, _)| c);
            return Some((i, CellRect::spanning(anchor, head)));
        }
        let r = self.selection.range();
        Some(
            covered_rect(&self.doc, r.start, r.end, i)
                .map_or_else(|| (i, CellRect::spanning(head, head)), |rect| (i, rect)),
        )
    }

    /// Whether either end of the selection is in a table block.
    pub(crate) fn selection_ends_in_a_table(&self) -> bool {
        let r = self.selection.range();
        self.doc.blocks[r.start.block].kind.is_table()
            || self.doc.blocks[r.end.block].kind.is_table()
    }

    /// Where typed text goes once the selection is deleted, when that is
    /// in a table: the first covered cell of a rectangle, the first cell of
    /// the first covered row when the selection starts inside a table.
    pub(crate) fn first_covered_cell(&self) -> Option<Position> {
        let r = self.selection.range();
        let s = r.start;
        let b = &self.doc.blocks[s.block];
        if !b.kind.is_table() || r.is_empty() {
            return None;
        }
        let cell = if s.block == r.end.block {
            let rect = covered_rect(&self.doc, s, r.end, s.block)?;
            Cell::new(rect.rows.start, rect.columns.start)
        } else {
            match table_end(b, s.offset, true) {
                TableEnd::Inside(c) => Cell::new(c.row, 0),
                _ => return None,
            }
        };
        b.cell_range(cell).map(|r| Position::new(s.block, r.start))
    }

    // ----- moving between cells --------------------------------------------------------

    /// The caret goes to the end of the next cell's text (`tab` in a
    /// table): the next in its row, else the first of the next row. In the
    /// last cell a new row is added and the caret goes into its first cell
    /// (one undo step); in a table that has [`MAX_ROWS`] rows nothing
    /// happens. Returns whether anything happened (the caret moved or a row
    /// was added); `false` outside a table too.
    pub fn next_cell(&mut self) -> bool {
        let Some((i, cell)) = self.table_at_caret() else {
            return false;
        };
        let b = &self.doc.blocks[i];
        let (rows, columns) = (b.row_count(), b.column_count());
        let next = if cell.column + 1 < columns {
            Cell::new(cell.row, cell.column + 1)
        } else if cell.row + 1 < rows {
            Cell::new(cell.row + 1, 0)
        } else {
            if rows >= MAX_ROWS {
                return false;
            }
            return self.edit(EditKind::Other, |ed| {
                ed.update_block(i, |b| {
                    b.insert_rows(rows, 1);
                });
                let at = ed.doc.blocks[i].offset_in_cell(Cell::new(rows, 0), 0);
                ed.caret_to(Position::new(i, at.unwrap_or(0)));
            });
        };
        let end = b.cell_range(next).map_or(0, |r| r.end);
        self.set_caret(Position::new(i, end));
        true
    }

    /// The caret goes to the end of the previous cell's text (`shift-tab`
    /// in a table): the one before in its row, else the last of the row
    /// above. In the first cell nothing happens. Returns whether the caret
    /// moved; `false` outside a table too.
    pub fn previous_cell(&mut self) -> bool {
        let Some((i, cell)) = self.table_at_caret() else {
            return false;
        };
        let b = &self.doc.blocks[i];
        let prev = if cell.column > 0 {
            Cell::new(cell.row, cell.column - 1)
        } else if cell.row > 0 {
            Cell::new(cell.row - 1, b.column_count() - 1)
        } else {
            return false;
        };
        let end = b.cell_range(prev).map_or(0, |r| r.end);
        self.set_caret(Position::new(i, end));
        true
    }

    /// Whether `tab` and `shift-tab` move between cells: both ends of the
    /// selection are in one table.
    pub(crate) fn moves_between_cells(&self) -> bool {
        let s = self.selection;
        s.anchor.block == s.head.block && self.doc.blocks[s.head.block].kind.is_table()
    }

    // ----- moving rows ----------------------------------------------------------------

    /// The rows `alt-up` and `alt-down` move: with both ends of the
    /// selection in one table, the rows they cover, unless that is every
    /// row (then the table moves as a block).
    fn rows_to_move(&self) -> Option<(usize, Range<usize>)> {
        if !self.moves_between_cells() {
            return None;
        }
        let (i, rect) = self.table_target()?;
        (rect.rows.len() < self.doc.blocks[i].row_count()).then_some((i, rect.rows))
    }

    /// Moves the covered rows one row up (`up`) or down; the selection goes
    /// with them. `None` when the selection is not over some rows of one
    /// table; `Some(false)` when they cannot move further.
    pub(crate) fn move_rows_by_one(&mut self, up: bool) -> Option<bool> {
        let (i, rows) = self.rows_to_move()?;
        let count = self.doc.blocks[i].row_count();
        if (up && rows.start == 0) || (!up && rows.end >= count) {
            return Some(false);
        }
        let to = if up { rows.start - 1 } else { rows.start + 1 };
        let b = &self.doc.blocks[i];
        let place = |p: Position| {
            let (cell, r) = b.cell_at(p.offset).unwrap_or((Cell::new(0, 0), 0..0));
            (cell, p.offset - r.start)
        };
        let (a, h) = (place(self.selection.anchor), place(self.selection.head));
        Some(self.edit(EditKind::Other, |ed| {
            ed.update_block(i, |b| {
                b.move_rows(rows.clone(), to);
            });
            let shift = |(cell, inside): (Cell, usize)| {
                let row = if up { cell.row - 1 } else { cell.row + 1 };
                let at = ed.doc.blocks[i].offset_in_cell(Cell::new(row, cell.column), inside);
                Position::new(i, at.unwrap_or(0))
            };
            let sel = Selection::new(shift(a), shift(h));
            ed.set_sel(sel);
        }))
    }

    // ----- making a table ----------------------------------------------------------------

    /// Inserts a table of [`NEW_TABLE_ROWS`] rows (a header row and two)
    /// and [`NEW_TABLE_COLUMNS`] columns, equal widths, the header row on
    /// (see [`EditorState::insert_table_sized`]).
    pub fn insert_table(&mut self) -> bool {
        self.insert_table_sized(NEW_TABLE_ROWS, NEW_TABLE_COLUMNS, true)
    }

    /// Inserts an empty table of `rows` and `columns` (clamped to the
    /// limits) where an insertion goes: an empty paragraph at the caret
    /// becomes the table (keeping nothing of it but its place), otherwise
    /// the table goes after the caret's block (below a table the caret is
    /// in: tables do not nest). When the table is then the last block an
    /// empty paragraph follows it in the same step. The caret goes into the
    /// first cell. One undo step.
    pub fn insert_table_sized(&mut self, rows: usize, columns: usize, header: bool) -> bool {
        let table = Block::table(rows, columns, header);
        let i = self.selection.head.block;
        self.edit(EditKind::Other, |ed| {
            let b = &ed.doc.blocks[i];
            let at = if b.kind == BlockKind::Paragraph && b.is_empty() {
                ed.splice(i, 1, vec![table]);
                i
            } else {
                ed.splice(i + 1, 0, vec![table]);
                i + 1
            };
            if at + 1 == ed.doc.blocks.len() {
                ed.splice(at + 1, 0, vec![Block::new(BlockKind::Paragraph)]);
            }
            ed.caret_to(Position::new(at, 0));
            ed.pending = None;
        })
    }

    /// An empty paragraph straight above the table the caret is in, the
    /// caret in it. One undo step; `false` outside a table.
    pub fn paragraph_above_table(&mut self) -> bool {
        let Some((i, _)) = self.table_at_caret() else {
            return false;
        };
        self.edit(EditKind::Other, |ed| {
            ed.splice(i, 0, vec![Block::new(BlockKind::Paragraph)]);
            ed.caret_to(Position::new(i, 0));
        })
    }

    /// An empty paragraph straight below the table the caret is in, the
    /// caret in it (also what "Page Break" does in a table: a page break
    /// cannot stand in one). One undo step; `false` outside a table.
    pub fn paragraph_below_table(&mut self) -> bool {
        let Some((i, _)) = self.table_at_caret() else {
            return false;
        };
        self.edit(EditKind::Other, |ed| {
            ed.splice(i + 1, 0, vec![Block::new(BlockKind::Paragraph)]);
            ed.caret_to(Position::new(i + 1, 0));
        })
    }

    // ----- the shape commands ------------------------------------------------------------

    /// Inserts as many empty rows above the covered rows as the selection
    /// covers rows (one for a caret); the caret goes into the first new
    /// row, in its column. Nothing when that would pass [`MAX_ROWS`]. One
    /// undo step; `false` when nothing changed or outside a table.
    pub fn insert_rows_above(&mut self) -> bool {
        self.insert_rows_beside(true)
    }

    /// Inserts rows below the covered rows (see
    /// [`EditorState::insert_rows_above`]).
    pub fn insert_rows_below(&mut self) -> bool {
        self.insert_rows_beside(false)
    }

    fn insert_rows_beside(&mut self, above: bool) -> bool {
        let Some((i, rect)) = self.table_target() else {
            return false;
        };
        let column = self.table_at_caret().map_or(0, |(_, c)| c.column);
        let count = rect.rows.len();
        if self.doc.blocks[i].row_count() + count > MAX_ROWS {
            return false;
        }
        let at = if above {
            rect.rows.start
        } else {
            rect.rows.end
        };
        self.edit(EditKind::Other, |ed| {
            ed.update_block(i, |b| {
                b.insert_rows(at, count);
            });
            let o = ed.doc.blocks[i].offset_in_cell(Cell::new(at, column), 0);
            ed.caret_to(Position::new(i, o.unwrap_or(0)));
        })
    }

    /// Inserts as many empty columns left of the covered columns as the
    /// selection covers columns (one for a caret): each takes an equal
    /// share of the width and the others give way in proportion (when the
    /// widths are set). The caret goes into the first new column, in its
    /// row. Nothing when that would pass [`MAX_COLUMNS`]. One undo step.
    pub fn insert_columns_left(&mut self) -> bool {
        self.insert_columns_beside(true)
    }

    /// Inserts columns right of the covered columns (see
    /// [`EditorState::insert_columns_left`]).
    pub fn insert_columns_right(&mut self) -> bool {
        self.insert_columns_beside(false)
    }

    fn insert_columns_beside(&mut self, left: bool) -> bool {
        let Some((i, rect)) = self.table_target() else {
            return false;
        };
        let row = self.table_at_caret().map_or(0, |(_, c)| c.row);
        let count = rect.columns.len();
        if self.doc.blocks[i].column_count() + count > MAX_COLUMNS {
            return false;
        }
        let at = if left {
            rect.columns.start
        } else {
            rect.columns.end
        };
        self.edit(EditKind::Other, |ed| {
            ed.update_block(i, |b| {
                b.insert_columns(at, count);
            });
            let o = ed.doc.blocks[i].offset_in_cell(Cell::new(row, at), 0);
            ed.caret_to(Position::new(i, o.unwrap_or(0)));
        })
    }

    /// Deletes the covered rows; deleting every row deletes the table (the
    /// same step). The caret goes to the start of the cell of its column in
    /// the row that took their place (the last row when they were last).
    pub fn delete_rows(&mut self) -> bool {
        let Some((i, rect)) = self.table_target() else {
            return false;
        };
        if rect.rows.len() >= self.doc.blocks[i].row_count() {
            return self.delete_table();
        }
        let column = self.table_at_caret().map_or(0, |(_, c)| c.column);
        self.edit(EditKind::Other, |ed| {
            ed.update_block(i, |b| {
                b.remove_rows(rect.rows.clone());
            });
            let b = &ed.doc.blocks[i];
            let row = rect.rows.start.min(b.row_count() - 1);
            let o = b.offset_in_cell(Cell::new(row, column), 0);
            ed.caret_to(Position::new(i, o.unwrap_or(0)));
        })
    }

    /// Deletes the covered columns (their share of set widths goes to the
    /// others in proportion); deleting every column deletes the table. The
    /// caret goes to the start of the cell of its row in the column that
    /// took their place (the last column when they were last).
    pub fn delete_columns(&mut self) -> bool {
        let Some((i, rect)) = self.table_target() else {
            return false;
        };
        if rect.columns.len() >= self.doc.blocks[i].column_count() {
            return self.delete_table();
        }
        let row = self.table_at_caret().map_or(0, |(_, c)| c.row);
        self.edit(EditKind::Other, |ed| {
            ed.update_block(i, |b| {
                b.remove_columns(rect.columns.clone());
            });
            let b = &ed.doc.blocks[i];
            let column = rect.columns.start.min(b.column_count() - 1);
            let o = b.offset_in_cell(Cell::new(row, column), 0);
            ed.caret_to(Position::new(i, o.unwrap_or(0)));
        })
    }

    /// Removes the table the caret is in. The caret goes to the start of
    /// the block after it, or the end of the block before; a document left
    /// empty gets an empty paragraph. One undo step.
    pub fn delete_table(&mut self) -> bool {
        let Some((i, _)) = self.table_at_caret() else {
            return false;
        };
        self.edit(EditKind::Other, |ed| {
            let p = ed.remove_whole(i, i);
            ed.caret_to(p);
        })
    }

    /// Turns the header row of the caret's table on or off. One undo step.
    pub fn toggle_header_row(&mut self) -> bool {
        let Some((i, _)) = self.table_at_caret() else {
            return false;
        };
        let on = self.doc.blocks[i].as_table().is_some_and(|t| t.header());
        self.edit(EditKind::Other, |ed| {
            ed.update_block(i, |b| {
                b.set_header(!on);
            });
        })
    }

    /// Sets the column widths of the table at block `index` (`None`: equal
    /// shares again), rescaled to be valid (one per column, each at least
    /// [`MIN_COLUMN_WIDTH`], summing to 1000), without moving the
    /// selection: what the release of a dragged column border stores. One
    /// undo step; `false` when that block is no table or nothing changed.
    pub fn set_column_widths(&mut self, index: usize, widths: Option<&[u16]>) -> bool {
        if !self.doc.blocks.get(index).is_some_and(Block::is_table) {
            return false;
        }
        self.edit(EditKind::Other, |ed| {
            ed.update_block(index, |b| {
                b.set_column_widths(widths);
            });
        })
    }

    /// Widens the caret's column, or each covered column, by
    /// [`COLUMN_WIDTH_STEP`], taken from the other columns in proportion to
    /// what they have above [`MIN_COLUMN_WIDTH`]. A table without widths
    /// set starts from its equal shares and has them set afterwards.
    /// `false` at the limit (nothing left to take) and outside a table.
    pub fn widen_column(&mut self) -> bool {
        self.step_column_width(true)
    }

    /// Narrows the caret's column, or each covered column, by
    /// [`COLUMN_WIDTH_STEP`] (not below [`MIN_COLUMN_WIDTH`]), given to the
    /// other columns in proportion to what they have above the minimum.
    /// `false` at the limit and outside a table.
    pub fn narrow_column(&mut self) -> bool {
        self.step_column_width(false)
    }

    fn step_column_width(&mut self, grow: bool) -> bool {
        let Some((i, rect)) = self.table_target() else {
            return false;
        };
        let Some(table) = self.doc.blocks[i].as_table() else {
            return false;
        };
        let Some(widths) = stepped_widths(&table.widths(), rect.columns, grow) else {
            return false;
        };
        self.set_column_widths(i, Some(&widths))
    }

    /// Every column of the caret's table an equal share again: the widths
    /// that were set are removed, as a new table has none. `false` when
    /// none were set and outside a table.
    pub fn equal_column_widths(&mut self) -> bool {
        let Some((i, _)) = self.table_at_caret() else {
            return false;
        };
        self.set_column_widths(i, None)
    }

    /// Selects every cell of the caret's table (the rectangle of all of
    /// them). `false` outside a table.
    pub fn select_table(&mut self) -> bool {
        let Some((i, _)) = self.table_at_caret() else {
            return false;
        };
        let len = self.doc.blocks[i].len();
        self.set_selection(Selection::new(Position::new(i, 0), Position::new(i, len)));
        true
    }

    /// The columns of each table the selection touches that an alignment
    /// command aligns: the covered columns, or the caret's column.
    pub(crate) fn aligned_columns(&self) -> Vec<(usize, Range<usize>)> {
        let r = self.selection.range();
        let mut out = Vec::new();
        for i in self.touched_blocks() {
            let b = &self.doc.blocks[i];
            if !b.kind.is_table() {
                continue;
            }
            if let Some(rect) = covered_rect(&self.doc, r.start, r.end, i) {
                out.push((i, rect.columns));
            } else if r.start.block == i
                && r.end.block == i
                && let Some((c, _)) = b.cell_at(r.start.offset)
            {
                out.push((i, c.column..c.column + 1));
            }
        }
        out
    }

    /// Aligns the given columns of the given tables (justified is never a
    /// column's alignment, so nothing for it).
    pub(crate) fn align_columns(&mut self, columns: Vec<(usize, Range<usize>)>, a: Alignment) {
        if a == Alignment::Justify {
            return;
        }
        for (i, cols) in columns {
            self.update_block(i, |b| {
                b.set_column_align(cols.clone(), a);
            });
        }
    }

    // ----- the paste into cells ----------------------------------------------------------

    /// Whether pasting `fragment` at the selection would fill a table past
    /// its limits ([`MAX_ROWS`], [`MAX_COLUMNS`]), so that what does not fit
    /// is joined into its last row or column: what the app tells the
    /// writer about. `false` for a paste that does not fill cells.
    pub fn paste_overflows_table(&self, fragment: &Fragment) -> bool {
        let Some(grid) = grid_of(fragment.blocks()) else {
            return false;
        };
        let at = if self.selection.is_collapsed() {
            self.table_at_caret().map(|(i, c)| (i, c.row, c.column))
        } else {
            self.first_covered_cell().and_then(|p| {
                let b = &self.doc.blocks[p.block];
                b.cell_at(p.offset).map(|(c, _)| (p.block, c.row, c.column))
            })
        };
        let Some((i, row, column)) = at else {
            return false;
        };
        let b = &self.doc.blocks[i];
        let wide = grid.iter().map(Vec::len).max().unwrap_or(0);
        let more_rows = (row + grid.len()).saturating_sub(b.row_count());
        let more_columns = (column + wide).saturating_sub(b.column_count());
        (more_rows > 0 && b.row_count() + more_rows > MAX_ROWS)
            || (more_columns > 0 && b.column_count() + more_columns > MAX_COLUMNS)
    }

    /// Fills the cells of the table at `pos` from its cell on with `grid`
    /// (growing the table as needed) and puts the caret at the end of the
    /// last cell filled.
    pub(crate) fn fill_from(&mut self, pos: Position, grid: Vec<Vec<Block>>) {
        let b = &self.doc.blocks[pos.block];
        let Some((at, _)) = b.cell_at(pos.offset) else {
            return;
        };
        let rows = grid.len();
        let last_wide = grid.last().map_or(1, Vec::len).max(1);
        self.update_block(pos.block, |b| {
            b.fill_cells(at, grid);
        });
        let b = &self.doc.blocks[pos.block];
        let last = Cell::new(
            (at.row + rows.max(1) - 1).min(b.row_count() - 1),
            (at.column + last_wide - 1).min(b.column_count() - 1),
        );
        let end = b.cell_range(last).map_or(pos.offset, |r| r.end);
        self.caret_to(Position::new(pos.block, end));
    }
}

/// The cells `blocks` (a paste) fill a table with, row by row, when they
/// are cells: one table (its cells), or text with a tab in it (each block
/// a row, its tabs between the cells; in a code block each line a row; a
/// last empty line, the line break a spreadsheet's copy ends with, is no
/// row). `None` for anything else, which goes into a cell as running text.
pub(crate) fn grid_of(blocks: &[Block]) -> Option<Vec<Vec<Block>>> {
    if blocks.len() == 1 && blocks[0].kind.is_table() {
        return Some(blocks[0].cell_blocks());
    }
    if blocks.is_empty()
        || blocks.iter().any(|b| b.kind.stands_apart())
        || !blocks.iter().any(|b| b.text.contains('\t'))
    {
        return None;
    }
    let mut rows: Vec<Vec<Block>> = Vec::new();
    for b in blocks {
        let mut lines: Vec<Range<usize>> = Vec::new();
        if b.kind.is_code() {
            let mut start = 0;
            for line in b.text.split('\n') {
                lines.push(start..start + line.len());
                start += line.len() + 1;
            }
        } else {
            lines.push(0..b.len());
        }
        for line in lines {
            let mut row = Vec::new();
            let mut start = line.start;
            for (k, c) in b.text[line.clone()].char_indices() {
                if c == '\t' {
                    row.push(b.slice(start..line.start + k));
                    start = line.start + k + 1;
                }
            }
            row.push(b.slice(start..line.end));
            rows.push(row);
        }
    }
    if rows.len() > 1
        && rows
            .last()
            .is_some_and(|r| r.len() == 1 && r[0].text.is_empty())
    {
        rows.pop();
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepped_widths_take_and_give_in_proportion() {
        // From equal shares of four columns: the first grows by 50, the
        // others give what they have above the minimum in proportion.
        let w = stepped_widths(&[250, 250, 250, 250], 0..1, true).unwrap();
        assert_eq!(w.iter().map(|w| u32::from(*w)).sum::<u32>(), 1000);
        assert_eq!(w[0], 300);
        assert!(w[1..].iter().all(|w| (233..=234).contains(w)), "{w:?}");
        // Narrowed back: the 50 go to the others.
        let n = stepped_widths(&w, 0..1, false).unwrap();
        assert_eq!(n[0], 250);
        assert_eq!(n.iter().map(|w| u32::from(*w)).sum::<u32>(), 1000);
        // At the limits nothing.
        assert!(stepped_widths(&[975, 25], 0..1, true).is_none());
        assert!(stepped_widths(&[25, 975], 0..1, false).is_none());
        assert!(stepped_widths(&[500, 500], 0..2, true).is_none());
        // Less than a step left: what there is.
        assert_eq!(
            stepped_widths(&[950, 50], 0..1, true).unwrap(),
            vec![975, 25]
        );
        // Every result is valid widths.
        let mut w = vec![200, 300, 500];
        for k in 0..60 {
            let cols = (k % 3)..(k % 3 + 1);
            if let Some(n) = stepped_widths(&w, cols, k % 4 != 0) {
                assert_eq!(n.iter().map(|w| u32::from(*w)).sum::<u32>(), 1000);
                assert!(n.iter().all(|w| *w >= MIN_COLUMN_WIDTH), "{n:?}");
                w = n;
            }
        }
    }

    #[test]
    fn share_sums_to_the_total() {
        assert_eq!(share(10, &[1, 1, 1]), vec![4, 3, 3]);
        assert_eq!(share(5, &[0, 10]), vec![0, 5]);
        assert_eq!(share(7, &[3, 4]).iter().sum::<u32>(), 7);
    }
}
