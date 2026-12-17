//! Reading the document the way Vim reads a buffer.
//!
//! The document is seen as a sequence of *cells*. Every grapheme of a
//! block's text is a cell; a soft line break (`\n` inside a block) is a
//! newline cell; and the end of every block (offset `len`) is a newline cell
//! too, as if each block ended with a line break. A void block (divider,
//! page break) is an empty line: one newline cell at offset 0.
//!
//! A *hard line* is the text between two newline cells: a whole block, or a
//! segment between soft line breaks. A *line unit* is what linewise commands
//! count: a whole block, except inside a code block, where every hard line
//! is a unit.
//!
//! **A table** (`docs/tables-design.md`, 3.10) is one block whose text holds
//! its cells with a separator between two cells of a row and another between
//! two rows. The separator is a newline cell, as a soft line break is: the
//! hard lines of a table are the lines of its cells, so `0`, `$`, `w`, `J`
//! and the rest stay in a cell, and a line unit is a line of a cell, as in a
//! code block. A separator is never a cell the Normal-mode caret stands on.
//! What a linewise command makes of a range that touches a table is
//! [`Lines`].

use std::ops::Range;

use innerword_core::table::is_separator;
use innerword_core::{Cell, CellRect, Document, Position, TextRange, text};

/// The text of block `b`.
pub(crate) fn text_of(doc: &Document, b: usize) -> &str {
    doc.blocks()[b].text()
}

/// Length of block `b` in bytes.
pub(crate) fn len_of(doc: &Document, b: usize) -> usize {
    doc.blocks()[b].len()
}

/// The grapheme boundary after `o` (ASCII fast path).
pub(crate) fn next_boundary(t: &str, o: usize) -> usize {
    let b = t.as_bytes();
    if o + 1 < b.len() && b[o] < 0x80 && b[o + 1] < 0x80 {
        return o + 1;
    }
    text::next_grapheme_boundary(t, o)
}

/// The grapheme boundary before `o` (ASCII fast path).
pub(crate) fn prev_boundary(t: &str, o: usize) -> usize {
    let b = t.as_bytes();
    if o >= 2 && o <= b.len() && b[o - 1] < 0x80 && b[o - 2] < 0x80 {
        return o - 1;
    }
    text::prev_grapheme_boundary(t, o)
}

/// Start of the hard line containing `p`.
pub(crate) fn line_start(doc: &Document, p: Position) -> usize {
    text::line_start(text_of(doc, p.block), p.offset)
}

/// End of the hard line containing `p` (the offset of its newline cell).
pub(crate) fn line_end(doc: &Document, p: Position) -> usize {
    text::line_end(text_of(doc, p.block), p.offset)
}

/// Whether `a` and `b` are on the same hard line.
pub(crate) fn same_line(doc: &Document, a: Position, b: Position) -> bool {
    a.block == b.block && line_start(doc, a) == line_start(doc, b)
}

/// Whether the cell at `p` is a newline cell: the end of the block, a soft
/// line break or, in a table, a separator (the end of a cell's line).
pub(crate) fn is_newline(doc: &Document, p: Position) -> bool {
    let t = text_of(doc, p.block);
    p.offset >= t.len() || matches!(t.as_bytes()[p.offset], b'\n' | 0x1E | 0x1F)
}

/// Whether `t` holds a line edge: a line break, or a separator of a table.
pub(crate) fn has_line_edge(t: &str) -> bool {
    t.bytes().any(|b| matches!(b, b'\n' | 0x1E | 0x1F))
}

/// Whether block `b` is a table.
pub(crate) fn is_table(doc: &Document, b: usize) -> bool {
    doc.blocks()[b].kind().is_table()
}

/// Whether `p` is the single cell of an empty hard line.
pub(crate) fn is_empty_line(doc: &Document, p: Position) -> bool {
    is_newline(doc, p) && line_start(doc, p) == p.offset
}

