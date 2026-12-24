//! Tables: a block that holds a grid of cells.
//!
//! A table is one block ([`BlockKind::Table`], a [`Table`]). Its text holds
//! every cell in reading order, row by row: between two cells of a row
//! stands [`CELL_END`] (U+001F), between two rows [`ROW_END`] (U+001E). A
//! table of two rows and two columns holding "Item", "Price", "Ink", "12"
//! has the text `Item\u{1F}Price\u{1E}Ink\u{1F}12`. The block's runs carry
//! the formatting, links and comment anchors of the cells' text as they do
//! for a paragraph; a separator carries no formatting and no comment.
//!
//! The separators are this crate's own: nothing typed, pasted or read can
//! make one ([`text::normalize_input`] drops every control character but
//! `\n` and `\t`), and the stored form has none (each cell is written by
//! itself, see [`serial`](crate::serial)). The only code that writes a
//! separator is here: the shape changes of a table rebuild its text and
//! its runs together, so they cannot disagree.
//!
//! What holds for every table block (checked by `Block::check`):
//!
//! - one row separator fewer than rows, and in every row one cell separator
//!   fewer than the table has columns; 1 to [`MAX_COLUMNS`] columns;
//! - a separator carries the default attributes;
//! - the text holds no `\t` (a tab inserted into a cell becomes a space), so
//!   in the [flat text](flat_text) a tab is always a cell edge;
//! - the widths, when set, are one per column, each at least
//!   [`MIN_COLUMN_WIDTH`], summing to 1000; each column's alignment is left,
//!   centre or right;
//! - the block's own alignment is left and its indent 0.
//!
//! Removing text never removes a separator, replacing text never moves text
//! between cells, and a table is never merged with another block, split or
//! sliced across cells ([`BlockKind::stands_apart`]).

use std::borrow::Cow;
use std::ops::Range;

use crate::attrs::InlineAttrs;
use crate::block::{Alignment, Block, BlockKind};
use crate::runs::{self, Run};
use crate::text;

/// Between two cells of a row in a table's text.
pub const CELL_END: char = '\u{1F}';
/// Between two rows in a table's text.
pub const ROW_END: char = '\u{1E}';

/// The most columns a table has.
pub const MAX_COLUMNS: usize = 20;
/// The most rows the app and agents make a table with. A table read from a
/// file may have more: the limit is on making, never on reading.
pub const MAX_ROWS: usize = 1_000;
/// The narrowest a column can be, in thousandths of the table's width.
pub const MIN_COLUMN_WIDTH: u16 = 25;
/// What "Wider column" and "Narrower column" move, in thousandths.
pub const COLUMN_WIDTH_STEP: u16 = 50;

/// The whole width of a table, in thousandths.
const FULL_WIDTH: u16 = 1000;

/// What a writer is told when a change would move text between cells of a
/// table and so was not made: the one sentence beside
/// [`EditorState::replace_range`](crate::EditorState::replace_range)'s
/// refusal, for a caller that can be refused (a toast, Vim's command line).
pub const ACROSS_CELLS: &str =
    "That change would move text between cells of a table, so nothing was changed.";

/// The rows of a table "Insert Table" makes: a header row and two.
pub const NEW_TABLE_ROWS: usize = 3;
/// The columns of a table "Insert Table" makes.
pub const NEW_TABLE_COLUMNS: usize = 3;

/// Whether `c` is one of the two separators of a table's text.
pub fn is_separator(c: char) -> bool {
    c == CELL_END || c == ROW_END
}

/// The flat text of a table's text: a cell edge reads as a tab, a row edge
/// as a line break and a line break inside a cell as a space. One byte for
/// one byte, so every offset of the flat text is the same offset of the
/// table's text. This is how a table reads as one string everywhere (the
/// library's search, agents' matching, the plain text of an export, the
/// clipboard's text for other apps).
pub fn flat_text(text: &str) -> Cow<'_, str> {
    if !text
        .bytes()
        .any(|b| b == b'\n' || b == CELL_END as u8 || b == ROW_END as u8)
    {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .map(|c| match c {
                CELL_END => '\t',
                ROW_END => '\n',
                '\n' => ' ',
                c => c,
            })
            .collect(),
    )
}

/// A table's text as running text: cells of a row separated by spaces, rows
/// by line breaks, a line break inside a cell kept. One byte for one byte.
fn running_text(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            CELL_END => ' ',
            ROW_END => '\n',
            c => c,
        })
        .collect()
}

/// What a table knows besides its cells: each column's alignment, the
/// column widths the writer set and whether the first row is a header row.
/// The number of rows is in the block's text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Table {
    /// Each column's alignment: left, centre or right, never justified.
    /// Its length is the number of columns.
    aligns: Vec<Alignment>,
    /// The widths the writer set, one per column, in thousandths of the
    /// table's width, summing to 1000. `None`: every column an equal
    /// share, which is what every new table has.
    widths: Option<Box<[u16]>>,
    header: bool,
}

impl Table {
    /// A table of `columns` columns (clamped to `1..=MAX_COLUMNS`), each
    /// flush left, no widths set.
    pub fn new(columns: usize, header: bool) -> Table {
        Table {
            aligns: vec![Alignment::Left; columns.clamp(1, MAX_COLUMNS)],
            widths: None,
            header,
        }
    }

    /// The number of columns.
    pub fn columns(&self) -> usize {
        self.aligns.len()
    }

    /// Whether the first row is a header row.
    pub fn header(&self) -> bool {
        self.header
    }

    /// Each column's alignment.
    pub fn aligns(&self) -> &[Alignment] {
        &self.aligns
    }

    /// The alignment of `column` (left past the last one).
    pub fn align(&self, column: usize) -> Alignment {
        self.aligns.get(column).copied().unwrap_or_default()
    }

