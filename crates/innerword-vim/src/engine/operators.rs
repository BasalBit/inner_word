//! Operators and the other commands that change text.

use std::ops::Range;

use innerword_core::{
    Block, BlockKind, Cell, Fragment, InlineAttrs, InlineStyle, Position, TextRange,
};

use crate::buf::{self, Lines};
use crate::register::RegisterContent;
use crate::textobj::Target;

use super::insert::MAX_REPEAT;
use super::marks::PlaceMark;
use super::{Cx, Operator, Vim};

/// How a case operator maps text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaseMode {
    Lower,
    Upper,
    Toggle,
}

/// The upper-case form of one character. Vim maps character to character:
/// `ß` becomes the capital sharp s, and a character whose upper case is
/// several characters stays as it is. That also keeps every character's
/// formatting and comment anchors in place.
fn upper_char(c: char) -> char {
    if c == 'ß' {
        return 'ẞ';
    }
    let mut it = c.to_uppercase();
    match (it.next(), it.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

fn lower_char(c: char) -> char {
    let mut it = c.to_lowercase();
    match (it.next(), it.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

fn map_case(s: &str, mode: CaseMode) -> String {
    s.chars()
        .map(|c| match mode {
            CaseMode::Lower => lower_char(c),
            CaseMode::Upper => upper_char(c),
            CaseMode::Toggle => {
                if c.is_lowercase() {
                    upper_char(c)
                } else if c.is_uppercase() {
                    lower_char(c)
                } else {
                    c
                }
            }
        })
        .collect()
}

/// A fragment holding the hard lines `range` of code block `block`.
fn code_fragment(cx: &Cx, block: usize, range: Range<usize>) -> Fragment {
    let b = &cx.ed.document().blocks()[block];
    Fragment::new(vec![
        Block::with_text(b.kind().clone(), &b.text()[range])
            .with_indent(b.indent())
            .with_alignment(b.alignment()),
    ])
}

/// A fragment holding the hard lines `range` of one cell of the table
/// `block`: one paragraph with their text and inline formatting, line
/// breaks between the lines.
fn cell_fragment(cx: &Cx, block: usize, range: Range<usize>) -> Fragment {
    if range.is_empty() {
        return Fragment::new(vec![Block::paragraph("")]);
    }
    cx.ed
        .document()
        .fragment(TextRange::in_block(block, range.start, range.end))
}

/// The rows `rows` of the table `block` as a table block of their own: its
/// columns, alignments and (when the rows start with the first) header, with
/// the cells' text and formatting.
fn table_of_rows(cx: &Cx, block: usize, rows: Range<usize>, keep: &dyn Fn(Cell) -> bool) -> Block {
    let blk = &cx.ed.document().blocks()[block];
    let Some(table) = blk.as_table() else {
        return blk.clone();
    };
    let table = table.clone().with_header(table.header() && rows.start == 0);
    let grid: Vec<Vec<Block>> = rows
        .map(|row| {
            (0..table.columns())
                .map(|column| {
                    let cell = Cell::new(row, column);
                    if keep(cell) {
                        blk.cell_content(cell)
                            .unwrap_or_else(|| Block::paragraph(""))
                    } else {
                        Block::paragraph("")
                    }
                })
                .collect()
        })
        .collect();
    // (Whole rows keep every column, so the widths stay as they are, and the
    // table's text size comes along, as in a copy of the same selection.)
    Block::table_with_cells(table, grid).with_text_size(blk.text_size())
}

/// The register of a linewise range that touches a table, as a copy of the
/// same selection would hold it (3.6): the rectangle of cells as a table, the
/// whole blocks of a mixed range with the table's rows as a table of their
/// own, in the document's order. Always whole blocks, never lines of a cell.
fn table_lines_fragment(cx: &Cx, lines: &Lines) -> Fragment {
    let doc = cx.ed.document();
    match lines {
        Lines::Cells {
            block,
            reading: Some((from, to)),
            ..
        } => {
            // Cells in reading order over several rows: the rows as a
            // table, with the cells that are not among them empty.
            let keep = |c: Cell| *from <= c && c <= *to;
            Fragment::new(vec![table_of_rows(cx, *block, from.row..to.row + 1, &keep)])
        }
        Lines::Cells { .. } => doc.fragment(TextRange::new(lines.start(doc), lines.end(doc))),
        Lines::Mixed { blocks, tables } => {
            let mut items: Vec<(usize, Option<&Range<usize>>)> =
                blocks.clone().map(|b| (b, None)).collect();
            items.extend(tables.iter().map(|(t, rows)| (*t, Some(rows))));
            items.sort_by_key(|(b, _)| *b);
            let blocks = items
                .into_iter()
                .map(|(b, rows)| match rows {
                    Some(rows) => table_of_rows(cx, b, rows.clone(), &|_| true),
                    None => doc.blocks()[b].clone(),
                })
                .collect();
            Fragment::new(blocks)
        }
        _ => Fragment::default(),
    }
}

/// The pieces `pieces` of cells of the table `block` (in reading order, each
/// inside one cell) as a table of their own: the rows from the first
/// piece's to the last's (in one row only the columns between them), each
/// covered cell holding its piece with its formatting, the others empty.
fn table_of_pieces(cx: &Cx, block: usize, pieces: &[Range<usize>]) -> Block {
    let doc = cx.ed.document();
    let blk = &doc.blocks()[block];
    let (Some(table), Some(first), Some(last)) = (blk.as_table(), pieces.first(), pieces.last())
    else {
        return Block::paragraph("");
    };
    let cell_of = |p: &Range<usize>| blk.cell_at(p.start).map_or(Cell::new(0, 0), |(c, _)| c);
    let (a, z) = (cell_of(first), cell_of(last));
    let columns = if a.row == z.row {
        a.column..z.column + 1
    } else {
        0..table.columns()
    };
    let content: Vec<(Cell, Block)> = pieces
        .iter()
        .map(|p| {
            let piece = doc
                .fragment(TextRange::in_block(block, p.start, p.end))
                .blocks()
                .first()
                .cloned()
                .unwrap_or_else(|| Block::paragraph(""));
            (cell_of(p), piece)
        })
        .collect();
    let grid: Vec<Vec<Block>> = (a.row..z.row + 1)
        .map(|row| {
            columns
                .clone()
                .map(|column| {
                    content
                        .iter()
                        .find(|(c, _)| *c == Cell::new(row, column))
                        .map_or_else(|| Block::paragraph(""), |(_, b)| b.clone())
                })
                .collect()
        })
        .collect();
    let mut out = innerword_core::Table::new(columns.len(), table.header() && a.row == 0);
    for (i, column) in columns.enumerate() {
        out = out.with_align(i, table.align(column));
    }
    Block::table_with_cells(out, grid).with_text_size(blk.text_size())
}

/// The register of a characterwise range that crosses a cell edge (see
/// [`Vim::delete_by_pieces`]): what it covers and nothing more. The covered
/// pieces of a table's cells as a table of their own, the text of the other
/// blocks at its ends, the blocks between them whole.
fn pieces_fragment(cx: &Cx, r: TextRange) -> Fragment {
    let doc = cx.ed.document();
    let (s, e) = (doc.clamp_position(r.start), doc.clamp_position(r.end));
    let mut blocks: Vec<Block> = Vec::new();
    for b in s.block..=e.block {
        let blk = &doc.blocks()[b];
        let from = if b == s.block { s.offset } else { 0 };
        let to = if b == e.block { e.offset } else { blk.len() };
        if blk.kind().is_table() {
            let pieces = blk.cell_pieces(from..to);
            if !pieces.is_empty() {
                blocks.push(table_of_pieces(cx, b, &pieces));
            }
        } else if b != s.block && b != e.block || (b == s.block && from == 0 && b != e.block) {
            blocks.extend(doc.block_fragment(b..b + 1).blocks().iter().cloned());
        } else if from < to {
            blocks.extend(
                doc.fragment(TextRange::in_block(b, from, to))
                    .blocks()
                    .iter()
                    .cloned(),
            );
        } else if !blk.is_void() {
            // An end with nothing of its block: the line break of a
            // multi-line register.
            blocks.push(Block::new(blk.kind().clone()));
        }
    }
    Fragment::new(blocks)
}

/// Empties the cells of `lines` (a rectangle, or the covered rows of
/// tables), last first, without a register, and returns where the first of
/// them is once the whole blocks of a mixed range are gone: the caret of a
/// delete and of a change.
fn empty_table_lines(cx: &mut Cx, lines: &Lines) -> Position {
    let doc = cx.ed.document();
    let mut cells: Vec<(usize, Range<usize>)> = Vec::new();
    let mut first = lines.start(doc);
    match lines {
        Lines::Cells {
            block,
            rect,
            reading,
        } => {
            cells.extend(
                buf::lines_cells(doc, *block, rect, reading)
                    .into_iter()
                    .map(|r| (*block, r)),
            );
        }
        Lines::Mixed { tables, .. } => {
            for (t, rows) in tables {
                cells.extend(buf::row_cells(doc, *t, rows).into_iter().map(|r| (*t, r)));
            }
        }
        _ => {}
    }
    cells.sort_by_key(|(b, r)| (*b, r.start));
    for (b, r) in cells.iter().rev() {
        if !r.is_empty() {
            cx.ed.set_caret(Position::new(*b, r.start));
            cx.ed.delete_range(TextRange::in_block(*b, r.start, r.end));
        }
    }
    if let Lines::Mixed { blocks, .. } = lines
        && !blocks.is_empty()
    {
        // The whole blocks go; what stood after them moves up.
        delete_blocks(cx, blocks);
        if first.block >= blocks.end {
            first.block -= blocks.len();
        } else if first.block >= blocks.start {
            first = Position::new(blocks.start, 0);
        }
    }
    cx.ed.document().clamp_position(first)
}

/// The pieces of `range` that one block selection each can cover exactly.
///
/// A selection that ends at offset 0 of a block does not touch that block,
/// so a block range ending with empty blocks cannot be selected as a whole:
/// the trailing empty blocks come one at a time (a caret in an empty block
/// does select it), last block first, followed by the rest.
fn selectable_pieces(cx: &Cx, range: &Range<usize>) -> Vec<Range<usize>> {
    let blocks = cx.ed.document().blocks();
    let mut end = range.end.min(blocks.len());
    let mut pieces = Vec::new();
    while end > range.start + 1 && blocks[end - 1].is_empty() && !blocks[end - 1].is_void() {
        pieces.push(end - 1..end);
        end -= 1;
    }
    pieces.push(range.start..end);
    pieces
}

/// Deletes exactly the blocks `range`.
pub(crate) fn delete_blocks(cx: &mut Cx, range: &Range<usize>) {
    for piece in selectable_pieces(cx, range) {
        cx.ed.select_blocks(piece);
        cx.ed.delete_blocks();
    }
}

/// The lines of a register of cell lines (one paragraph with line breaks)
/// as a paragraph each, with their formatting: what they are outside a
/// table.
fn paragraphs_of_lines(fragment: &Fragment) -> Fragment {
    let mut out: Vec<Block> = Vec::new();
    for block in fragment.blocks() {
        let mut line = Block::new(BlockKind::Paragraph);
        for (_, text, attrs) in block.text_spans() {
            let mut parts = text.split('\n');
            if let Some(first) = parts.next() {
                line = line.with_span(first, attrs.clone());
            }
            for part in parts {
                out.push(std::mem::replace(
                    &mut line,
                    Block::new(BlockKind::Paragraph),
                ));
                line = line.with_span(part, attrs.clone());
            }
        }
        out.push(line);
    }
    Fragment::new(out)
}

/// A register's lines as Insert mode's `ctrl-r` types them into a cell: one
/// paragraph, its blocks joined by line breaks (a table's cells by spaces,
/// a picture or a divider an empty line), formatting kept, and never a tab,
/// which a paste into a table would read as cells to fill (3.6) and so
/// write over the cells beside the caret.
pub(crate) fn lines_for_a_cell(fragment: &Fragment) -> Fragment {
    let mut line = Block::new(BlockKind::Paragraph);
    for (i, block) in fragment.blocks().iter().enumerate() {
        if i > 0 {
            line = line.with_span("\n", InlineAttrs::default());
        }
        let flat = block.as_flat_paragraph();
        for (_, text, attrs) in flat.text_spans() {
            line = line.with_span(&text.replace('\t', " "), attrs.clone());
        }
    }
    Fragment::new(vec![line])
}

/// Removes the hard lines `start..end` of one cell of the table `block`
/// with one line break, as in a code block; a cell's only lines are
/// emptied: a separator never goes. Returns the start of the line that
/// takes their place.
fn remove_cell_lines(cx: &mut Cx, block: usize, start: usize, end: usize) -> Position {
    let bytes = buf::text_of(cx.ed.document(), block).as_bytes();
    let next = bytes.get(end) == Some(&b'\n');
    let previous = start > 0 && bytes[start - 1] == b'\n';
    let (rs, re) = match (next, previous) {
        (true, _) => (start, end + 1),
        (false, true) => (start - 1, end),
        (false, false) => (start, end),
    };
    cx.ed.set_caret(Position::new(block, start));
    if rs < re {
        cx.ed.delete_range(TextRange::in_block(block, rs, re));
    }
    let doc = cx.ed.document();
    let at = if previous && !next {
        Position::new(block, buf::line_start(doc, Position::new(block, start - 1)))
    } else {
        Position::new(block, start)
    };
    doc.clamp_position(at)
}

/// Deletes the characterwise range `r` of a Visual selection (a range that
/// does not go by pieces, `Vim::by_pieces`) and returns where the caret
/// goes.
///
/// **A Visual selection selects characters**, so an end of it on a table's
/// first character (the range's start at the table's offset 0) or on its
/// last (the range's end at the table's length), the other end being in
/// another block, is inside the table: the table keeps its shape and the
/// rows the selection covers are emptied, as for an end anywhere else in it
/// (3.5), and the caret goes to the first emptied cell when the selection
/// starts there. The editor reads such a range otherwise (an end at offset
/// 0 is before the table and one at its length after it, so the table
/// would go whole: what Select All and a selection made with the pointer
/// mean); that reading stays the editor's.
fn delete_visual_chars(cx: &mut Cx, r: TextRange) -> Position {
    let doc = cx.ed.document();
    let (s, e) = (doc.clamp_position(r.start), doc.clamp_position(r.end));
    let apart = s.block != e.block;
    let start_inside = apart && buf::is_table(doc, s.block) && s.offset == 0;
    let end_inside = apart && buf::is_table(doc, e.block) && e.offset >= buf::len_of(doc, e.block);
    if !start_inside && !end_inside {
        cx.ed.set_caret(s);
        cx.ed.delete_range(r);
        return cx.ed.selection().head;
    }
    // The last end first, so that the positions before it hold. A table
    // whose every row is covered has every cell emptied: the rectangle
    // from its first cell to its last.
    let empty_cells = |cx: &mut Cx, block: usize| {
        let len = buf::len_of(cx.ed.document(), block);
        cx.ed.set_caret(Position::new(block, 0));
        cx.ed.delete_range(TextRange::in_block(block, 0, len));
    };
    let mut end = e;
    if end_inside {
        empty_cells(cx, e.block);
        // The rest of the range ends before the table.
        end = Position::new(e.block, 0);
    }
    let mut start = s;
    if start_inside {
        empty_cells(cx, s.block);
        // The rest of the range starts after the table.
        start = Position::new(s.block + 1, 0);
    }
    let mut caret = s;
    if start < end {
        cx.ed.set_caret(start);
        cx.ed.delete_range(TextRange::new(start, end));
        caret = cx.ed.selection().head;
    }
    if start_inside {
        caret = Position::new(s.block, 0);
    }
    let caret = cx.ed.document().clamp_position(caret);
    cx.ed.set_caret(caret);
    caret
}

/// Whether a characterwise put of `content` at `at` goes into a table as
/// cells: a register of one table (pieces of several cells, or a rectangle)
/// with the caret in a cell.
fn puts_cells(cx: &Cx, content: &RegisterContent, at: Position) -> bool {
    let blocks = content.fragment.blocks();
    !content.linewise
        && blocks.len() == 1
        && blocks[0].is_table()
        && buf::is_table(cx.ed.document(), at.block)
}

/// Where `p` is in its cell of a table: the cell and the offset in it, which
/// still name the place once a put has grown the table (its byte offsets
/// move with every separator added before them).
fn place_in_cell(cx: &Cx, p: Position) -> Option<(Cell, usize)> {
    let b = &cx.ed.document().blocks()[p.block];
    b.cell_at(p.offset).map(|(c, r)| (c, p.offset - r.start))
}

/// The position of a place `place_in_cell` gave, in the table as it is now.
fn at_place(cx: &Cx, block: usize, place: Option<(Cell, usize)>, or: Position) -> Position {
    let doc = cx.ed.document();
    place
        .and_then(|(cell, offset)| {
            doc.blocks()[block]
                .cell_range(cell)
                .map(|r| Position::new(block, (r.start + offset).min(r.end)))
        })
        .unwrap_or(or)
}

/// A register as it goes in outside a table: lines of a cell as a paragraph
/// each (3.10), any other register as it is.
pub(crate) fn outside_a_table(content: &RegisterContent) -> std::borrow::Cow<'_, RegisterContent> {
    if content.cell_lines {
        std::borrow::Cow::Owned(RegisterContent::linewise(paragraphs_of_lines(
            &content.fragment,
        )))
    } else {
        std::borrow::Cow::Borrowed(content)
    }
}

/// What an operator needs to know besides its target.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OpInfo {
    pub register: Option<char>,
    /// Deletes always go to register 1 (motions like `}` and `/`).
    pub big: bool,
    /// Where a yank leaves the caret.
    pub yank_caret: Position,
    /// How often `>` and `<` shift (Visual mode count).
    pub shift_times: usize,
    /// Apply Vim's rule that widens a multi-line `d{motion}` to whole
    /// lines when only blanks surround it.
    pub widen: bool,
}

/// Whether `target` is the only line of a document that holds nothing but
/// one empty paragraph. Vim does not delete (or put in a register) the
/// single empty line of an empty buffer.
fn is_empty_document(cx: &Cx, target: &Target) -> bool {
    let doc = cx.ed.document();
    matches!(target, Target::Lines(Lines::Blocks(_)))
        && doc.block_count() == 1
        && doc.blocks()[0].is_empty()
        && !doc.blocks()[0].is_void()
        && *doc.blocks()[0].kind() == BlockKind::Paragraph
}

impl Vim {
    /// The register content of `target`.
    fn target_content(&self, cx: &Cx, target: &Target) -> RegisterContent {
        let doc = cx.ed.document();
        match target {
            Target::Chars(r) if self.by_pieces(cx, *r) => {
                RegisterContent::charwise(pieces_fragment(cx, *r))
            }
            Target::Chars(r) => RegisterContent::charwise(doc.fragment(*r)),
            Target::Lines(Lines::Blocks(r)) => {
                RegisterContent::linewise(doc.block_fragment(r.clone()))
            }
            Target::Lines(Lines::Code { block, start, end }) => {
                RegisterContent::linewise(code_fragment(cx, *block, *start..*end))
            }
            Target::Lines(Lines::Cell { block, start, end }) => {
                RegisterContent::cell_lines(cell_fragment(cx, *block, *start..*end))
            }
            Target::Lines(l @ (Lines::Cells { .. } | Lines::Mixed { .. })) => {
                RegisterContent::linewise(table_lines_fragment(cx, l))
            }
        }
    }

    /// Whether the characterwise range `r` an operator acts on goes by the
    /// pieces of the cells it covers: a range of a motion or of a text
    /// object (not of a Visual selection, which is 3.5's rectangle of whole
    /// cells) that crosses a cell edge. See [`Vim::delete_by_pieces`].
    pub(crate) fn by_pieces(&self, cx: &Cx, r: TextRange) -> bool {
        self.visual_repeat.is_none() && buf::crosses_a_cell_edge(cx.ed.document(), r)
    }

    /// Deletes the characterwise range `r` of a motion or a text object
    /// that crosses a cell edge, and returns where the caret goes.
    ///
    /// **The rule: a cell edge is to a characterwise operator what the end
    /// of a line is in Vim, except that it is never joined.** The operator
    /// takes the text the motion spans and nothing else: in each cell the
    /// covered piece (`Block::cell_pieces`), never the text of a cell before
    /// the motion's start or after its end, never a separator, so the table
    /// keeps its shape and every cell stays where it is (3.4). `de` on a
    /// cell's last character deletes that character and the first word of
    /// the next cell, as `de` at the end of a line in Vim deletes into the
    /// next line; the two cells are not joined. Outside the table the range
    /// deletes as text does and is never merged into the table: the text
    /// after the start in the block where it starts (that block whole,
    /// with its line break, when the range starts at its beginning), the
    /// blocks between whole, the text before the end in the block where it
    /// ends. A case change and `r` go over the same pieces
    /// ([`buf::motion_pieces`]); a yank and the register of a delete hold
    /// them ([`pieces_fragment`]). Everything is one undo step (one
    /// command). A Visual selection is not a motion: it is the rectangle it
    /// shows, and deletes through the editor (3.5).
    ///
    /// **A put of such a register adds text and never removes any** (`p`,
    /// `P`, `gp`, a count, a put over a Visual selection, Insert mode's
    /// `ctrl-r`: [`EditorState::paste_inserting`]). In a cell its first
    /// piece goes in at the caret (`p` after the caret's character, `P`
    /// before it), and every later piece at **the start** of the cell it
    /// maps to, counted from the caret's cell by the register's own grid,
    /// before what that cell holds; the table grows by rows and columns to
    /// take them (past its limits, or left of its first column, the pieces
    /// that come to one cell are joined with a space: nothing is dropped).
    /// That is Vim's put of a characterwise register of several lines: the
    /// first line joins the line at the caret, each later one begins a line,
    /// and the rest of the caret's line follows the last. A cell is never
    /// split or joined, so the rest of the caret's cell stays in it and each
    /// later cell's own text follows what goes into it. So `dep` puts back
    /// exactly what `de` took, every piece in the cell it came from (also
    /// over rows: `d2e` then `P`). A register of a rectangle of whole cells
    /// (a Visual yank) goes in the same way; a put over a Visual selection
    /// first empties the selection, as Vim replaces it, and then goes in
    /// from its first cell, the cells outside it keeping their text. A put
    /// outside a table is a paste as before.
    ///
    /// [`EditorState::paste_inserting`]: innerword_core::EditorState::paste_inserting
    fn delete_by_pieces(&mut self, cx: &mut Cx, r: TextRange) -> Position {
        let doc = cx.ed.document();
        let (s, e) = (doc.clamp_position(r.start), doc.clamp_position(r.end));
        let pieces = buf::motion_pieces(doc, TextRange::new(s, e));
        // The block where the range starts goes whole when the range takes
        // all of it and its line break (it starts at its beginning and goes
        // on into another block), unless it is a table.
        let first_whole = s.block < e.block && s.offset == 0 && !buf::is_table(doc, s.block);
        let whole = if first_whole { s.block } else { s.block + 1 }..e.block.max(s.block + 1);
        // Last first, so every position before an edit still holds: the
        // pieces of the end block, the whole blocks, then the start block.
        for (b, p) in pieces.iter().rev().filter(|(b, _)| *b >= whole.end) {
            cx.ed.set_caret(Position::new(*b, p.start));
            cx.ed.delete_range(TextRange::in_block(*b, p.start, p.end));
        }
        if !whole.is_empty() {
            delete_blocks(cx, &whole);
        }
        for (b, p) in pieces.iter().rev().filter(|(b, _)| *b < whole.start) {
            cx.ed.set_caret(Position::new(*b, p.start));
            cx.ed.delete_range(TextRange::in_block(*b, p.start, p.end));
        }
        let at = if first_whole {
            Position::new(s.block, 0)
        } else {
            s
        };
        let at = cx.ed.document().clamp_position(at);
        cx.ed.set_caret(at);
        at
    }

    fn set_change_marks(&mut self, cx: &Cx, start: Position, end: Position) {
        self.set_mark(cx, '[', start);
        self.set_mark(cx, ']', end);
        self.set_mark(cx, '.', start);
    }

    /// Applies `op` to `target`. Returns false when nothing could be done.
    pub(crate) fn apply_operator(
        &mut self,
        cx: &mut Cx,
        op: Operator,
        target: Target,
        info: OpInfo,
    ) -> bool {
        match op {
            Operator::Yank => {
                let content = self.target_content(cx, &target);
                let lines = match &target {
                    Target::Lines(l) => l.count(cx.ed.document()),
                    Target::Chars(_) => 0,
                };
                let (s, e) = self.target_ends(cx, &target);
                self.registers.yank(info.register, content, cx.host);
                self.set_mark(cx, '[', s);
                self.set_mark(cx, ']', e);
                if lines > 2 {
                    self.message(format!("{lines} lines yanked"));
                }
                self.set_normal_caret(cx, info.yank_caret);
                true
            }
            Operator::Delete => {
                if is_empty_document(cx, &target) {
                    return true;
                }
                let target = if info.widen {
                    self.widen_delete(cx, target)
                } else {
                    target
                };
                let before = cx.ed.document().block_count();
                let caret = self.delete_target(cx, &target, info);
                let linewise = matches!(target, Target::Lines(_));
                let caret = if linewise {
                    let doc = cx.ed.document();
                    buf::unit_first_non_blank(doc, buf::unit_at(doc, caret))
                } else {
                    caret
                };
                self.set_normal_caret(cx, caret);
                let after = cx.ed.document().block_count();
                if linewise && before > after + 2 {
                    self.message(format!("{} fewer lines", before - after));
                }
                let c = cx.ed.selection().head;
                self.set_change_marks(cx, c, c);
                true
            }
            Operator::Change => {
                self.change_target(cx, &target, info);
                true
            }
            Operator::ShiftRight | Operator::ShiftLeft => {
                let lines = match target {
                    Target::Lines(l) => l,
                    Target::Chars(r) => buf::lines_between(cx.ed.document(), r.start, {
                        // A range ending at the start of a line does not
                        // include that line.
                        let doc = cx.ed.document();
                        if r.end > r.start && buf::at_line_start(doc, r.end) {
                            buf::prev_cell(doc, r.end).unwrap_or(r.end)
                        } else {
                            r.end
                        }
                    }),
                };
                self.shift_lines(
                    cx,
                    &lines,
                    op == Operator::ShiftRight,
                    info.shift_times.max(1),
                );
                true
            }
            Operator::Lower | Operator::Upper | Operator::ToggleCase => {
                let mode = match op {
                    Operator::Lower => CaseMode::Lower,
                    Operator::Upper => CaseMode::Upper,
                    _ => CaseMode::Toggle,
                };
                let (start, last) = self.target_ends(cx, &target);
                self.case_target(cx, &target, mode);
                // A linewise case change leaves the caret where the motion
                // started; a characterwise one at the start of the text.
                let caret = match &target {
                    Target::Chars(_) => start,
                    Target::Lines(_) => info.yank_caret,
                };
                self.set_normal_caret(cx, caret);
                self.set_change_marks(cx, start, last);
                true
            }
        }
    }

    /// The first and the last position of `target`, for the `[` and `]`
    /// marks: the last character of a run of text, the last line of a
    /// linewise range.
    fn target_ends(&self, cx: &Cx, target: &Target) -> (Position, Position) {
        let doc = cx.ed.document();
        match target {
            Target::Chars(r) => {
                let last = buf::prev_cell(doc, r.end)
                    .filter(|p| *p >= r.start)
                    .unwrap_or(r.start);
                (r.start, last)
            }
            Target::Lines(l) => (l.start(doc), l.end(doc)),
        }
    }

    /// Deletes `target` into the registers and returns where the caret
    /// ends up (not yet adjusted for Normal mode).
    pub(crate) fn delete_target(&mut self, cx: &mut Cx, target: &Target, info: OpInfo) -> Position {
        let content = self.target_content(cx, target);
        match target {
            Target::Chars(r) => {
                if r.is_empty() {
                    // Nothing to delete: the registers stay as they are.
                    return r.start;
                }
                let doc = cx.ed.document();
                let small = self.visual_big
                    || (r.start.block == r.end.block
                        && !buf::has_line_edge(
                            &buf::text_of(doc, r.start.block)[r.start.offset..r.end.offset],
                        ));
                self.registers
                    .delete(info.register, content, small, info.big, cx.host);
                if self.by_pieces(cx, *r) {
                    return self.delete_by_pieces(cx, *r);
                }
                delete_visual_chars(cx, *r)
            }
            Target::Lines(Lines::Blocks(range)) => {
                // (Visual backspace fills `-` as well as register 1.)
                self.registers.delete(
                    info.register,
                    content,
                    self.visual_big,
                    self.visual_big,
                    cx.host,
                );
                delete_blocks(cx, range);
                cx.ed.selection().head
            }
            Target::Lines(Lines::Code { block, start, end }) => {
                self.registers
                    .delete(info.register, content, false, false, cx.host);
                let len = buf::len_of(cx.ed.document(), *block);
                if *start == 0 && *end >= len {
                    // Every line: the code block itself goes.
                    delete_blocks(cx, &(*block..*block + 1));
                    return cx.ed.selection().head;
                }
                let (rs, re) = if *end < len {
                    (*start, *end + 1)
                } else {
                    (start.saturating_sub(1), *end)
                };
                cx.ed.set_caret(Position::new(*block, *start));
                cx.ed.delete_range(TextRange::in_block(*block, rs, re));
                let doc = cx.ed.document();
                let at = Position::new(*block, (*start).min(buf::len_of(doc, *block)));
                Position::new(*block, buf::line_start(doc, at))
            }
            Target::Lines(Lines::Cell { block, start, end }) => {
                self.registers
                    .delete(info.register, content, false, false, cx.host);
                remove_cell_lines(cx, *block, *start, *end)
            }
            Target::Lines(l @ (Lines::Cells { .. } | Lines::Mixed { .. })) => {
                self.registers.delete(
                    info.register,
                    content,
                    self.visual_big,
                    self.visual_big,
                    cx.host,
                );
                empty_table_lines(cx, l)
            }
        }
    }

    /// `c`: deletes `target` and starts Insert mode in its place. A
    /// linewise change keeps one empty line: the first block stays, with
    /// its kind, so `cc` on a heading or a list item keeps that structure.
    fn change_target(&mut self, cx: &mut Cx, target: &Target, info: OpInfo) {
        cx.ed.begin_undo_group();
        // What is typed instead takes the formatting of the first changed
        // character, as typing over a selection does in the editor.
        let first = match target {
            Target::Chars(r) => r.start,
            Target::Lines(l) => l.start(cx.ed.document()),
        };
        let carry = {
            let block = &cx.ed.document().blocks()[first.block];
            if block.kind().is_code() {
                None
            } else {
                block.attrs_at(first.offset).cloned()
            }
        };
        match target {
            Target::Chars(r) => {
                if r.is_empty()
                    && std::mem::take(&mut self.op_inclusive)
                    && buf::is_empty_line(cx.ed.document(), r.start)
                {
                    // `C` or `ciw` on an empty line: nothing goes, and the
                    // registers hold that nothing.
                    let content = self.target_content(cx, target);
                    self.registers
                        .delete(info.register, content, true, false, cx.host);
                }
                // Text typed over a Visual selection that starts outside a
                // table never goes into a cell, as typing over a selection
                // in the editor (`EditorState::delete_selection_to_type`):
                // where the deletion leaves the caret in a table, an empty
                // line stays above it for the text. (A motion is no
                // selection: over pieces of cells `c` is a line's change.)
                let doc = cx.ed.document();
                let from_outside = !self.by_pieces(cx, *r)
                    && r.start.block != r.end.block
                    && !buf::is_table(doc, r.start.block);
                let mut p = self.delete_target(cx, target, info);
                if from_outside && buf::is_table(cx.ed.document(), p.block) {
                    let line = Fragment::new(vec![Block::new(BlockKind::Paragraph)]);
                    cx.ed.insert_blocks_at(p.block, &line);
                    p = Position::new(p.block, 0);
                }
                cx.ed.set_caret(p);
            }
            Target::Lines(Lines::Blocks(range)) => {
                if !is_empty_document(cx, target) {
                    let content = self.target_content(cx, target);
                    self.registers
                        .delete(info.register, content, false, false, cx.host);
                }
                let first = range.start;
                let first_void = cx.ed.document().blocks()[first].is_void();
                if first_void {
                    let all = range.len() == cx.ed.document().block_count();
                    delete_blocks(cx, range);
                    if !all {
                        let empty = Fragment::new(vec![Block::new(BlockKind::Paragraph)]);
                        cx.ed.insert_blocks_at(first, &empty);
                    }
                    cx.ed.set_caret(Position::new(first, 0));
                } else {
                    if range.len() > 1 {
                        delete_blocks(cx, &(first + 1..range.end));
                    }
                    let whole = cx.ed.document().block_range(first);
                    cx.ed.set_caret(whole.start);
                    if !whole.is_empty() {
                        cx.ed.delete_range(whole);
                    }
                    cx.ed.set_caret(Position::new(first, 0));
                }
            }
            Target::Lines(Lines::Cell { block, start, end }) => {
                let content = self.target_content(cx, target);
                self.registers
                    .delete(info.register, content, false, false, cx.host);
                cx.ed.set_caret(Position::new(*block, *start));
                cx.ed
                    .replace_range(TextRange::in_block(*block, *start, *end), "");
                cx.ed.set_caret(Position::new(*block, *start));
            }
            Target::Lines(l @ (Lines::Cells { .. } | Lines::Mixed { .. })) => {
                let content = self.target_content(cx, target);
                self.registers
                    .delete(info.register, content, false, false, cx.host);
                let at = empty_table_lines(cx, l);
                cx.ed.set_caret(at);
            }
            Target::Lines(Lines::Code { block, start, end }) => {
                let content = self.target_content(cx, target);
                self.registers
                    .delete(info.register, content, false, false, cx.host);
                // Keep the indent of the first line, as autoindent would.
                let indent: String = buf::text_of(cx.ed.document(), *block)[*start..*end]
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
                cx.ed.set_caret(Position::new(*block, *start));
                cx.ed
                    .replace_range(TextRange::in_block(*block, *start, *end), &indent);
                cx.ed
                    .set_caret(Position::new(*block, *start + indent.len()));
            }
        }
        let c = cx.ed.selection().head;
        self.set_change_marks(cx, c, c);
        if let Some(wanted) = carry {
            Self::carry_format(cx, &wanted);
        }
        self.begin_insert(cx, false, 1, None, true);
    }

    /// Makes the next typed text take the character formatting of `wanted`
    /// (styles, highlight, colour, font). Links and comment anchors are
    /// left to the editor's rule: they continue only inside themselves.
    fn carry_format(cx: &mut Cx, wanted: &InlineAttrs) {
        let now = cx.ed.current_attrs();
        for style in InlineStyle::ALL {
            if now.has_style(style) != wanted.has_style(style) {
                cx.ed.toggle_style(style);
            }
        }
        if now.highlight != wanted.highlight {
            cx.ed.set_highlight(wanted.highlight);
        }
        if now.color != wanted.color {
            cx.ed.set_text_color(wanted.color);
        }
        if now.font != wanted.font {
            cx.ed.set_font_family(wanted.font.as_deref());
        }
    }

    /// `>` and `<` on the hard lines `start..end` of a code block or of a
    /// cell: leading spaces, line by line (an empty line stays empty).
    fn shift_text_lines(
        &mut self,
        cx: &mut Cx,
        block: usize,
        start: usize,
        end: usize,
        right: bool,
        times: usize,
    ) {
        let width = self.options.shift_width.max(1) * times;
        let text = buf::text_of(cx.ed.document(), block).to_string();
        // Line starts, last first, so earlier offsets stay valid.
        let mut starts: Vec<usize> = vec![start];
        starts.extend(
            text[start..end]
                .match_indices('\n')
                .map(|(i, _)| start + i + 1),
        );
        cx.ed.set_caret(Position::new(block, start));
        for ls in starts.into_iter().rev() {
            let le = innerword_core::text::line_end(&text, ls);
            if right {
                if le > ls {
                    let pad = " ".repeat(width);
                    cx.ed
                        .replace_range(TextRange::in_block(block, ls, ls), &pad);
                }
            } else {
                let mut remove = 0;
                let mut cols = 0;
                for c in text[ls..le].chars() {
                    if cols >= width {
                        break;
                    }
                    match c {
                        ' ' => cols += 1,
                        '\t' => cols += self.options.shift_width.max(1),
                        _ => break,
                    }
                    remove += c.len_utf8();
                }
                if remove > 0 {
                    cx.ed
                        .delete_range(TextRange::in_block(block, ls, ls + remove));
                }
            }
        }
    }

    /// `>` and `<`: block indent for blocks, leading spaces for the lines
    /// of a code block or of a cell.
    pub(crate) fn shift_lines(&mut self, cx: &mut Cx, lines: &Lines, right: bool, times: usize) {
        let times = times.clamp(1, 64);
        let caret;
        match lines {
            Lines::Blocks(range) => {
                for piece in selectable_pieces(cx, range) {
                    cx.ed.select_blocks(piece);
                    for _ in 0..times {
                        if right {
                            cx.ed.indent();
                        } else {
                            cx.ed.outdent();
                        }
                    }
                }
                let doc = cx.ed.document();
                caret = buf::unit_first_non_blank(
                    doc,
                    buf::unit_at(doc, Position::new(range.start, 0)),
                );
                let n = range.len();
                if n > 2 {
                    self.message(format!(
                        "{n} lines {}ed {times} time{}",
                        if right { ">" } else { "<" },
                        if times == 1 { "" } else { "s" }
                    ));
                }
            }
            Lines::Code { block, start, end } | Lines::Cell { block, start, end } => {
                self.shift_text_lines(cx, *block, *start, *end, right, times);
                let doc = cx.ed.document();
                let o = buf::first_non_blank(doc, *block, *start);
                caret = Position::new(
                    *block,
                    o.min(buf::line_end(doc, Position::new(*block, *start))),
                );
            }
            Lines::Cells { .. } | Lines::Mixed { .. } => {
                let doc = cx.ed.document();
                let first = lines.start(doc);
                // The whole blocks of a mixed range indent as blocks, the
                // cells' lines get their leading spaces, cell by cell.
                if let Lines::Mixed { blocks, .. } = lines {
                    for piece in selectable_pieces(cx, blocks) {
                        if piece.is_empty() {
                            continue;
                        }
                        cx.ed.select_blocks(piece);
                        for _ in 0..times {
                            if right {
                                cx.ed.indent();
                            } else {
                                cx.ed.outdent();
                            }
                        }
                    }
                }
                let doc = cx.ed.document();
                let mut cells: Vec<(usize, Range<usize>)> = Vec::new();
                match lines {
                    Lines::Cells {
                        block,
                        rect,
                        reading,
                    } => cells.extend(
                        buf::lines_cells(doc, *block, rect, reading)
                            .into_iter()
                            .map(|r| (*block, r)),
                    ),
                    Lines::Mixed { tables, .. } => {
                        for (t, rows) in tables {
                            cells
                                .extend(buf::row_cells(doc, *t, rows).into_iter().map(|r| (*t, r)));
                        }
                    }
                    _ => {}
                }
                // (The rows' own blocks are the tables the whole blocks'
                // indent above does not reach.)
                cells.sort_by_key(|(b, r)| (*b, r.start));
                for (b, r) in cells.into_iter().rev() {
                    self.shift_text_lines(cx, b, r.start, r.end, right, times);
                }
                let doc = cx.ed.document();
                let first = doc.clamp_position(first);
                caret = buf::unit_first_non_blank(doc, buf::unit_at(doc, first));
            }
        }
        self.set_normal_caret(cx, caret);
        let c = cx.ed.selection().head;
        self.set_change_marks(cx, c, c);
    }

    /// Changes the case of the text in `target`, keeping the formatting of
    /// every character. A table's cells go one at a time (a case change can
    /// change the length: `ß` becomes `SS` in its own cell and never moves
    /// text between cells).
    fn case_target(&mut self, cx: &mut Cx, target: &Target, mode: CaseMode) {
        let doc = cx.ed.document();
        let parts = match target {
            Target::Chars(r) if self.by_pieces(cx, *r) => buf::motion_pieces(doc, *r),
            Target::Chars(r) => buf::range_pieces(doc, *r),
            Target::Lines(l) => buf::lines_pieces(doc, l),
        };
        // Last first: a change of length moves only what follows it.
        for (b, range) in parts.into_iter().rev() {
            self.recase(cx, b, range, mode);
        }
    }

    fn recase(&mut self, cx: &mut Cx, block: usize, range: Range<usize>, mode: CaseMode) {
        let blk = &cx.ed.document().blocks()[block];
        let old = &blk.text()[range.clone()];
        let new = map_case(old, mode);
        if new == old {
            return;
        }
        if old.chars().count() == new.chars().count() {
            // Same length in characters: every character keeps its own
            // formatting.
            cx.ed
                .replace_range(TextRange::in_block(block, range.start, range.end), &new);
            return;
        }
        // The length changes (ß to SS): go run by run so that each piece
        // has a single formatting, last piece first.
        let pieces: Vec<Range<usize>> = blk
            .spans()
            .map(|(r, _)| r.start.max(range.start)..r.end.min(range.end))
            .filter(|r| r.start < r.end)
            .collect();
        for r in pieces.into_iter().rev() {
            let old = cx.ed.document().blocks()[block].text()[r.clone()].to_string();
            let new = map_case(&old, mode);
            if new != old {
                cx.ed
                    .replace_range(TextRange::in_block(block, r.start, r.end), &new);
            }
        }
    }

    /// `~`: toggles the case of `count` characters and moves past them.
    pub(crate) fn tilde(&mut self, cx: &mut Cx, count: usize) -> bool {
        let origin = cx.ed.selection().head;
        let doc = cx.ed.document();
        let le = buf::line_end(doc, origin);
        if origin.offset >= le {
            return false;
        }
        let end = buf::advance_graphemes(buf::text_of(doc, origin.block), origin.offset, count, le);
        cx.ed.set_caret(origin);
        self.recase(cx, origin.block, origin.offset..end, CaseMode::Toggle);
        // Case mapping can change byte lengths: find the end again by
        // counting characters from the start.
        let doc = cx.ed.document();
        let le = buf::line_end(doc, origin);
        let after =
            buf::advance_graphemes(buf::text_of(doc, origin.block), origin.offset, count, le);
        self.set_normal_caret(cx, Position::new(origin.block, after));
        self.set_change_marks(cx, origin, origin);
        true
    }

    /// `r{char}`: replaces `count` characters. `None` for `ch` means a
    /// line break (`r<CR>`).
    pub(crate) fn replace_chars(&mut self, cx: &mut Cx, count: usize, ch: Option<char>) -> bool {
        let origin = cx.ed.selection().head;
        let doc = cx.ed.document();
        let t = buf::text_of(doc, origin.block);
        let le = buf::line_end(doc, origin);
        let available = buf::graphemes_between(t, origin.offset, le);
        if available < count || count == 0 {
            return false;
        }
        let end = buf::advance_graphemes(t, origin.offset, count, le);
        let range = TextRange::in_block(origin.block, origin.offset, end);
        cx.ed.set_caret(origin);
        match ch {
            Some(c) => {
                let rep: String = std::iter::repeat_n(c, count).collect();
                cx.ed.replace_range(range, &rep);
                let last = origin.offset + rep.len() - c.len_utf8();
                self.set_normal_caret(cx, Position::new(origin.block, last));
            }
            None => {
                cx.ed.delete_range(range);
                // (In a cell a line break of the cell, also at the start of
                // a table that opens the document.)
                Self::break_line(cx);
                let p = cx.ed.selection().head;
                self.set_normal_caret(cx, p);
            }
        }
        self.set_change_marks(cx, origin, origin);
        true
    }

    /// Visual `r{char}`: replaces every selected character.
    pub(crate) fn replace_in_target(&mut self, cx: &mut Cx, target: &Target, ch: char) {
        let doc = cx.ed.document();
        let parts = match target {
            Target::Chars(r) if self.by_pieces(cx, *r) => buf::motion_pieces(doc, *r),
            Target::Chars(r) => buf::range_pieces(doc, *r),
            Target::Lines(l) => buf::lines_pieces(doc, l),
        };
        // Last first: a change of length moves only what follows it.
        for (b, range) in parts.into_iter().rev() {
            let old = cx.ed.document().blocks()[b].text()[range.clone()].to_string();
            // One replacement character per grapheme; line breaks stay.
            let mut new = String::with_capacity(old.len());
            let mut o = 0;
            while o < old.len() {
                let next = buf::next_boundary(&old, o);
                if &old[o..next] == "\n" {
                    new.push('\n');
                } else {
                    new.push(ch);
                }
                o = next;
            }
            if new != old {
                cx.ed
                    .replace_range(TextRange::in_block(b, range.start, range.end), &new);
            }
        }
    }

    /// `J`: joins `count` lines (at least two) starting at block `first`.
    /// Blocks are joined with one space (none before `)`, after white
    /// space, or when either side is empty); the leading white space of
    /// the joined block goes. A divider or a page break joins like an
    /// empty line: it disappears. An image does not: joining stops at one
    /// (with an image as the next block, or on an image, nothing is
    /// joined), because a picture is not something a line join should be
    /// able to delete. Inside a code block the hard lines are joined
    /// instead.
    pub(crate) fn join_lines(
        &mut self,
        cx: &mut Cx,
        origin: Position,
        count: usize,
        spaces: bool,
    ) -> bool {
        /// What one join does.
        enum Step {
            /// Remove a void block; the caret goes to this position.
            DropBlock(usize, Position),
            /// Replace the range with the separator; the caret goes to the
            /// position.
            Replace(TextRange, &'static str, Position),
        }
        let joins = count.max(2) - 1;
        let mut caret = origin;
        let mut done = 0;
        cx.ed.set_caret(origin);
        // The last character of the line joined before (of the first line
        // to begin with), `None` for an empty line: Vim adds no space after
        // a line that ends in white space, but an empty line in between
        // makes it forget that.
        let mut prev_last: Option<char> = {
            let doc = cx.ed.document();
            let ls = buf::line_start(doc, origin);
            let le = buf::line_end(doc, origin);
            buf::text_of(doc, origin.block)[ls..le].chars().next_back()
        };
        for _ in 0..joins {
            let step = {
                let doc = cx.ed.document();
                let b = caret.block;
                let blk = &doc.blocks()[b];
                let t = blk.text();
                let le = buf::line_end(doc, caret);
                // Where the line break is, and what follows it.
                let own_lines = blk.kind().is_code() || blk.kind().is_table();
                let (brk, next_start, next_block) =
                    if own_lines && t.as_bytes().get(le) == Some(&b'\n') {
                        (Position::new(b, le), le + 1, b)
                    } else if blk.kind().is_table() {
                        // A cell's last line: there is no line after it to join
                        // (the cells are not lines of one paragraph).
                        break;
                    } else if b + 1 < doc.block_count() {
                        (Position::new(b, t.len()), 0, b + 1)
                    } else {
                        break;
                    };
                let next = &doc.blocks()[next_block];
                if next_block != b
                    && (next.kind().is_image() || blk.kind().is_image() || next.kind().is_table())
                {
                    // An image is never joined away, and neither is a
                    // table's first cell joined to the line above it: what
                    // was joined so far stays, and the rest of the count is
                    // dropped.
                    break;
                }
                if next_block != b && next.is_void() {
                    prev_last = None;
                    Step::DropBlock(next_block, brk)
                } else if next_block != b && blk.is_void() {
                    prev_last = next.text().chars().next_back();
                    Step::DropBlock(b, Position::new(b, 0))
                } else {
                    let nt = next.text();
                    // (Where the next line ends: never past a separator into
                    // the next cell.)
                    let next_le = innerword_core::text::line_end(nt, next_start);
                    let ws: usize = nt[next_start..next_le]
                        .chars()
                        .take_while(|c| c.is_whitespace())
                        .map(char::len_utf8)
                        .sum();
                    let rest_empty = next_start + ws >= next_le;
                    let ls = buf::line_start(doc, brk);
                    let head_empty = brk.offset == ls;
                    let ends_white = prev_last.is_some_and(char::is_whitespace);
                    let before_paren = nt[next_start + ws..].starts_with(')');
                    let sep = if !spaces || head_empty || rest_empty || ends_white || before_paren {
                        ""
                    } else {
                        " "
                    };
                    prev_last = if spaces {
                        nt[next_start + ws..next_le].chars().next_back()
                    } else {
                        nt[next_start..next_le].chars().next_back()
                    };
                    let end = if spaces {
                        Position::new(next_block, next_start + ws)
                    } else {
                        Position::new(next_block, next_start)
                    };
                    Step::Replace(TextRange::new(brk, end), sep, brk)
                }
            };
            match step {
                Step::DropBlock(index, at) => {
                    cx.ed.select_blocks(index..index + 1);
                    cx.ed.delete_blocks();
                    caret = at;
                }
                Step::Replace(range, sep, at) => {
                    if buf::is_table(cx.ed.document(), range.start.block) {
                        // In a table a replacement that has the characters
                        // of the old text keeps a line break facing a space
                        // (the flat text of a case change shows one as the
                        // other), so the break is deleted and the
                        // separator inserted.
                        cx.ed.replace_range(range, "");
                        if !sep.is_empty() {
                            cx.ed.replace_range(TextRange::new(at, at), sep);
                        }
                    } else {
                        cx.ed.replace_range(range, sep);
                    }
                    caret = at;
                }
            }
            done += 1;
            caret = cx.ed.document().clamp_position(caret);
        }
        if done == 0 {
            if count > 2 {
                // Vim's `3J` on the last line: nothing to join, no error,
                // and the cursor goes to the start of the line.
                let ls = buf::line_start(cx.ed.document(), origin);
                self.set_normal_caret(cx, Position::new(origin.block, ls));
                return true;
            }
            return false;
        }
        self.set_normal_caret(cx, caret);
        let c = cx.ed.selection().head;
        self.set_change_marks(cx, c, c);
        true
    }

    // ----- put ---------------------------------------------------------------------------

    /// Reads register `name` for a put; reports an empty register.
    pub(crate) fn read_register(
        &mut self,
        cx: &mut Cx,
        name: Option<char>,
    ) -> Option<RegisterContent> {
        let content = match name {
            Some('.') => Some(RegisterContent::charwise(Fragment::from_plain_text(
                &self.last_inserted,
            ))),
            Some(':') => Some(RegisterContent::charwise(Fragment::from_plain_text(
                &self.last_ex,
            ))),
            Some('/') => Some(RegisterContent::charwise(Fragment::from_plain_text(
                &self.search.raw,
            ))),
            Some('_') => None,
            other => self.registers.get(other, cx.host),
        };
        match content {
            Some(c) if !c.is_empty() => Some(c),
            _ => {
                let shown = name.unwrap_or('"');
                self.error(format!("E353: Nothing in register {shown}"));
                None
            }
        }
    }

    /// Register `name` for a Visual-mode put, where an empty register is
    /// not an error.
    pub(crate) fn registers_content(
        &mut self,
        cx: &mut Cx,
        name: Option<char>,
    ) -> Option<RegisterContent> {
        let before = self.effects.len();
        let content = self.read_register(cx, name);
        if content.is_none() {
            self.effects.truncate(before);
        }
        content
    }

    /// Whether `content` should be put as lines inside the code block the
    /// caret is in.
    fn puts_code_lines(cx: &Cx, content: &RegisterContent, at: Position) -> bool {
        let blocks = content.fragment.blocks();
        content.linewise
            && blocks.len() == 1
            && blocks[0].kind().is_code()
            && cx.ed.document().blocks()[at.block].kind().is_code()
    }

    /// `p`, `P`, `gp`, `gP` of lines of a cell, with the caret in a cell:
    /// they go in as lines of the cell below (above) the current line, the
    /// text with its formatting.
    pub(crate) fn put_cell_lines(
        &mut self,
        cx: &mut Cx,
        content: &RegisterContent,
        origin: Position,
        before: bool,
        count: usize,
        caret_after: bool,
    ) {
        let doc = cx.ed.document();
        let block = origin.block;
        let at = if before {
            buf::line_start(doc, origin)
        } else {
            buf::line_end(doc, origin)
        };
        let first_line = if before { at } else { at + 1 };
        let breaks = |cx: &mut Cx, at: usize| {
            cx.ed
                .replace_range(TextRange::in_block(block, at, at), "\n");
        };
        cx.ed.set_caret(Position::new(block, at));
        for _ in 0..count {
            if before {
                // The lines, then the break that ends them: the old line
                // stays where it was, after the new ones.
                cx.ed.paste_inserting(&content.fragment);
                let here = cx.ed.selection().head.offset;
                breaks(cx, here);
                cx.ed.set_caret(Position::new(block, here + 1));
            } else {
                let here = cx.ed.selection().head.offset;
                breaks(cx, here);
                cx.ed.set_caret(Position::new(block, here + 1));
                cx.ed.paste_inserting(&content.fragment);
            }
        }
        let doc = cx.ed.document();
        // The put lines end where the paste left the caret (above: before
        // the break that follows them).
        let end = cx.ed.selection().head.offset - usize::from(before);
        let end = end.min(buf::len_of(doc, block));
        let caret = if caret_after {
            // The line after the new ones; at the end of the cell the last
            // line's last character, as at the end of the document.
            let next = before || buf::text_of(doc, block).as_bytes().get(end) == Some(&b'\n');
            Position::new(block, end + usize::from(next))
        } else {
            let first = Position::new(block, first_line);
            let le = buf::line_end(doc, first);
            Position::new(block, buf::first_non_blank(doc, block, first_line).min(le))
        };
        self.set_mark(cx, '[', Position::new(block, first_line));
        self.set_mark(
            cx,
            ']',
            Position::new(block, end.saturating_sub(1).max(first_line)),
        );
        self.set_mark(cx, '.', Position::new(block, first_line));
        self.set_normal_caret(cx, caret);
    }

    /// `p`, `P`, `gp`, `gP` in Normal mode.
    pub(crate) fn put(
        &mut self,
        cx: &mut Cx,
        content: &RegisterContent,
        before: bool,
        count: usize,
        caret_after: bool,
    ) {
        let origin = cx.ed.selection().head;
        let count = count.clamp(1, MAX_REPEAT);
        cx.ed.set_caret(origin);
        if content.cell_lines {
            if buf::is_table(cx.ed.document(), origin.block) {
                self.put_cell_lines(cx, content, origin, before, count, caret_after);
                return;
            }
            // Outside a table the lines are whole blocks, a paragraph each.
            let paragraphs = RegisterContent::linewise(paragraphs_of_lines(&content.fragment));
            self.put(cx, &paragraphs, before, count, caret_after);
            return;
        }
        if content.linewise {
            if Self::puts_code_lines(cx, content, origin) {
                let doc = cx.ed.document();
                let text = content.text();
                let (at, ins, first_line) = if before {
                    let ls = buf::line_start(doc, origin);
                    let ins = format!("{text}\n").repeat(count);
                    (ls, ins, ls)
                } else {
                    let le = buf::line_end(doc, origin);
                    let ins = format!("\n{text}").repeat(count);
                    (le, ins, le + 1)
                };
                let len = ins.len();
                cx.ed
                    .replace_range(TextRange::in_block(origin.block, at, at), &ins);
                let doc = cx.ed.document();
                let caret = if caret_after {
                    let after = (first_line + len).min(buf::len_of(doc, origin.block));
                    Position::new(origin.block, after)
                } else {
                    let le = buf::line_end(doc, Position::new(origin.block, first_line));
                    Position::new(
                        origin.block,
                        buf::first_non_blank(doc, origin.block, first_line).min(le),
                    )
                };
                self.set_mark(cx, '[', Position::new(origin.block, first_line));
                self.set_mark(cx, ']', Position::new(origin.block, first_line + len - 1));
                self.set_normal_caret(cx, caret);
                return;
            }
            let index = if before {
                origin.block
            } else {
                origin.block + 1
            };
            let n = content.fragment.blocks().len();
            for _ in 0..count {
                cx.ed.insert_blocks_at(index, &content.fragment);
            }
            let doc = cx.ed.document();
            let total = n * count;
            let caret = if caret_after {
                // The line after the new ones; at the end of the document
                // the last line, as in Vim.
                Position::new((index + total).min(doc.block_count() - 1), 0)
            } else {
                buf::unit_first_non_blank(doc, buf::unit_at(doc, Position::new(index, 0)))
            };
            self.set_mark(cx, '[', Position::new(index, 0));
            // The end of the put text is its last character.
            let last = index + total - 1;
            let last_text = buf::text_of(doc, last);
            let last_char = buf::prev_boundary(last_text, last_text.len());
            self.set_mark(cx, ']', Position::new(last, last_char));
            self.set_mark(cx, '.', Position::new(index, 0));
            if total > 2 {
                self.message(format!("{total} more lines"));
            }
            self.set_normal_caret(cx, caret);
            return;
        }
        let doc = cx.ed.document();
        let at = if before {
            origin
        } else {
            buf::cell_end(doc, origin)
        };
        cx.ed.set_caret(at);
        // Cells put into a table insert, every piece before the text of
        // the cell it comes to (see `delete_by_pieces`): a put never
        // removes text.
        let into_cells = puts_cells(cx, content, at);
        let place = place_in_cell(cx, at).filter(|_| into_cells);
        for _ in 0..count {
            cx.ed.paste_inserting(&content.fragment);
        }
        let at = at_place(cx, at.block, place, at);
        let end = cx.ed.selection().head;
        // Pieces of several cells are several lines to Vim.
        let multi = content.fragment.blocks().len() > 1 || into_cells;
        let doc = cx.ed.document();
        let caret = if caret_after {
            end
        } else if multi {
            // Vim leaves the caret at the start of a multi-line put.
            doc.clamp_position(at)
        } else {
            buf::prev_cell(doc, end)
                .filter(|p| p.block == end.block)
                .unwrap_or(end)
        };
        // `[` and `]` are the first and the last character put.
        let last = buf::prev_cell(doc, end).filter(|p| *p >= at).unwrap_or(at);
        self.set_mark(cx, '[', at);
        self.set_mark(cx, ']', last);
        self.set_mark(cx, '.', at);
        self.set_normal_caret(cx, caret);
    }

    /// Puts the whole blocks of `content` `count` times at block `index`
    /// (beside a table, where they never go into a cell), the caret on the
    /// first non-blank of the first of them. The first and the last
    /// position put.
    fn put_blocks_at(
        &mut self,
        cx: &mut Cx,
        content: &RegisterContent,
        index: usize,
        count: usize,
    ) -> (Position, Position) {
        let n = content.fragment.blocks().len();
        for _ in 0..count {
            cx.ed.insert_blocks_at(index, &content.fragment);
        }
        let doc = cx.ed.document();
        let last = (index + n * count).saturating_sub(1).max(index);
        let caret = buf::unit_first_non_blank(doc, buf::unit_at(doc, Position::new(index, 0)));
        self.set_normal_caret(cx, caret);
        (Position::new(index, 0), Position::new(last, 0))
    }

    /// `p` / `P` over a Visual selection: the selection is replaced by the
    /// register. With `keep` (`P`) the registers stay as they are;
    /// otherwise the replaced text goes to the unnamed register.
    pub(crate) fn put_over(
        &mut self,
        cx: &mut Cx,
        target: Target,
        content: &RegisterContent,
        count: usize,
        keep: bool,
    ) {
        let count = count.clamp(1, MAX_REPEAT);
        let replaced = self.target_content(cx, &target);
        // The first and last position of what was put, for `[`, `]`, `gv`.
        let mut put_range: Option<(Position, Position)> = None;
        match &target {
            Target::Chars(r) => {
                // Text put over a selection that starts outside a table
                // never goes into a cell, as in `change_target`.
                let from_outside = !content.linewise
                    && !content.is_empty()
                    && r.start.block != r.end.block
                    && !buf::is_table(cx.ed.document(), r.start.block);
                let mut p = delete_visual_chars(cx, *r);
                if from_outside && buf::is_table(cx.ed.document(), p.block) {
                    let line = Fragment::new(vec![Block::new(BlockKind::Paragraph)]);
                    cx.ed.insert_blocks_at(p.block, &line);
                    p = Position::new(p.block, 0);
                }
                if content.is_empty() {
                    // Nothing to put: the selection is just deleted.
                    self.set_normal_caret(cx, p);
                } else if !content.linewise {
                    // Cells go in without replacing the cells beside the
                    // selection (see `delete_by_pieces`).
                    let into_cells = puts_cells(cx, content, p);
                    let place = place_in_cell(cx, p).filter(|_| into_cells);
                    for _ in 0..count {
                        cx.ed.paste_inserting(&content.fragment);
                    }
                    let p = at_place(cx, p.block, place, p);
                    let end = cx.ed.selection().head;
                    let doc = cx.ed.document();
                    let last = buf::prev_cell(doc, end).filter(|q| *q >= p).unwrap_or(p);
                    put_range = Some((p, last));
                    let caret = if content.fragment.blocks().len() > 1 || into_cells {
                        // Vim leaves the caret at the start of a multi-line
                        // put.
                        p
                    } else {
                        buf::prev_cell(doc, end)
                            .filter(|q| q.block == end.block)
                            .unwrap_or(end)
                    };
                    self.set_normal_caret(cx, caret);
                } else if buf::is_table(cx.ed.document(), p.block) && !content.cell_lines {
                    // Whole blocks never go into a cell (3.10): the
                    // selection is deleted and they go below the table, as
                    // `p` puts them. (Pasted into the cell, a table or a
                    // line with a tab would fill the cells beside it.)
                    put_range = Some(self.put_blocks_at(cx, content, p.block + 1, count));
                } else if buf::is_table(cx.ed.document(), p.block) {
                    // Lines of a cell go between two line breaks, the halves
                    // of the cell's line staying on theirs. (A paste of
                    // empty blocks around them would lose the first break:
                    // running text joins what is empty.) They are one
                    // paragraph without a tab, so the paste is running text
                    // in this cell and nothing else.
                    let mut blocks: Vec<Block> = Vec::new();
                    for _ in 0..count {
                        blocks.extend(lines_for_a_cell(&content.fragment).blocks().iter().cloned());
                    }
                    cx.ed.set_caret(p);
                    Self::break_line(cx);
                    let first = cx.ed.selection().head;
                    cx.ed.paste(&Fragment::new(blocks));
                    let end = cx.ed.selection().head;
                    Self::break_line(cx);
                    let doc = cx.ed.document();
                    let last = buf::prev_cell(doc, end)
                        .filter(|q| *q >= first)
                        .unwrap_or(first);
                    put_range = Some((first, last));
                    let c = buf::unit_first_non_blank(doc, buf::unit_at(doc, first));
                    self.set_normal_caret(cx, c);
                } else {
                    // Lines go between the two halves of the line, which is
                    // split where the selection was, as in Vim: an empty
                    // half stays as an empty line.
                    let lines = outside_a_table(content);
                    let mut blocks: Vec<Block> = vec![Block::new(BlockKind::Paragraph)];
                    let mut n = 0;
                    for _ in 0..count {
                        blocks.extend(lines.fragment.blocks().iter().cloned());
                        n += lines.fragment.blocks().len();
                    }
                    blocks.push(Block::new(BlockKind::Paragraph));
                    cx.ed.paste(&Fragment::new(blocks));
                    let first = p.block + 1;
                    put_range = Some((Position::new(first, 0), Position::new(first + n - 1, 0)));
                    let doc = cx.ed.document();
                    let c =
                        buf::unit_first_non_blank(doc, buf::unit_at(doc, Position::new(first, 0)));
                    self.set_normal_caret(cx, c);
                }
            }
            Target::Lines(Lines::Blocks(range)) => {
                let content = outside_a_table(content);
                let mut lines: Vec<Block> = Vec::new();
                for _ in 0..count {
                    lines.extend(content.fragment.blocks().iter().cloned());
                }
                let n = lines.len();
                // Insert first, then remove the old blocks, so the document
                // never runs empty in between.
                cx.ed.set_caret(Position::new(range.start, 0));
                if n > 0 {
                    cx.ed.insert_blocks_at(range.start, &Fragment::new(lines));
                    put_range = Some((
                        Position::new(range.start, 0),
                        Position::new(range.start + n - 1, 0),
                    ));
                }
                delete_blocks(cx, &(range.start + n..range.end + n));
                let doc = cx.ed.document();
                let c = buf::unit_first_non_blank(
                    doc,
                    buf::unit_at(doc, Position::new(range.start, 0)),
                );
                self.set_normal_caret(cx, c);
            }
            Target::Lines(Lines::Code { block, start, end }) => {
                let text = vec![content.text(); count].join("\n");
                cx.ed.set_caret(Position::new(*block, *start));
                cx.ed
                    .replace_range(TextRange::in_block(*block, *start, *end), &text);
                let doc = cx.ed.document();
                let o = buf::first_non_blank(doc, *block, *start);
                let le = buf::line_end(doc, Position::new(*block, *start));
                self.set_normal_caret(cx, Position::new(*block, o.min(le)));
            }
            Target::Lines(Lines::Cell { block, start, end })
                if content.linewise && !content.cell_lines =>
            {
                // Whole blocks never go into a cell (3.10): the lines go as
                // `dd` takes them, the blocks below the table.
                remove_cell_lines(cx, *block, *start, *end);
                put_range = Some(self.put_blocks_at(cx, content, *block + 1, count));
            }
            Target::Lines(Lines::Cell { block, start, end }) => {
                // The register's text goes in as lines of the cell.
                let text = vec![content.text(); count].join("\n");
                cx.ed.set_caret(Position::new(*block, *start));
                cx.ed
                    .replace_range(TextRange::in_block(*block, *start, *end), &text);
                let doc = cx.ed.document();
                let o = buf::first_non_blank(doc, *block, *start);
                let le = buf::line_end(doc, Position::new(*block, *start));
                self.set_normal_caret(cx, Position::new(*block, o.min(le)));
            }
            Target::Lines(l @ (Lines::Cells { .. } | Lines::Mixed { .. })) => {
                // The cells are emptied (never removed) and what the
                // register holds is pasted where typing would go; whole
                // blocks never into a cell (3.10): below the table when the
                // range started in it, else above it.
                let started_in_table =
                    buf::is_table(cx.ed.document(), l.start(cx.ed.document()).block);
                let at = empty_table_lines(cx, l);
                cx.ed.set_caret(at);
                if content.linewise
                    && !content.cell_lines
                    && !content.is_empty()
                    && buf::is_table(cx.ed.document(), at.block)
                {
                    let index = at.block + usize::from(started_in_table);
                    put_range = Some(self.put_blocks_at(cx, content, index, count));
                } else {
                    let place = place_in_cell(cx, at);
                    if !content.is_empty() {
                        let lines;
                        let fragment = if content.cell_lines {
                            lines = lines_for_a_cell(&content.fragment);
                            &lines
                        } else {
                            &content.fragment
                        };
                        for _ in 0..count {
                            cx.ed.paste_inserting(fragment);
                        }
                    }
                    let at = at_place(cx, at.block, place, at);
                    let doc = cx.ed.document();
                    let c = buf::clamp_normal(doc, doc.clamp_position(at));
                    self.set_normal_caret(cx, c);
                }
            }
        }
        let nothing_replaced = matches!(&target, Target::Chars(r) if r.is_empty());
        if !keep && !nothing_replaced {
            let small = match &target {
                Target::Chars(r) => r.start.block == r.end.block,
                Target::Lines(_) => false,
            };
            self.registers.delete(None, replaced, small, false, cx.host);
        }
        let c = cx.ed.selection().head;
        let (first, last) = put_range.unwrap_or((c, c));
        self.set_mark(cx, '[', first);
        self.set_mark(cx, ']', last);
        self.set_mark(cx, '.', first);
        // `gv` selects what was put, in the mode the selection had.
        if let Some(v) = self.last_visual.as_mut() {
            let doc = cx.ed.document();
            v.anchor = PlaceMark::at(doc, first);
            v.cursor = PlaceMark::at(doc, last);
        }
        self.set_mark(cx, '<', first);
        self.set_mark(cx, '>', last);
    }
}