/// Whether `p` is the first cell of its hard line.
pub(crate) fn at_line_start(doc: &Document, p: Position) -> bool {
    line_start(doc, p) == p.offset
}

/// The cell after `p`, crossing into the next block; `None` at the end of
/// the document.
pub(crate) fn next_cell(doc: &Document, p: Position) -> Option<Position> {
    let t = text_of(doc, p.block);
    if p.offset < t.len() {
        Some(Position::new(p.block, next_boundary(t, p.offset)))
    } else if p.block + 1 < doc.block_count() {
        Some(Position::new(p.block + 1, 0))
    } else {
        None
    }
}

/// The cell before `p`, crossing into the previous block; `None` at the
/// start of the document.
pub(crate) fn prev_cell(doc: &Document, p: Position) -> Option<Position> {
    if p.offset > 0 {
        Some(Position::new(
            p.block,
            prev_boundary(text_of(doc, p.block), p.offset),
        ))
    } else if p.block > 0 {
        Some(Position::new(p.block - 1, len_of(doc, p.block - 1)))
    } else {
        None
    }
}

/// The end (exclusive) of the cell at `p`: the next grapheme boundary, or
/// `p` itself on a newline cell.
pub(crate) fn cell_end(doc: &Document, p: Position) -> Position {
    if is_newline(doc, p) {
        p
    } else {
        Position::new(p.block, next_boundary(text_of(doc, p.block), p.offset))
    }
}

/// The grapheme at `p` (empty on a newline cell).
pub(crate) fn grapheme_at(doc: &Document, p: Position) -> &str {
    if is_newline(doc, p) {
        return "";
    }
    let t = text_of(doc, p.block);
    &t[p.offset..next_boundary(t, p.offset)]
}

/// The offset of the last character cell of the hard line `ls..le` (`ls`
/// when the line is empty).
pub(crate) fn last_char(doc: &Document, block: usize, ls: usize, le: usize) -> usize {
    if le > ls {
        prev_boundary(text_of(doc, block), le)
    } else {
        ls
    }
}

/// Where a Normal-mode caret may rest for `p`: on a character, never on the
/// newline cell of a non-empty hard line.
pub(crate) fn clamp_normal(doc: &Document, p: Position) -> Position {
    let p = doc.clamp_position(p);
    if is_newline(doc, p) {
        let ls = line_start(doc, p);
        if p.offset > ls {
            return Position::new(p.block, prev_boundary(text_of(doc, p.block), p.offset));
        }
    }
    p
}

fn is_blank_char(c: char) -> bool {
    c != '\n' && c.is_whitespace()
}

/// The first non-blank offset of the hard line starting at `ls` (its end
/// when the line is blank).
pub(crate) fn first_non_blank(doc: &Document, block: usize, ls: usize) -> usize {
    let t = text_of(doc, block);
    let ls = ls.min(t.len());
    for (i, c) in t[ls..].char_indices() {
        if !is_blank_char(c) {
            return ls + i;
        }
    }
    t.len()
}

/// The offset of the last non-blank cell of the hard line `ls..le` (`ls`
/// when there is none).
pub(crate) fn last_non_blank(doc: &Document, block: usize, ls: usize, le: usize) -> usize {
    let t = text_of(doc, block);
    let trimmed = t[ls..le].trim_end_matches(is_blank_char);
    if trimmed.is_empty() {
        ls
    } else {
        prev_boundary(t, ls + trimmed.len())
    }
}

/// Number of graphemes between `from` and `to` in block text `t`.
pub(crate) fn graphemes_between(t: &str, from: usize, to: usize) -> usize {
    if from >= to {
        return 0;
    }
    text::grapheme_count(&t[from..to])
}

/// The offset `n` graphemes after `from` in `t`, not past `limit`.
pub(crate) fn advance_graphemes(t: &str, from: usize, n: usize, limit: usize) -> usize {
    let mut o = from;
    for _ in 0..n {
        if o >= limit {
            break;
        }
        o = next_boundary(t, o);
    }
    o.min(limit)
}