    /// The widths in force, one per column, in thousandths of the table's
    /// width: the ones set, or equal shares (1000 / n each, the remainder
    /// to the last column). The one answer the layout, the DOCX writer and
    /// the shape commands use.
    pub fn widths(&self) -> Cow<'_, [u16]> {
        match &self.widths {
            Some(w) => Cow::Borrowed(w),
            None => Cow::Owned(equal_widths(self.columns())),
        }
    }

    /// Whether the writer set the widths.
    pub fn widths_set(&self) -> bool {
        self.widths.is_some()
    }

    /// Builder: with or without a header row.
    pub fn with_header(mut self, header: bool) -> Table {
        self.header = header;
        self
    }

    /// Builder: `column` aligned so (justified is left; a column the table
    /// does not have is ignored).
    pub fn with_align(mut self, column: usize, align: Alignment) -> Table {
        self.set_align(column..column + 1, align);
        self
    }

    /// Builder: the widths set (`None`: equal shares). Widths that are not
    /// one per column, below the minimum or not summing to 1000 are
    /// rescaled: a missing one is an equal share.
    pub fn with_widths(mut self, widths: Option<&[u16]>) -> Table {
        self.set_widths(widths);
        self
    }

    /// Sets widths from values as a file holds them: one per column, a
    /// missing one (or one that is no positive number) an equal share, all
    /// rescaled to be valid.
    pub(crate) fn set_raw_widths(&mut self, raw: &[Option<f64>]) {
        self.widths = Some(fit_widths(raw, self.columns()));
    }

    pub(crate) fn set_header(&mut self, header: bool) {
        self.header = header;
    }

    pub(crate) fn set_align(&mut self, columns: Range<usize>, align: Alignment) {
        let align = if align == Alignment::Justify {
            Alignment::Left
        } else {
            align
        };
        let end = columns.end.min(self.aligns.len());
        for a in &mut self.aligns[columns.start.min(end)..end] {
            *a = align;
        }
    }

    pub(crate) fn set_widths(&mut self, widths: Option<&[u16]>) {
        self.widths = widths.map(|w| {
            if widths_are_valid(w, self.columns()) {
                return w.to_vec().into_boxed_slice();
            }
            let raw: Vec<Option<f64>> = w.iter().map(|w| Some(f64::from(*w))).collect();
            fit_widths(&raw, self.columns())
        });
    }

    /// Inserts `count` columns at `at`, flush left. With widths set, each
    /// new column takes an equal share of the new number of columns and
    /// the others give way in proportion. Returns how many were inserted
    /// (fewer at [`MAX_COLUMNS`]).
    fn insert_columns(&mut self, at: usize, count: usize) -> usize {
        let count = count.min(MAX_COLUMNS - self.columns());
        if count == 0 {
            return 0;
        }
        let at = at.min(self.columns());
        let n = self.columns() + count;
        if let Some(widths) = &self.widths {
            let share = f64::from(FULL_WIDTH) / n as f64;
            let keep = (f64::from(FULL_WIDTH) - share * count as f64) / f64::from(FULL_WIDTH);
            let mut raw: Vec<Option<f64>> =
                widths.iter().map(|w| Some(f64::from(*w) * keep)).collect();
            raw.splice(at..at, std::iter::repeat_n(Some(share), count));
            self.widths = Some(fit_widths(&raw, n));
        }
        self.aligns
            .splice(at..at, std::iter::repeat_n(Alignment::Left, count));
        count
    }

    /// Removes `columns`; a removed column's share of set widths goes to
    /// the others in proportion. Never removes the last column.
    fn remove_columns(&mut self, columns: Range<usize>) -> bool {
        let end = columns.end.min(self.columns());
        let start = columns.start.min(end);
        if start == end || end - start >= self.columns() {
            return false;
        }
        self.aligns.drain(start..end);
        if let Some(widths) = &self.widths {
            let raw: Vec<Option<f64>> = widths
                .iter()
                .enumerate()
                .filter(|(i, _)| !(start..end).contains(i))
                .map(|(_, w)| Some(f64::from(*w)))
                .collect();
            self.widths = Some(fit_widths(&raw, self.columns()));
        }
        true
    }

    /// Repairs out-of-range data: 1 to [`MAX_COLUMNS`] columns, no
    /// justified column, widths valid or rescaled.
    pub(crate) fn sanitized(mut self) -> Table {
        if self.aligns.is_empty() {
            self.aligns.push(Alignment::Left);
        }
        self.aligns.truncate(MAX_COLUMNS);
        for a in &mut self.aligns {
            if *a == Alignment::Justify {
                *a = Alignment::Left;
            }
        }
        if let Some(w) = &self.widths
            && !widths_are_valid(w, self.columns())
        {
            let raw: Vec<Option<f64>> = w.iter().map(|w| Some(f64::from(*w))).collect();
            self.widths = Some(fit_widths(&raw, self.columns()));
        }
        self
    }
}

/// Equal shares of the table's width: 1000 / n each, the remainder to the
/// last column. `n` is clamped to `1..=MAX_COLUMNS`.
pub fn equal_widths(n: usize) -> Vec<u16> {
    let n = n.clamp(1, MAX_COLUMNS);
    let share = FULL_WIDTH / n as u16;
    let mut w = vec![share; n];
    w[n - 1] = FULL_WIDTH - share * (n as u16 - 1);
    w
}

/// Whether `widths` are widths a table of `n` columns can have: one per
/// column, each at least [`MIN_COLUMN_WIDTH`], summing to 1000.
fn widths_are_valid(widths: &[u16], n: usize) -> bool {
    widths.len() == n
        && widths.iter().all(|w| *w >= MIN_COLUMN_WIDTH)
        && widths.iter().map(|w| u32::from(*w)).sum::<u32>() == u32::from(FULL_WIDTH)
}

/// Widths for `n` columns (clamped to `1..=MAX_COLUMNS`) from raw values,
/// one per column: a missing value, or one that is no positive number, is
/// an equal share; then all are scaled to sum to 1000 with none below
/// [`MIN_COLUMN_WIDTH`] (those below it are raised to it and the others
/// give way in proportion), and rounded down, the remainder to the last
/// column.
pub(crate) fn fit_widths(raw: &[Option<f64>], n: usize) -> Box<[u16]> {
    let n = n.clamp(1, MAX_COLUMNS);
    let full = f64::from(FULL_WIDTH);
    let min = f64::from(MIN_COLUMN_WIDTH);
    let share = full / n as f64;
    let mut v: Vec<f64> = (0..n)
        .map(|i| {
            raw.get(i)
                .copied()
                .flatten()
                .filter(|x| x.is_finite() && *x > 0.0)
                .unwrap_or(share)
        })
        .collect();
    let mut fixed = vec![false; n];
    loop {
        let free: f64 = (0..n).filter(|i| !fixed[*i]).map(|i| v[i]).sum();
        let room = full - min * fixed.iter().filter(|f| **f).count() as f64;
        if free <= 0.0 {
            break;
        }
        for i in 0..n {
            if !fixed[i] {
                v[i] = v[i] * room / free;
            }
        }
        let mut raised = false;
        for i in 0..n {
            if !fixed[i] && v[i] < min {
                v[i] = min;
                fixed[i] = true;
                raised = true;
            }
        }
        if !raised {
            break;
        }
    }
    let mut out: Vec<u16> = v
        .iter()
        .map(|x| (x.floor() as u16).max(MIN_COLUMN_WIDTH))
        .collect();
    let others: u16 = out[..n - 1].iter().sum();
    out[n - 1] = FULL_WIDTH.saturating_sub(others).max(MIN_COLUMN_WIDTH);
    if !widths_are_valid(&out, n) {
        // Cannot happen with at most MAX_COLUMNS columns of at least the
        // minimum; equal shares are always valid.
        return equal_widths(n).into_boxed_slice();
    }
    out.into_boxed_slice()
}

/// A cell's place: row and column from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Cell {
    /// The row, from 0.
    pub row: usize,
    /// The column, from 0.
    pub column: usize,
}

impl Cell {
    /// The cell at `row` and `column`.
    pub fn new(row: usize, column: usize) -> Cell {
        Cell { row, column }
    }
}

/// A rectangle of cells.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CellRect {
    /// The rows, from 0.
    pub rows: Range<usize>,
    /// The columns, from 0.
    pub columns: Range<usize>,
}

impl CellRect {
    /// The rectangle with `a` and `b` at two of its corners.
    pub fn spanning(a: Cell, b: Cell) -> CellRect {
        CellRect {
            rows: a.row.min(b.row)..a.row.max(b.row) + 1,
            columns: a.column.min(b.column)..a.column.max(b.column) + 1,
        }
    }

    /// Whether `cell` lies in the rectangle.
    pub fn contains(&self, cell: Cell) -> bool {
        self.rows.contains(&cell.row) && self.columns.contains(&cell.column)
    }
}

/// A cell's content as the shape changes handle it: text without a
/// separator or a tab, and runs covering it exactly.
#[derive(Clone, Debug, Default, PartialEq)]
struct Piece {
    text: String,
    runs: Vec<Run>,
}

impl Piece {
    /// What `block` puts into a cell: its text and runs (a table's as
    /// running text, a void block nothing), a tab made a space.
    fn of(block: &Block) -> Piece {
        if block.kind.is_void() {
            return Piece::default();
        }
        let text = if block.kind.is_table() {
            running_text(&block.text)
        } else {
            block.text.clone()
        };
        let mut piece = Piece {
            text,
            runs: block.runs.clone(),
        };
        piece.clean();
        piece
    }

    /// A tab becomes a space (one byte for one), a separator goes.
    fn clean(&mut self) {
        if self.text.contains('\t') {
            self.text = self.text.replace('\t', " ");
        }
        if self.text.chars().any(is_separator) {
            let mut text = String::with_capacity(self.text.len());
            let mut out: Vec<Run> = Vec::new();
            for (i, c) in self.text.char_indices() {
                if is_separator(c) {
                    continue;
                }
                let attrs = runs::attrs_at(&self.runs, i).cloned().unwrap_or_default();
                text.push(c);
                out.push(Run {
                    len: c.len_utf8(),
                    attrs,
                });
            }
            runs::normalize(&mut out);
            self.text = text;
            self.runs = out;
        }
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Appends `other` with a space between when both have text.
    fn join(&mut self, other: Piece) {
        if other.is_empty() {
            return;
        }
        if !self.is_empty() {
            self.push(
                " ",
                &[Run {
                    len: 1,
                    attrs: InlineAttrs::default(),
                }],
            );
        }
        self.push(&other.text, &other.runs);
    }

    /// Appends `text` with its `runs`. Both sides are normalized (a piece's runs are always),
    /// so only the junction can merge: the result is what `runs::normalize` of the whole
    /// would give, without walking the runs already there (a row of many extra cells joined
    /// one by one walked them for every cell).
    fn push(&mut self, text: &str, runs: &[Run]) {
        self.text.push_str(text);
        for r in runs {
            runs::append(&mut self.runs, r.len, &r.attrs);
        }
    }

    /// Inserts `other` at byte `offset` (clamped to a character boundary),
    /// with its formatting.
    fn insert(&mut self, offset: usize, other: &Piece) {
        if other.is_empty() {
            return;
        }
        let offset = text::floor_char_boundary(&self.text, offset);
        self.text.insert_str(offset, &other.text);
        runs::insert_runs(&mut self.runs, offset, &other.runs);
    }
}

/// Lays `grid` out in `columns` columns: a row shorter than that is padded
/// with empty cells, a longer one has its extra cells joined to its last
/// cell with a space between; no row at all is one row.
fn shaped(grid: Vec<Vec<Piece>>, columns: usize) -> Vec<Vec<Piece>> {
    let columns = columns.clamp(1, MAX_COLUMNS);
    let mut out: Vec<Vec<Piece>> = grid
        .into_iter()
        .map(|mut row| {
            if row.len() > columns {
                let extra: Vec<Piece> = row.drain(columns..).collect();
                let last = row.last_mut().expect("at least one column");
                for p in extra {
                    last.join(p);
                }
            }
            row.resize_with(columns, Piece::default);
            row
        })
        .collect();
    if out.is_empty() {
        out.push(vec![Piece::default(); columns]);
    }
    out
}

impl BlockKind {
    /// Whether this is a table.
    pub fn is_table(&self) -> bool {
        matches!(self, BlockKind::Table(_))
    }