// ----- character classes ---------------------------------------------------------------

/// Vim's character classes for word motions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// White space and newline cells.
    Blank,
    /// Punctuation and symbols.
    Punct,
    /// Letters, digits, underscore.
    Word,
    /// Han ideographs.
    Han,
    /// Hiragana.
    Hiragana,
    /// Katakana.
    Katakana,
    /// Hangul.
    Hangul,
    /// Emoji and pictographs.
    Emoji,
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '\u{2019}'
}

fn class_of_char(c: char) -> Class {
    if c.is_whitespace() {
        return Class::Blank;
    }
    match c as u32 {
        0x3040..=0x309F => Class::Hiragana,
        0x30A0..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => Class::Katakana,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF => Class::Han,
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => Class::Hangul,
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x231A..=0x23FF | 0x2B50 | 0x2B55 => Class::Emoji,
        _ if c.is_alphanumeric() || c == '_' => Class::Word,
        // Combining marks that start a cell (rare) go with words.
        0x0300..=0x036F => Class::Word,
        _ => Class::Punct,
    }
}

/// Options that change how text is classified.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClassOpts {
    /// `W`, `B`, `E`: every non-blank is one class.
    pub big: bool,
    /// An apostrophe between two letters belongs to the word.
    pub apostrophe: bool,
}

/// The class of the cell at `p`.
pub(crate) fn class_at(doc: &Document, p: Position, o: ClassOpts) -> Class {
    let t = text_of(doc, p.block);
    if p.offset >= t.len() {
        return Class::Blank;
    }
    let Some(c) = t[p.offset..].chars().next() else {
        return Class::Blank;
    };
    if c == '\n' || is_separator(c) {
        return Class::Blank;
    }
    let mut class = class_of_char(c);
    if class == Class::Punct && o.apostrophe && is_apostrophe(c) {
        let before = t[..p.offset].chars().next_back();
        let after = t[p.offset + c.len_utf8()..].chars().next();
        if before.is_some_and(char::is_alphanumeric) && after.is_some_and(char::is_alphanumeric) {
            class = Class::Word;
        }
    }
    if o.big && class != Class::Blank {
        return Class::Word;
    }
    class
}

// ----- line units ------------------------------------------------------------------------

/// What linewise commands count: a whole block, or one hard line of a code
/// block. `start..end` is the byte range of the unit's text in its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unit {
    pub block: usize,
    pub start: usize,
    pub end: usize,
}

impl Unit {
    /// The first position of the unit.
    pub fn start_pos(&self) -> Position {
        Position::new(self.block, self.start)
    }
}

fn is_code(doc: &Document, b: usize) -> bool {
    doc.blocks()[b].kind().is_code()
}

/// Whether the lines of block `b` are units of their own: a code block's
/// and a table's (a cell's).
fn has_line_units(doc: &Document, b: usize) -> bool {
    let kind = doc.blocks()[b].kind();
    kind.is_code() || kind.is_table()
}

/// The unit containing `p`.
pub(crate) fn unit_at(doc: &Document, p: Position) -> Unit {
    let p = doc.clamp_position(p);
    if has_line_units(doc, p.block) {
        Unit {
            block: p.block,
            start: line_start(doc, p),
            end: line_end(doc, p),
        }
    } else {
        Unit {
            block: p.block,
            start: 0,
            end: len_of(doc, p.block),
        }
    }
}

/// The unit after `u`.
pub(crate) fn unit_next(doc: &Document, u: Unit) -> Option<Unit> {
    if u.end < len_of(doc, u.block) {
        return Some(unit_at(doc, Position::new(u.block, u.end + 1)));
    }
    if u.block + 1 < doc.block_count() {
        return Some(unit_at(doc, Position::new(u.block + 1, 0)));
    }
    None
}