    /// The table, if this is one.
    pub fn table(&self) -> Option<&Table> {
        match self {
            BlockKind::Table(table) => Some(table),
            _ => None,
        }
    }

    /// Whether a block of this kind stands apart from its neighbours: it is
    /// never merged with another block, never split and never sliced by
    /// bytes. True for the void blocks and for tables. Every place of the
    /// engine that merges, splits or slices blocks asks this.
    pub fn stands_apart(&self) -> bool {
        self.is_void() || self.is_table()
    }
}

impl Block {
    /// A table of `rows` rows (clamped to `1..=MAX_ROWS`) and `columns`
    /// columns (clamped to `1..=MAX_COLUMNS`), its cells empty, no widths
    /// set.
    pub fn table(rows: usize, columns: usize, header: bool) -> Block {
        let table = Table::new(columns, header);
        let grid =
            vec![vec![Block::new(BlockKind::Paragraph); table.columns()]; rows.clamp(1, MAX_ROWS)];
        Block::table_with_cells(table, grid)
    }

    /// A table made of `table` and its cells, row by row: each cell is
    /// what a block holds (its text and its formatting; a void block is an
    /// empty cell, a table its rows as running text). Never drops a cell's
    /// text: a row shorter than the table's columns is padded with empty
    /// cells, a longer one has its extra cells' text joined to its last
    /// cell with a space between; no row at all is one row of empty cells.
    /// A tab becomes a space. Comment anchors are kept (a reader of stored
    /// documents builds its cells so).
    pub fn table_with_cells(table: Table, rows: Vec<Vec<Block>>) -> Block {
        let table = table.sanitized();
        let columns = table.columns();
        let grid = rows
            .iter()
            .map(|row| row.iter().map(Piece::of).collect())
            .collect();
        let mut block = Block::new(BlockKind::Paragraph);
        block.kind = BlockKind::Table(table);
        block.compose(shaped(grid, columns));
        block
    }

    /// The table, if this is a table block.
    pub fn as_table(&self) -> Option<&Table> {
        self.kind.table()
    }

    /// Whether this is a table block.
    pub fn is_table(&self) -> bool {
        self.kind.is_table()
    }

    /// The number of rows of a table (0 for any other block).
    pub fn row_count(&self) -> usize {
        if self.kind.is_table() {
            1 + self.text.bytes().filter(|b| *b == ROW_END as u8).count()
        } else {
            0
        }
    }

    /// The number of columns of a table (0 for any other block).
    pub fn column_count(&self) -> usize {
        self.kind.table().map_or(0, Table::columns)
    }

    /// Every cell of a table with its byte range in the text, in reading
    /// order (nothing for any other block). A range never holds a
    /// separator; an empty cell's range is empty.
    pub fn cells(&self) -> impl Iterator<Item = (Cell, Range<usize>)> + '_ {
        let bytes = self.text.as_bytes();
        let mut start = 0usize;
        let mut cell = Cell::new(0, 0);
        let mut done = !self.kind.is_table();
        std::iter::from_fn(move || {
            if done {
                return None;
            }
            let end = bytes[start..]
                .iter()
                .position(|b| *b == CELL_END as u8 || *b == ROW_END as u8)
                .map_or(bytes.len(), |i| start + i);
            let item = (cell, start..end);
            if end == bytes.len() {
                done = true;
            } else if bytes[end] == ROW_END as u8 {
                cell = Cell::new(cell.row + 1, 0);
            } else {
                cell = Cell::new(cell.row, cell.column + 1);
            }
            start = end + 1;
            Some(item)
        })
    }

    /// The cell of a table that holds `offset` (clamped), with its range:
    /// the end of a cell (just before its separator) is in that cell, the
    /// start of the next (just after it) in the next. `None` for any other
    /// block.
    pub fn cell_at(&self, offset: usize) -> Option<(Cell, Range<usize>)> {
        let offset = offset.min(self.text.len());
        self.cells()
            .find(|(_, r)| r.start <= offset && offset <= r.end)
    }

    /// The byte range of `cell` in a table's text; `None` for a cell the
    /// table does not have and for any other block.
    pub fn cell_range(&self, cell: Cell) -> Option<Range<usize>> {
        self.cells().find(|(c, _)| *c == cell).map(|(_, r)| r)
    }

    /// The part of each cell `range` covers, in reading order, never a
    /// separator; cells it covers nothing of are left out. For any other
    /// block, the range itself (clamped) when it is not empty.
    pub fn cell_pieces(&self, range: Range<usize>) -> Vec<Range<usize>> {
        let s = range.start.min(self.text.len());
        let e = range.end.min(self.text.len()).max(s);
        if !self.kind.is_table() {
            return if s < e {
                std::iter::once(s..e).collect()
            } else {
                Vec::new()
            };
        }
        self.cells()
            .map(|(_, r)| r.start.max(s)..r.end.min(e))
            .filter(|r| r.start < r.end)
            .collect()
    }

    /// The cells of a table as paragraphs of their text and formatting,
    /// row by row (nothing for any other block).
    pub(crate) fn cell_blocks(&self) -> Vec<Vec<Block>> {
        if !self.kind.is_table() {
            return Vec::new();
        }
        let mut grid: Vec<Vec<Block>> = Vec::new();
        for (cell, range) in self.cells() {
            if cell.column == 0 {
                grid.push(Vec::new());
            }
            grid.last_mut()
                .expect("a row")
                .push(self.piece_block(range));
        }
        grid
    }

    /// The offset of `inside` bytes into `cell` (clamped to the cell), for
    /// a cell the table has; `None` otherwise.
    pub(crate) fn offset_in_cell(&self, cell: Cell, inside: usize) -> Option<usize> {
        let r = self.cell_range(cell)?;
        Some(text::floor_char_boundary(
            &self.text,
            (r.start + inside).min(r.end),
        ))
    }

    /// The content of `cell` as a paragraph: its text and formatting.
    /// `None` for a cell the table does not have and for any other block.
    pub fn cell_content(&self, cell: Cell) -> Option<Block> {
        let range = self.cell_range(cell)?;
        Some(self.piece_block(range))
    }

    /// Whether the block holds any text: a table has text when a cell
    /// does (its separators are not text), any other block when its text
    /// is not empty. An empty table is still not an empty block
    /// ([`Block::is_empty`]).
    pub fn has_text(&self) -> bool {
        if self.kind.is_table() {
            self.text.chars().any(|c| !is_separator(c))
        } else {
            !self.text.is_empty()
        }
    }

    /// The block's text as one string ([`flat_text`] for a table, the text
    /// itself for any other block): as long as the text, offset for offset.
    pub fn flat_text(&self) -> Cow<'_, str> {
        if self.kind.is_table() {
            flat_text(&self.text)
        } else {
            Cow::Borrowed(&self.text)
        }
    }

    /// A table as a paragraph of its [`flat text`](Block::flat_text), with
    /// the table's id, runs and text size, offset for offset; any other block
    /// as it is. The fallback of whatever reads blocks and has not learned
    /// tables yet (an exporter, the editor's layout): its text reads as the
    /// table's flat text and it holds no separator, so none reaches a text
    /// system or a file.
    pub fn as_flat_paragraph(&self) -> Cow<'_, Block> {
        if !self.kind.is_table() {
            return Cow::Borrowed(self);
        }
        let mut b = Block::new(BlockKind::Paragraph);
        b.id = self.id;
        b.text = flat_text(&self.text).into_owned();
        b.runs = self.runs.clone();
        b.text_size = self.text_size;
        Cow::Owned(b)
    }

    // ----- crate-private ------------------------------------------------------------

    /// Whether replacing `range` (clamped) with `rep` would be done: always,
    /// except in a table for a range that crosses a cell edge and a
    /// replacement that does not line up with it character for character
    /// (see `Block::replace_text`).
    pub(crate) fn replacement_lines_up(&self, range: Range<usize>, rep: &str) -> bool {
        if !self.kind.is_table() {
            return true;
        }
        let s = text::floor_char_boundary(&self.text, range.start);
        let e = text::floor_char_boundary(&self.text, range.end).max(s);
        let old = &self.text[s..e];
        !old.chars().any(is_separator) || old.chars().count() == rep.chars().count()
    }

    /// The paragraph holding the text and runs of `range` (which holds no
    /// separator), with the block's text size.
    fn piece_block(&self, range: Range<usize>) -> Block {
        let mut b = Block::new(BlockKind::Paragraph);
        b.text = self.text[range.clone()].to_string();
        b.runs = runs::slice(&self.runs, range);
        b.text_size = self.text_size;
        b
    }

    /// A table of the cells of `rect` (clamped to the table): their
    /// columns' alignments, their widths rescaled to 1000 when the table
    /// has widths set (none set when it has none), the header flag when
    /// the first row is among them, the text size. No id. `None` for any
    /// other block and for an empty rectangle.
    pub(crate) fn sub_table(&self, rect: &CellRect) -> Option<Block> {
        let table = self.kind.table()?;
        let rows = rect.rows.start..rect.rows.end.min(self.row_count());
        let columns = rect.columns.start..rect.columns.end.min(table.columns());
        if rows.is_empty() || columns.is_empty() {
            return None;
        }
        let grid: Vec<Vec<Piece>> = self
            .pieces()
            .into_iter()
            .skip(rows.start)
            .take(rows.len())
            .map(|row| {
                row.into_iter()
                    .skip(columns.start)
                    .take(columns.len())
                    .collect()
            })
            .collect();
        let widths = table.widths.as_ref().map(|w| {
            let raw: Vec<Option<f64>> = w[columns.clone()]
                .iter()
                .map(|w| Some(f64::from(*w)))
                .collect();
            fit_widths(&raw, columns.len())
        });
        let part = Table {
            aligns: table.aligns[columns.clone()].to_vec(),
            widths,
            header: table.header && rows.start == 0,
        };
        let mut block = Block::new(BlockKind::Paragraph);
        block.kind = BlockKind::Table(part);
        block.text_size = self.text_size;
        block.compose(grid);
        Some(block)
    }

    /// A table as running text, in a paragraph: cells of a row separated
    /// by spaces, rows by line breaks, the formatting kept. Byte for byte
    /// as long as the table's text. Any other block as it is.
    pub(crate) fn as_running_text(&self) -> Block {
        if !self.kind.is_table() {
            return self.clone();
        }
        let mut b = Block::new(BlockKind::Paragraph);
        b.id = self.id;
        b.text = running_text(&self.text);
        b.runs = self.runs.clone();
        b.text_size = self.text_size;
        b
    }

    /// The cells of a table as pieces, row by row.
    fn pieces(&self) -> Vec<Vec<Piece>> {
        let mut grid: Vec<Vec<Piece>> = Vec::new();
        // (The cells come in order: the runs are walked once, `runs::Slicer`.)
        let mut slicer = runs::Slicer::new(&self.runs);
        for (cell, range) in self.cells() {
            if cell.column == 0 {
                grid.push(Vec::new());
            }
            grid.last_mut().expect("a row").push(Piece {
                text: self.text[range.clone()].to_string(),
                runs: slicer.slice(range),
            });
        }
        grid
    }

    /// Writes `grid` as the table's text and runs: the separators between
    /// the cells, with the default attributes.
    fn compose(&mut self, grid: Vec<Vec<Piece>>) {
        let mut text = String::new();
        let mut out: Vec<Run> = Vec::new();
        let sep = |out: &mut Vec<Run>| {
            out.push(Run {
                len: 1,
                attrs: InlineAttrs::default(),
            })
        };
        for (r, row) in grid.into_iter().enumerate() {
            if r > 0 {
                text.push(ROW_END);
                sep(&mut out);
            }
            for (c, piece) in row.into_iter().enumerate() {
                if c > 0 {
                    text.push(CELL_END);
                    sep(&mut out);
                }
                text.push_str(&piece.text);
                out.extend(piece.runs);
            }
        }
        runs::normalize(&mut out);
        self.text = text;
        self.runs = out;
        self.mark_dirty();
    }

    /// A table block whose kind and text disagree, or that comes from
    /// untrusted input, made whole again: its cells read from the text
    /// (any separator kept, every other character as text repairs it),
    /// laid out in the table's columns by the rules of
    /// [`Block::table_with_cells`], separators with the default attributes,
    /// alignment left, no indent.
    pub(crate) fn repair_table(&mut self) {
        if crate::block::needs_rebuild_table(&self.text, &self.runs) {
            let (text, runs) = crate::block::rebuild_table_text(&self.text, &self.runs);
            self.text = text;
            self.runs = runs;
        }
        for r in &mut self.runs {
            r.attrs.sanitize();
        }
        runs::normalize(&mut self.runs);
        let Some(table) = self.kind.table().cloned() else {
            return;
        };
        let table = table.sanitized();
        let columns = table.columns();
        let mut grid = self.pieces();
        for row in &mut grid {
            for piece in row {
                piece.clean();
            }
        }
        self.kind = BlockKind::Table(table);
        self.compose(shaped(grid, columns));
        self.hold_table_invariants();
    }

    /// What a table cannot have: an alignment of its own (each column has
    /// one) and an indent. Does nothing to any other block.
    pub(crate) fn hold_table_invariants(&mut self) {
        if self.kind.is_table() {
            self.alignment = Alignment::Left;
            self.indent = 0;
        }
    }

    /// The invariants of a table block (see the module documentation).
    pub(crate) fn check_table(&self) -> Result<(), String> {
        let Some(table) = self.kind.table() else {
            return Ok(());
        };
        let id = self.id;
        if !self.text.chars().all(|c| {
            is_separator(c) || (c != '\t' && matches!(text::normalize_char(c), text::CharFix::Keep))
        }) {
            return Err(format!(
                "block {id}: table text holds a tab or a control character"
            ));
        }
        let columns = table.columns();
        if !(1..=MAX_COLUMNS).contains(&columns) {
            return Err(format!("block {id}: table has {columns} columns"));
        }
        let mut cells_in_row = 0;
        for (cell, _) in self.cells() {
            if cell.column == 0 && cell.row > 0 && cells_in_row != columns {
                return Err(format!(
                    "block {id}: row {} of the table has {cells_in_row} cells, not {columns}",
                    cell.row - 1
                ));
            }
            cells_in_row = cell.column + 1;
        }
        if cells_in_row != columns {
            return Err(format!(
                "block {id}: the last row of the table has {cells_in_row} cells, not {columns}"
            ));
        }
        // Every run that carries attributes holds no separator: one walk
        // of the runs beside the text (asking each separator for its run
        // walked the runs once per separator, which made this check, run
        // after every command in a debug build, the cost of editing a
        // large table).
        let bytes = self.text.as_bytes();
        for (range, attrs) in runs::spans(&self.runs) {
            if *attrs == InlineAttrs::default() {
                continue;
            }
            let held = &bytes[range.start.min(bytes.len())..range.end.min(bytes.len())];
            // The separators are ASCII: a byte of one is never inside
            // another character.
            if held.iter().any(|&b| is_separator(char::from(b))) {
                return Err(format!(
                    "block {id}: a separator of the table carries attributes"
                ));
            }
        }
        if table.aligns.contains(&Alignment::Justify) {
            return Err(format!("block {id}: a column of the table is justified"));
        }
        if let Some(w) = &table.widths
            && !widths_are_valid(w, columns)
        {
            return Err(format!(
                "block {id}: the table's column widths are not valid"
            ));
        }
        if self.alignment != Alignment::Left || self.indent != 0 {
            return Err(format!("block {id}: a table has an alignment or an indent"));
        }
        Ok(())
    }

    /// Removes the bytes of `s..e` from a table, keeping every separator.
    pub(crate) fn remove_in_table(&mut self, s: usize, e: usize) {
        let pieces = self.cell_pieces(s..e);
        for r in pieces.into_iter().rev() {
            self.text.replace_range(r.clone(), "");
            runs::remove(&mut self.runs, r);
        }
        self.mark_dirty();
    }

    /// Empties every cell of `rect` (clamped to the table), keeping its
    /// shape and every separator: what a deletion across cells of one table
    /// does (each covered cell whole, the cells outside the rectangle left
    /// alone, so a cut removes exactly what its copy took).
    pub(crate) fn empty_cells(&mut self, rect: &CellRect) {
        let covered: Vec<Range<usize>> = self
            .cells()
            .filter(|(c, r)| rect.contains(*c) && !r.is_empty())
            .map(|(_, r)| r)
            .collect();
        if covered.is_empty() {
            return;
        }
        for r in covered.into_iter().rev() {
            self.text.replace_range(r.clone(), "");
            runs::remove(&mut self.runs, r);
        }
        self.mark_dirty();
    }

    /// Replaces `s..e` of a table, a range that crosses a cell edge, with
    /// `rep`, cell by cell: only when `rep` lines up with the old text
    /// character for character (a separator faces a character of `rep`
    /// that is dropped, every other character takes the place and the
    /// attributes of the one it replaces; a tab or a separator of `rep`
    /// becomes a space; a line break in a cell facing a space stays, as
    /// the flat text shows it as one). Returns false, changing nothing, when it does not
    /// line up: text never moves between cells.
    pub(crate) fn replace_across_cells(&mut self, s: usize, e: usize, rep: &str) -> bool {
        let old = &self.text[s..e];
        if old.chars().count() != rep.chars().count() {
            return false;
        }
        let mut text = String::with_capacity(rep.len());
        let mut out: Vec<Run> = Vec::new();
        for ((i, o), n) in old.char_indices().zip(rep.chars()) {
            let attrs = runs::attrs_at(&self.runs, s + i)
                .cloned()
                .unwrap_or_default();
            let c = if is_separator(o) || (o == '\n' && n == ' ') {
                // A separator stays, and so does a cell's line break
                // facing the space the flat text shows for it.
                o
            } else if n == '\t' || is_separator(n) {
                ' '
            } else {
                n
            };
            text.push(c);
            out.push(Run {
                len: c.len_utf8(),
                attrs,
            });
        }
        self.text.replace_range(s..e, "");
        runs::remove(&mut self.runs, s..e);
        self.text.insert_str(s, &text);
        runs::insert_runs(&mut self.runs, s, &out);
        self.mark_dirty();
        true
    }
}