/// The unit before `u`.
pub(crate) fn unit_prev(doc: &Document, u: Unit) -> Option<Unit> {
    if u.start > 0 {
        return Some(unit_at(doc, Position::new(u.block, u.start - 1)));
    }
    if u.block > 0 {
        let b = u.block - 1;
        return Some(unit_at(doc, Position::new(b, len_of(doc, b))));
    }
    None
}

/// The unit `n` units after (negative: before) `u`, clamped to the
/// document.
pub(crate) fn unit_offset(doc: &Document, u: Unit, n: isize) -> Unit {
    let mut cur = u;
    for _ in 0..n.unsigned_abs() {
        let next = if n > 0 {
            unit_next(doc, cur)
        } else {
            unit_prev(doc, cur)
        };
        match next {
            Some(x) => cur = x,
            None => break,
        }
    }
    cur
}

/// The line `j` (`down`) or `k` goes to from the place `p` in a table, by
/// the table's grid (3.2): the next (previous) line of the same cell, else
/// the first line of the cell below (the last line of the cell above), and
/// past the table's edge the line unit beside it. `None` at the edge of the
/// document, or when `p` is not in a table.
pub(crate) fn grid_line_step(doc: &Document, p: Position, down: bool) -> Option<Position> {
    let p = doc.clamp_position(p);
    let blk = &doc.blocks()[p.block];
    let (cell, range) = blk.cell_at(p.offset)?;
    let u = unit_at(doc, p);
    if down {
        if u.end < range.end {
            return Some(Position::new(p.block, u.end + 1));
        }
        if let Some(r) = blk.cell_range(Cell::new(cell.row + 1, cell.column)) {
            return Some(Position::new(p.block, r.start));
        }
        let last = unit_at(doc, Position::new(p.block, len_of(doc, p.block)));
        unit_next(doc, last).map(|n| n.start_pos())
    } else {
        if u.start > range.start {
            return Some(unit_at(doc, Position::new(p.block, u.start - 1)).start_pos());
        }
        if cell.row > 0
            && let Some(r) = blk.cell_range(Cell::new(cell.row - 1, cell.column))
        {
            return Some(unit_at(doc, Position::new(p.block, r.end)).start_pos());
        }
        unit_prev(doc, unit_at(doc, Position::new(p.block, 0))).map(|n| n.start_pos())
    }
}

/// The first non-blank position of a unit (of its first hard line).
///
/// On a line of nothing but blanks this is its last character, as in Vim.
pub(crate) fn unit_first_non_blank(doc: &Document, u: Unit) -> Position {
    Position::new(u.block, first_non_blank_cell(doc, u.block, u.start))
}

/// The offset of the first non-blank character of the hard line starting
/// at `ls`; the last character when the line holds only blanks (the cursor
/// never rests after the end of a line), `ls` when it is empty.
pub(crate) fn first_non_blank_cell(doc: &Document, block: usize, ls: usize) -> usize {
    let le = line_end(doc, Position::new(block, ls));
    let o = first_non_blank(doc, block, ls);
    if o >= le {
        last_char(doc, block, ls, le)
    } else {
        o
    }
}