/// The shape changes of a table. Each rebuilds the text and the runs
/// together, so they cannot disagree; the editing engine's table commands
/// call them, each inside one undo step.
impl Block {
    /// The table's own metadata, mutably.
    fn table_mut(&mut self) -> Option<&mut Table> {
        match &mut self.kind {
            BlockKind::Table(t) => Some(t),
            _ => None,
        }
    }

    /// Inserts `count` empty rows before row `at` (clamped), never past
    /// [`MAX_ROWS`]. Returns how many were inserted.
    pub(crate) fn insert_rows(&mut self, at: usize, count: usize) -> usize {
        let Some(columns) = self.kind.table().map(Table::columns) else {
            return 0;
        };
        let mut grid = self.pieces();
        let count = count.min(MAX_ROWS.saturating_sub(grid.len()));
        if count == 0 {
            return 0;
        }
        let at = at.min(grid.len());
        grid.splice(
            at..at,
            std::iter::repeat_n(vec![Piece::default(); columns], count),
        );
        self.compose(grid);
        count
    }

    /// Removes `rows`; never the last row (a caller that removes every row
    /// removes the table). Returns whether anything changed.
    pub(crate) fn remove_rows(&mut self, rows: Range<usize>) -> bool {
        if !self.kind.is_table() {
            return false;
        }
        let mut grid = self.pieces();
        let end = rows.end.min(grid.len());
        let start = rows.start.min(end);
        if start == end || end - start >= grid.len() {
            return false;
        }
        grid.drain(start..end);
        self.compose(grid);
        true
    }

    /// Inserts `count` empty columns before column `at` (clamped), never
    /// past [`MAX_COLUMNS`]; with widths set each takes an equal share and
    /// the others give way in proportion. Returns how many were inserted.
    pub(crate) fn insert_columns(&mut self, at: usize, count: usize) -> usize {
        let mut grid = self.pieces();
        let Some(table) = self.table_mut() else {
            return 0;
        };
        let at = at.min(table.columns());
        let count = table.insert_columns(at, count);
        if count == 0 {
            return 0;
        }
        for row in &mut grid {
            row.splice(at..at, std::iter::repeat_n(Piece::default(), count));
        }
        self.compose(grid);
        count
    }

    /// Removes `columns`; never the last column (a caller that removes
    /// every column removes the table). A removed column's share of set
    /// widths goes to the others in proportion. Returns whether anything
    /// changed.
    pub(crate) fn remove_columns(&mut self, columns: Range<usize>) -> bool {
        let mut grid = self.pieces();
        let Some(table) = self.table_mut() else {
            return false;
        };
        let end = columns.end.min(table.columns());
        let start = columns.start.min(end);
        if !table.remove_columns(start..end) {
            return false;
        }
        for row in &mut grid {
            row.drain(start..end);
        }
        self.compose(grid);
        true
    }

    /// Moves `rows` so that the first of them is at row `to` afterwards
    /// (clamped). Returns whether anything changed.
    pub(crate) fn move_rows(&mut self, rows: Range<usize>, to: usize) -> bool {
        if !self.kind.is_table() {
            return false;
        }
        let mut grid = self.pieces();
        let end = rows.end.min(grid.len());
        let start = rows.start.min(end);
        let to = to.min(grid.len() - (end - start));
        if start == end || to == start {
            return false;
        }
        let moved: Vec<Vec<Piece>> = grid.drain(start..end).collect();
        grid.splice(to..to, moved);
        self.compose(grid);
        true
    }

    /// Sets the column widths (`None`: equal shares again), rescaled to be
    /// valid. Returns whether anything changed.
    pub(crate) fn set_column_widths(&mut self, widths: Option<&[u16]>) -> bool {
        let Some(table) = self.table_mut() else {
            return false;
        };
        let before = table.widths.clone();
        table.set_widths(widths);
        let changed = table.widths != before;
        if changed {
            self.mark_dirty();
        }
        changed
    }

    /// Aligns `columns` (justified is left). Returns whether anything
    /// changed.
    pub(crate) fn set_column_align(&mut self, columns: Range<usize>, align: Alignment) -> bool {
        let Some(table) = self.table_mut() else {
            return false;
        };
        let before = table.aligns.clone();
        table.set_align(columns, align);
        let changed = table.aligns != before;
        if changed {
            self.mark_dirty();
        }
        changed
    }

    /// Turns the header row on or off. Returns whether anything changed.
    pub(crate) fn set_header(&mut self, header: bool) -> bool {
        let Some(table) = self.table_mut() else {
            return false;
        };
        let changed = table.header != header;
        table.set_header(header);
        if changed {
            self.mark_dirty();
        }
        changed
    }