/// A linewise range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Lines {
    /// Whole blocks. A table among them (a range that starts above it and
    /// ends below it) is taken whole, as any block is.
    Blocks(Range<usize>),
    /// Hard lines `start..end` (byte range from the start of the first line
    /// to the end of the last, without its line break) inside one code
    /// block; possibly all of them.
    Code {
        block: usize,
        start: usize,
        end: usize,
    },
    /// Hard lines `start..end` inside one cell of a table; possibly all of
    /// them. Never a separator in the range.
    Cell {
        block: usize,
        start: usize,
        end: usize,
    },
    /// Whole cells, both ends in one table and in different cells: the
    /// rectangle between the two cells (3.5's rectangle), or, when `reading`
    /// names the two cells (a count or a motion walked the lines in reading
    /// order, over more than a row), the cells from the first to the last in
    /// reading order, so that what was counted is what changes.
    Cells {
        block: usize,
        rect: CellRect,
        reading: Option<(Cell, Cell)>,
    },
    /// A range with one end in a table and the other outside it (or ends
    /// in two tables): the whole blocks it covers outside the tables, and
    /// the rows of each table it covers, from the inside end to the table's
    /// edge. It never takes a table whole: a delete empties the rows.
    Mixed {
        /// The whole blocks outside the partly covered tables.
        blocks: Range<usize>,
        /// The tables at the ends of the range with the rows each covers,
        /// in the document's order.
        tables: Vec<(usize, Range<usize>)>,
    },
}

/// The cells of `rect` of the table `block`, in reading order, empty
/// cells included.
pub(crate) fn rect_cells(doc: &Document, block: usize, rect: &CellRect) -> Vec<Range<usize>> {
    doc.blocks()[block]
        .cells()
        .filter(|(c, _)| rect.contains(*c))
        .map(|(_, r)| r)
        .collect()
}

/// The cells a [`Lines::Cells`] covers, in reading order, empty ones
/// included.
pub(crate) fn lines_cells(
    doc: &Document,
    block: usize,
    rect: &CellRect,
    reading: &Option<(Cell, Cell)>,
) -> Vec<Range<usize>> {
    match reading {
        None => rect_cells(doc, block, rect),
        Some((from, to)) => doc.blocks()[block]
            .cells()
            .filter(|(c, _)| from <= c && c <= to)
            .map(|(_, r)| r)
            .collect(),
    }
}

/// The cells of the rows `rows` of the table `block`, in reading order.
pub(crate) fn row_cells(doc: &Document, block: usize, rows: &Range<usize>) -> Vec<Range<usize>> {
    doc.blocks()[block]
        .cells()
        .filter(|(c, _)| rows.contains(&c.row))
        .map(|(_, r)| r)
        .collect()
}

/// The number of hard lines in `text`.
fn lines_in(text: &str) -> usize {
    text.matches('\n').count() + 1
}

impl Lines {
    /// The first position of the range.
    pub fn start(&self, doc: &Document) -> Position {
        match self {
            Lines::Blocks(r) => Position::new(r.start, 0),
            Lines::Code { block, start, .. } | Lines::Cell { block, start, .. } => {
                Position::new(*block, *start)
            }
            Lines::Cells {
                block,
                rect,
                reading,
            } => {
                let first = lines_cells(doc, *block, rect, reading)
                    .first()
                    .map_or(0, |r| r.start);
                Position::new(*block, first)
            }
            Lines::Mixed { blocks, tables } => {
                let table = tables.iter().filter_map(|(t, rows)| {
                    let first = row_cells(doc, *t, rows).first().map(|r| r.start)?;
                    Some(Position::new(*t, first))
                });
                let blocks = (!blocks.is_empty()).then(|| Position::new(blocks.start, 0));
                table.chain(blocks).min().unwrap_or(Position::ZERO)
            }
        }
    }

    /// The last position of the range: the end of its last line.
    pub fn end(&self, doc: &Document) -> Position {
        match self {
            Lines::Blocks(r) => Position::new(r.end - 1, len_of(doc, r.end - 1)),
            Lines::Code { block, end, .. } | Lines::Cell { block, end, .. } => {
                Position::new(*block, *end)
            }
            Lines::Cells {
                block,
                rect,
                reading,
            } => {
                let last = lines_cells(doc, *block, rect, reading)
                    .last()
                    .map_or(0, |r| r.end);
                Position::new(*block, last)
            }
            Lines::Mixed { blocks, tables } => {
                let table = tables.iter().filter_map(|(t, rows)| {
                    let last = row_cells(doc, *t, rows).last().map(|r| r.end)?;
                    Some(Position::new(*t, last))
                });
                let blocks = (!blocks.is_empty())
                    .then(|| Position::new(blocks.end - 1, len_of(doc, blocks.end - 1)));
                table.chain(blocks).max().unwrap_or(Position::ZERO)
            }
        }
    }

    /// Number of line units covered.
    pub fn count(&self, doc: &Document) -> usize {
        match self {
            Lines::Blocks(r) => r.len(),
            Lines::Code { block, start, end } | Lines::Cell { block, start, end } => {
                lines_in(&text_of(doc, *block)[*start..*end])
            }
            Lines::Cells {
                block,
                rect,
                reading,
            } => lines_cells(doc, *block, rect, reading)
                .into_iter()
                .map(|r| lines_in(&text_of(doc, *block)[r]))
                .sum(),
            Lines::Mixed { blocks, tables } => {
                blocks.len()
                    + tables
                        .iter()
                        .flat_map(|(t, rows)| {
                            row_cells(doc, *t, rows)
                                .into_iter()
                                .map(|r| lines_in(&text_of(doc, *t)[r]))
                        })
                        .sum::<usize>()
            }
        }
    }
}

/// The linewise range covering the units of `a` and `b` and everything
/// between them.
///
/// In a table the units are the lines of its cells: both ends on lines of
/// one cell are [`Lines::Cell`], in two cells of one table [`Lines::Cells`],
/// and one end in a table with the other outside it [`Lines::Mixed`]. Only a
/// range with both ends outside a table takes it whole, as
/// [`Lines::Blocks`].
pub(crate) fn lines_between(doc: &Document, a: Position, b: Position) -> Lines {
    lines_between_as(doc, a, b, false)
}

/// [`lines_between`] for a range a count or a motion made by walking the
/// line units in reading order: in a table, ends in two rows make the cells
/// from the first to the last in reading order, not the rectangle (a Visual
/// Line selection is the rectangle of 3.5; a count of `dd` is what it
/// counted).
pub(crate) fn lines_walked(doc: &Document, a: Position, b: Position) -> Lines {
    lines_between_as(doc, a, b, true)
}

fn lines_between_as(doc: &Document, a: Position, b: Position, walked: bool) -> Lines {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    let a = doc.clamp_position(a);
    let b = doc.clamp_position(b);
    let (ta, tb) = (is_table(doc, a.block), is_table(doc, b.block));
    if a.block == b.block && ta {
        let blk = &doc.blocks()[a.block];
        let cell_of = |p: Position| blk.cell_at(p.offset).map(|(c, _)| c);
        return match (cell_of(a), cell_of(b)) {
            (Some(ca), Some(cb)) if ca != cb => Lines::Cells {
                block: a.block,
                rect: CellRect::spanning(ca, cb),
                reading: (walked && ca.row != cb.row).then_some((ca, cb)),
            },
            _ => Lines::Cell {
                block: a.block,
                start: line_start(doc, a),
                end: line_end(doc, b),
            },
        };
    }
    if ta || tb {
        let row_of = |p: Position| {
            doc.blocks()[p.block]
                .cell_at(p.offset)
                .map_or(0, |(c, _)| c.row)
        };
        let mut tables = Vec::new();
        let mut first = a.block;
        let mut last = b.block + 1;
        if ta {
            let rows = doc.blocks()[a.block].row_count();
            tables.push((a.block, row_of(a)..rows));
            first = a.block + 1;
        }
        if tb {
            tables.push((b.block, 0..row_of(b) + 1));
            last = b.block;
        }
        return Lines::Mixed {
            blocks: first..last.max(first),
            tables,
        };
    }
    if a.block == b.block && is_code(doc, a.block) {
        return Lines::Code {
            block: a.block,
            start: line_start(doc, a),
            end: line_end(doc, b),
        };
    }
    Lines::Blocks(a.block..b.block + 1)
}