    /// Puts `grid` (rows of cells, each what a block holds) into the table
    /// **without removing anything**, which is what a put of Vim's does
    /// with cells (a register of pieces of several cells, or of a
    /// rectangle): the first cell of `grid` with text, in reading order,
    /// goes in at `offset` of the cell `at` (a byte offset inside that
    /// cell's text), and every later cell with text goes in **at the start**
    /// of the cell that lies from `at` as it lies from that first one in
    /// `grid`, before what that cell holds. (As in Vim, where each later
    /// line of a characterwise register begins a line and the rest of the
    /// line the put started in follows the last one: a cell is never split
    /// or joined, so the text after `offset` stays in its cell and each
    /// other cell's text follows what goes into it. So a put of what a
    /// motion deleted across cells, at the place it was deleted from, puts
    /// every piece back where it was.) The table grows by rows and columns
    /// to take every cell; past the limits, or left of the first column,
    /// the cells that come to one cell are joined with a space between, as
    /// in [`Block::fill_cells`], so nothing is dropped. Empty cells of
    /// `grid` put nothing. Returns the cell and the offset in it where the
    /// text put ends (the end of the last cell put, in reading order), or
    /// `None` when `grid` holds no text (and nothing changed).
    pub(crate) fn insert_cells(
        &mut self,
        at: Cell,
        offset: usize,
        grid: Vec<Vec<Block>>,
    ) -> Option<(Cell, usize)> {
        if !self.kind.is_table() {
            return None;
        }
        let incoming: Vec<(usize, usize, Piece)> = grid
            .iter()
            .enumerate()
            .flat_map(|(i, row)| {
                row.iter()
                    .enumerate()
                    .map(move |(j, b)| (i, j, Piece::of(b)))
            })
            .filter(|(_, _, piece)| !piece.is_empty())
            .collect();
        let &(first_row, first_column, _) = incoming.first()?;
        let at = Cell::new(
            at.row.min(self.row_count() - 1),
            at.column.min(self.column_count() - 1),
        );
        // Where each cell goes, before the limits: rows from the caret's
        // row down (no cell with text lies above the first one), columns
        // as in `grid`, never left of the first.
        let place = |i: usize, j: usize| {
            let row = at.row + (i - first_row);
            let column = (at.column + j).saturating_sub(first_column);
            (row, column)
        };
        let (want_rows, want_columns) = incoming
            .iter()
            .map(|(i, j, _)| place(*i, *j))
            .fold((0, 0), |(r, c), (i, j)| (r.max(i + 1), c.max(j + 1)));
        if want_columns > self.column_count() {
            let more = want_columns - self.column_count();
            self.insert_columns(self.column_count(), more);
        }
        if want_rows > self.row_count() {
            let more = want_rows - self.row_count();
            self.insert_rows(self.row_count(), more);
        }
        let (rows, columns) = (self.row_count(), self.column_count());
        // The pieces that come to each cell, joined in reading order.
        let mut put: Vec<(Cell, Piece)> = Vec::new();
        for (i, j, piece) in incoming {
            let (r, c) = place(i, j);
            let cell = Cell::new(r.min(rows - 1), c.min(columns - 1));
            match put.iter_mut().find(|(c, _)| *c == cell) {
                Some((_, joined)) => joined.join(piece),
                None => put.push((cell, piece)),
            }
        }
        let mut cells = self.pieces();
        let mut end = None;
        for (cell, piece) in put {
            let target = &mut cells[cell.row][cell.column];
            let from = if cell == at {
                offset.min(target.text.len())
            } else {
                0
            };
            target.insert(from, &piece);
            let here = (cell, from + piece.text.len());
            if end.is_none_or(|(c, _): (Cell, usize)| (cell.row, cell.column) >= (c.row, c.column))
            {
                end = Some(here);
            }
        }
        self.compose(cells);
        end
    }

    /// Puts `grid` (rows of cells, each what a block holds) into the table
    /// from `at` to the right and down, replacing what those cells hold,
    /// and grows the table by rows and columns to take it all. Past the
    /// limits what does not fit is joined into the last column (of its
    /// row) or the last row (of its column) with a space between. Returns
    /// false when something had to be joined so, true when everything
    /// found a cell of its own.
    pub(crate) fn fill_cells(&mut self, at: Cell, grid: Vec<Vec<Block>>) -> bool {
        if !self.kind.is_table() || grid.is_empty() {
            return true;
        }
        let incoming: Vec<Vec<Piece>> = grid
            .iter()
            .map(|row| row.iter().map(Piece::of).collect())
            .collect();
        let rows_now = self.row_count();
        let at = Cell::new(
            at.row.min(rows_now - 1),
            at.column.min(self.column_count() - 1),
        );
        let wide = incoming.iter().map(Vec::len).max().unwrap_or(0);
        let mut fitted = true;
        let want_columns = at.column + wide;
        if want_columns > self.column_count() {
            let more = want_columns - self.column_count();
            if self.insert_columns(self.column_count(), more) < more {
                fitted = false;
            }
        }
        let want_rows = at.row + incoming.len();
        if want_rows > self.row_count() {
            let more = want_rows - self.row_count();
            if self.insert_rows(self.row_count(), more) < more {
                fitted = false;
            }
        }
        let columns = self.column_count();
        let rows = self.row_count();
        let mut cells = self.pieces();
        for (i, row) in incoming.into_iter().enumerate() {
            let r = (at.row + i).min(rows - 1);
            let past_rows = at.row + i >= rows;
            for (j, piece) in row.into_iter().enumerate() {
                let c = (at.column + j).min(columns - 1);
                let past_columns = at.column + j >= columns;
                if past_rows || past_columns {
                    cells[r][c].join(piece);
                } else {
                    cells[r][c] = piece;
                }
            }
        }
        self.compose(cells);
        fitted
    }
}