/// The linewise range of the whole blocks `r`: [`Lines::Blocks`], except
/// that a table at an end of it is never taken whole (see [`lines_between`]).
pub(crate) fn lines_of_blocks(doc: &Document, r: Range<usize>) -> Lines {
    let last = r.end - 1;
    if is_table(doc, r.start) || is_table(doc, last) {
        lines_between(
            doc,
            Position::new(r.start, 0),
            Position::new(last, len_of(doc, last)),
        )
    } else {
        Lines::Blocks(r)
    }
}

/// What the range `from..to` of block `block` covers of a table's cells
/// when the range's two ends are `s` and `e` (the ends of a longer range):
/// the same rule as the editor's selection (3.4, 3.5), whole cells in
/// reading order. Used by commands that change text cell by cell.
fn table_pieces(doc: &Document, s: Position, e: Position, block: usize) -> Vec<Range<usize>> {
    #[derive(PartialEq)]
    enum End {
        Before,
        Inside(usize),
        After,
    }
    let blk = &doc.blocks()[block];
    let len = blk.len();
    let end_of = |offset: usize, is_start: bool| {
        if offset == 0 && len == 0 {
            return if is_start { End::After } else { End::Before };
        }
        if offset == 0 {
            return End::Before;
        }
        if offset >= len {
            return End::After;
        }
        End::Inside(blk.cell_at(offset).map_or(0, |(c, _)| c.row))
    };
    let rows = blk.row_count();
    let non_empty = |cells: Vec<Range<usize>>| -> Vec<Range<usize>> {
        cells.into_iter().filter(|r| !r.is_empty()).collect()
    };
    if s.block == e.block {
        let (Some((a, _)), Some((z, _))) = (blk.cell_at(s.offset), blk.cell_at(e.offset)) else {
            return Vec::new();
        };
        return if a == z {
            blk.cell_pieces(s.offset..e.offset)
        } else {
            non_empty(rect_cells(doc, block, &CellRect::spanning(a, z)))
        };
    }
    let rows_range = if block == s.block {
        match end_of(s.offset, true) {
            End::Before => 0..rows,
            End::After => return Vec::new(),
            End::Inside(row) => row..rows,
        }
    } else if block == e.block {
        match end_of(e.offset, false) {
            End::Before => return Vec::new(),
            End::After => 0..rows,
            End::Inside(row) => 0..row + 1,
        }
    } else {
        0..rows
    };
    non_empty(row_cells(doc, block, &rows_range))
}

/// The parts of the text the range covers, block by block: a block's text
/// between the ends, and in a table the cells the range covers, whole
/// (never a separator, never an empty piece). The pieces a case change or
/// `r` goes over one at a time.
pub(crate) fn range_pieces(doc: &Document, r: TextRange) -> Vec<(usize, Range<usize>)> {
    let mut out = Vec::new();
    for b in r.start.block..=r.end.block {
        if is_table(doc, b) {
            out.extend(
                table_pieces(doc, r.start, r.end, b)
                    .into_iter()
                    .map(|p| (b, p)),
            );
            continue;
        }
        let from = if b == r.start.block {
            r.start.offset
        } else {
            0
        };
        let to = if b == r.end.block {
            r.end.offset
        } else {
            len_of(doc, b)
        };
        if from < to {
            out.push((b, from..to));
        }
    }
    out
}

/// Whether the characterwise range `r` (a motion's or a text object's)
/// reaches into a table and is not inside one cell of it: an end in a table
/// and the other end in another cell, another block or another table.
/// Such a range goes by [`motion_pieces`] (see `Vim::delete_by_pieces`).
pub(crate) fn crosses_a_cell_edge(doc: &Document, r: TextRange) -> bool {
    let (s, e) = (doc.clamp_position(r.start), doc.clamp_position(r.end));
    let (st, et) = (is_table(doc, s.block), is_table(doc, e.block));
    if !st && !et {
        return false;
    }
    if s.block != e.block {
        return true;
    }
    let blk = &doc.blocks()[s.block];
    blk.cell_at(s.offset).map(|(c, _)| c) != blk.cell_at(e.offset).map(|(c, _)| c)
}

/// The text a characterwise range of a motion or a text object covers,
/// block by block: in a table the covered part of each cell
/// (`Block::cell_pieces`: never a separator, never text before the range's
/// start or after its end), in any other block the text between the ends.
/// Empty pieces are left out. Unlike [`range_pieces`] (a Visual selection,
/// which covers 3.5's rectangle of whole cells), only what the range names.
pub(crate) fn motion_pieces(doc: &Document, r: TextRange) -> Vec<(usize, Range<usize>)> {
    let (s, e) = (doc.clamp_position(r.start), doc.clamp_position(r.end));
    let mut out = Vec::new();
    for b in s.block..=e.block {
        let from = if b == s.block { s.offset } else { 0 };
        let to = if b == e.block {
            e.offset
        } else {
            len_of(doc, b)
        };
        if from >= to {
            continue;
        }
        if is_table(doc, b) {
            out.extend(
                doc.blocks()[b]
                    .cell_pieces(from..to)
                    .into_iter()
                    .map(|p| (b, p)),
            );
        } else {
            out.push((b, from..to));
        }
    }
    out
}

/// The text pieces of `lines`, block by block: the text of the lines of
/// code and cells, whole blocks (a table among them by its cells), and
/// the cells of the covered rows. Empty pieces are left out.
pub(crate) fn lines_pieces(doc: &Document, lines: &Lines) -> Vec<(usize, Range<usize>)> {
    let mut out = Vec::new();
    let whole = |b: usize, out: &mut Vec<(usize, Range<usize>)>| {
        if is_table(doc, b) {
            let all = 0..doc.blocks()[b].row_count();
            out.extend(
                row_cells(doc, b, &all)
                    .into_iter()
                    .filter(|r| !r.is_empty())
                    .map(|r| (b, r)),
            );
        } else if len_of(doc, b) > 0 {
            out.push((b, 0..len_of(doc, b)));
        }
    };
    match lines {
        Lines::Blocks(r) => {
            for b in r.clone() {
                whole(b, &mut out);
            }
        }
        Lines::Code { block, start, end } | Lines::Cell { block, start, end } => {
            if start < end {
                out.push((*block, *start..*end));
            }
        }
        Lines::Cells {
            block,
            rect,
            reading,
        } => out.extend(
            lines_cells(doc, *block, rect, reading)
                .into_iter()
                .filter(|r| !r.is_empty())
                .map(|r| (*block, r)),
        ),
        Lines::Mixed { blocks, tables } => {
            let mut items: Vec<(usize, Option<&Range<usize>>)> =
                blocks.clone().map(|b| (b, None)).collect();
            items.extend(tables.iter().map(|(t, rows)| (*t, Some(rows))));
            items.sort_by_key(|(b, _)| *b);
            for (b, rows) in items {
                match rows {
                    None => whole(b, &mut out),
                    Some(rows) => out.extend(
                        row_cells(doc, b, rows)
                            .into_iter()
                            .filter(|r| !r.is_empty())
                            .map(|r| (b, r)),
                    ),
                }
            }
        }
    }
    out
}

/// The three kinds of block for paragraph motions and objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockClass {
    /// A block with text.
    Text,
    /// A text block without text.
    Empty,
    /// A divider or page break.
    Void,
}

/// The paragraph class of block `b`.
pub(crate) fn block_class(doc: &Document, b: usize) -> BlockClass {
    let blk = &doc.blocks()[b];
    if blk.is_void() {
        BlockClass::Void
    } else if blk.is_empty() {
        BlockClass::Empty
    } else {
        BlockClass::Text
    }
}
