//! Text insertion and deletion, Enter and Backspace semantics.

use crate::attrs::InlineAttrs;
use crate::block::{Block, BlockKind};
use crate::history::EditKind;
use crate::position::{Position, Selection, TextRange};
use crate::text::{self, char_class};

use super::tables::{TableEnd, covered_rect, table_end};
use super::{EditorState, inherited_attrs};
use crate::fragment::Fragment;
use crate::table::Cell;

/// Whether `offset` of a table block is at the start of a cell.
fn at_cell_start(b: &Block, offset: usize) -> bool {
    b.cell_at(offset).is_none_or(|(_, r)| r.start == offset)
}

/// Whether `offset` of a table block is at the end of a cell.
fn at_cell_end(b: &Block, offset: usize) -> bool {
    b.cell_at(offset).is_none_or(|(_, r)| r.end == offset)
}

/// Which way a removed void block hands over the caret.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dir {
    Backward,
    Forward,
}

/// Where Enter at `offset` of code text `t` cuts the text to leave the
/// block: `Some(cut)` when the caret is at the end, the last line is blank
/// and the line before it is blank too (blank = only spaces and tabs). The
/// text from `cut` on (those two lines and the line break before them) is
/// removed.
fn code_exit_cut(t: &str, offset: usize) -> Option<usize> {
    if offset != t.len() {
        return None;
    }
    let blank = |s: &str| s.chars().all(|c| c == ' ' || c == '\t');
    let last_start = text::line_start(t, offset);
    if last_start == 0 || !blank(&t[last_start..]) {
        return None;
    }
    let prev_start = text::line_start(t, last_start - 1);
    if !blank(&t[prev_start..last_start - 1]) {
        return None;
    }
    Some(prev_start.saturating_sub(1))
}

/// The kind of the block created after `kind` when a block is split (Enter):
/// list items continue (a to-do starts unchecked), a heading split at its end
/// continues as a paragraph, everything else keeps its kind.
pub(crate) fn continuation_kind(kind: &BlockKind, at_end: bool) -> BlockKind {
    match kind {
        BlockKind::Heading { .. } if at_end => BlockKind::Paragraph,
        BlockKind::TodoItem { .. } => BlockKind::TodoItem { checked: false },
        BlockKind::Divider | BlockKind::PageBreak | BlockKind::Image(_) => BlockKind::Paragraph,
        k => k.clone(),
    }
}

/// Splits the non-void block `b` at `offset` the way Enter does and returns
/// the two blocks; the caret belongs at the start of the second.
///
/// - At offset 0 of a block with text, the first is a new empty block (a
///   paragraph before a heading, else the continuation kind) and the second
///   is `b` itself, unchanged.
/// - At the end, the first is `b` unchanged and the second a new empty block
///   of the continuation kind.
/// - Otherwise `b` keeps the head and the second block holds the tail.
///
/// New blocks have no id; they copy alignment and indent, and the text size
/// override when the kind stays the same.
fn split_pieces(mut b: Block, offset: usize) -> (Block, Block) {
    let empty_like = |b: &Block, kind: BlockKind| {
        let mut nb = Block::new(kind);
        nb.alignment = b.alignment;
        nb.indent = b.indent;
        if nb.kind.same_type(&b.kind) {
            nb.text_size = b.text_size;
        }
        nb
    };
    if offset == 0 && !b.is_empty() {
        let kind = match &b.kind {
            BlockKind::Heading { .. } => BlockKind::Paragraph,
            k => continuation_kind(k, false),
        };
        let nb = empty_like(&b, kind);
        return (nb, b);
    }
    let at_end = offset >= b.len();
    let kind = continuation_kind(&b.kind, at_end);
    if at_end {
        let nb = empty_like(&b, kind);
        return (b, nb);
    }
    let mut second = b.split_off(offset);
    if second.kind != kind {
        if !second.kind.same_type(&kind) {
            second.text_size = None;
        }
        second.set_kind(kind);
    }
    (b, second)
}

impl EditorState {
    // ----- insertion ------------------------------------------------------------------

    /// Types `text` at the selection (replacing it), as keyboard or IME input.
    ///
    /// Control characters are normalised (`\r\n` and `\r` become `\n`). The
    /// new text takes the pending attributes, else the attributes of the
    /// preceding character (at the start of a block, of the following one);
    /// when it replaces a selection, the formatting of the first replaced
    /// character. Over a selection that starts outside every table the text
    /// never goes into a cell ([`EditorState::delete_selection_to_type`]).
    /// A link or comment anchor is only continued when typing
    /// strictly inside it. A `\n` splits the block like Enter (inside
    /// a code block it is a new line). Typing on a void block inserts a new
    /// paragraph after it. Consecutive typing coalesces into one undo step
    /// (broken at word starts). When a single character is typed, input
    /// rules and smart punctuation run afterwards as their own undo step.
    pub fn insert_text(&mut self, text: &str) -> bool {
        let text = text::normalize_input(text).into_owned();
        if text.is_empty() {
            return false;
        }
        let mut chars = text.chars();
        let single = match (chars.next(), chars.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        };
        let first = text.chars().next().map(char_class);
        let last = text.chars().next_back().map(char_class);
        let changed = self.edit(EditKind::Typing, |ed| {
            ed.set_tx_classes(first, last);
            ed.insert_text_impl(&text, true);
        });
        if changed && let Some(c) = single {
            self.apply_input_rules(c);
        }
        changed
    }

    /// Pastes plain `text` at the selection: like [`EditorState::insert_text`]
    /// but as its own undo step and without input rules. Into a cell of a
    /// table, text with a tab in it is cells (tab-separated rows, as a
    /// spreadsheet copies them): it fills the table from the caret's cell
    /// on, growing it as needed (see [`EditorState::paste`]).
    pub fn paste_plain_text(&mut self, text: &str) -> bool {
        let text = text::normalize_input(text).into_owned();
        self.edit(EditKind::Other, |ed| {
            if text.is_empty() {
                ed.delete_selection_impl();
            } else if text.contains('\t') && ed.selection_ends_in_a_table() {
                ed.delete_selection_to_replace();
                if ed.doc.blocks[ed.selection.head.block].kind.is_table() {
                    ed.paste_impl(&Fragment::from_plain_text(&text));
                } else {
                    ed.insert_text_impl(&text, true);
                }
            } else {
                ed.insert_text_impl(&text, true);
            }
        })
    }

    /// Inserts text at the selection; `\n` splits blocks when `split` and the
    /// block is not a code block.
    pub(crate) fn insert_text_impl(&mut self, text: &str, split: bool) {
        // Typing over a selection continues the formatting of the first
        // replaced character (retyping a bold word keeps it bold), unless
        // pending attributes say otherwise.
        let replaced = if !self.selection.is_collapsed() && self.pending.is_none() {
            // Over cells of a table: the first character of the cell the
            // text goes into (the top left of a rectangle), when it has one.
            let s = self.first_covered_cell().unwrap_or(self.selection.start());
            let b = &self.doc.blocks[s.block];
            let in_empty_cell =
                b.kind.is_table() && b.cell_at(s.offset).is_some_and(|(_, r)| r.is_empty());
            if in_empty_cell {
                None
            } else {
                b.attrs_at(s.offset).cloned()
            }
        } else {
            None
        };
        // Over a selection that starts outside a table the text never goes
        // into a cell (`delete_selection_to_replace`).
        self.delete_selection_to_replace();
        let mut pos = self.leave_void(self.selection.head);
        let mut attrs = self.insertion_attrs(pos);
        if let Some(r) = replaced {
            // The link and comment anchors still follow the neighbours: they
            // continue only when the typing is strictly inside them.
            attrs = InlineAttrs {
                link: attrs.link,
                comments: attrs.comments,
                ..r
            };
        }
        // A code block and a table are never split by a line break: in a
        // code block it is a new line, in a table a line break in the cell.
        let kind = &self.doc.blocks[pos.block].kind;
        let is_code = kind.is_code() || kind.is_table();
        if is_code || !split || !text.contains('\n') {
            pos = self.insert_in_block(pos, text, &attrs);
        } else {
            // Build every resulting block first and store them with a single
            // splice, so pasting many lines into a long document does not
            // shift the block list once per line.
            let mut cur = self.doc.blocks[pos.block].clone();
            let mut off = pos.offset;
            let mut out: Vec<Block> = Vec::new();
            for (i, line) in text.split('\n').enumerate() {
                if i > 0 {
                    let (first, second) = split_pieces(cur, off);
                    out.push(first);
                    cur = second;
                    off = 0;
                }
                if !line.is_empty() {
                    cur.insert(off, line, &attrs);
                    off += line.len();
                }
            }
            out.push(cur);
            let last = pos.block + out.len() - 1;
            self.splice(pos.block, 1, out);
            pos = Position::new(last, off);
        }
        let b = &self.doc.blocks[pos.block];
        let o = text::ceil_grapheme_boundary(&b.text, pos.offset);
        self.caret_to(Position::new(pos.block, o));
    }

    /// If `pos` is on a void block, inserts an empty paragraph after it and
    /// returns its start; otherwise returns `pos`.
    pub(crate) fn leave_void(&mut self, pos: Position) -> Position {
        if self.doc.blocks[pos.block].is_void() {
            self.splice(pos.block + 1, 0, vec![Block::new(BlockKind::Paragraph)]);
            Position::new(pos.block + 1, 0)
        } else {
            pos
        }
    }

    /// Inserts already-normalised single-block text; returns the end position.
    pub(crate) fn insert_in_block(
        &mut self,
        pos: Position,
        text: &str,
        attrs: &InlineAttrs,
    ) -> Position {
        if text.is_empty() {
            return pos;
        }
        self.update_block(pos.block, |b| b.insert(pos.offset, text, attrs));
        Position::new(pos.block, pos.offset + text.len())
    }

    /// Inserts a soft line break (`\n` inside the block; shift-enter).
    ///
    /// With the caret on a void block (a divider, a page break, an image)
    /// there is no text to break: it starts an empty paragraph **above**
    /// the block and puts the caret there
    /// ([`EditorState::insert_paragraph_beside_void`]). Enter starts the
    /// one below; between them there is a way to write on either side of
    /// a void block, also of one that is the first block of the document.
    pub fn insert_soft_break(&mut self) -> bool {
        if self.selection.is_collapsed() && self.doc.blocks[self.selection.head.block].is_void() {
            return self.insert_paragraph_beside_void(true);
        }
        self.edit(EditKind::Typing, |ed| {
            ed.set_tx_classes(Some(text::CharClass::Space), Some(text::CharClass::Space));
            ed.insert_text_impl("\n", false);
        })
    }

    /// Enter. Deletes the selection, then (where that deletion kept an
    /// empty paragraph above a table,
    /// [`EditorState::delete_selection_to_type`], that paragraph is the new
    /// line and nothing more happens):
    /// - on a void block: inserts a paragraph after it;
    /// - in a code block: inserts a new line keeping the current line's
    ///   leading whitespace; at the end of the block, when the last line and
    ///   the line before it are blank (empty or only spaces and tabs, as
    ///   auto-indent leaves them), it removes those two lines and exits into
    ///   a new paragraph after the block (a code block left empty by this
    ///   becomes that paragraph itself);
    /// - on an empty list item: outdents it one level, or turns it into a
    ///   paragraph at indent 0; on an empty quote: turns it into a paragraph;
    /// - at the start of a non-empty block: inserts an empty block before it
    ///   (a paragraph before a heading, an item of the same kind before an
    ///   item) and keeps the caret on the text;
    /// - in a table: a line break in the cell (a table is never split);
    /// - otherwise splits the block. The second half keeps the kind (a list
    ///   item continues, a to-do starts unchecked), except that splitting a
    ///   heading at its end starts a paragraph.
    ///
    /// The inline attributes active at the split carry over as pending
    /// attributes (without link and comment anchors).
    pub fn insert_paragraph_break(&mut self) -> bool {
        self.edit(EditKind::Other, |ed| ed.paragraph_break_impl())
    }

    fn paragraph_break_impl(&mut self) {
        if self.delete_selection_to_replace() {
            // Over blocks right above a table: the empty paragraph kept
            // there is the new line, the caret in it.
            return;
        }
        let pos = self.selection.head;
        let b = &self.doc.blocks[pos.block];
        let mut carry = self
            .pending
            .clone()
            .unwrap_or_else(|| inherited_attrs(b, pos.offset));
        carry.link = None;
        carry.comments.clear();
        if b.is_void() {
            let p = self.leave_void(pos);
            self.caret_to(p);
            return;
        }
        if b.kind.is_table() {
            if pos.block == 0 && pos.offset == 0 {
                // At the start of a table that opens the document: an
                // empty paragraph above it, the caret in it (the one way
                // to a line above such a table besides "Paragraph Above
                // Table").
                self.splice(0, 0, vec![Block::new(BlockKind::Paragraph)]);
                self.caret_to(Position::ZERO);
                return;
            }
            // A table is never split: Enter is a line break in the cell.
            let attrs = inherited_attrs(b, pos.offset);
            let p = self.insert_in_block(pos, "\n", &attrs);
            self.caret_to(p);
            return;
        }
        if b.kind.is_code() {
            self.code_enter(pos);
            return;
        }
        if b.is_empty() {
            if b.kind.is_list_item() {
                if b.indent > 0 {
                    let n = b.indent - 1;
                    self.update_block(pos.block, |b| b.set_indent(n));
                } else {
                    self.update_block(pos.block, |b| b.set_kind(BlockKind::Paragraph));
                }
                return;
            }
            if b.kind == BlockKind::Quote {
                self.update_block(pos.block, |b| b.set_kind(BlockKind::Paragraph));
                return;
            }
        }
        let p = self.split_block(pos);
        self.caret_to(p);
        self.set_pending(carry);
    }

    fn code_enter(&mut self, pos: Position) {
        let b = &self.doc.blocks[pos.block];
        let t = &b.text;
        let o = pos.offset;
        if let Some(cut) = code_exit_cut(t, o) {
            let len = t.len();
            let i = pos.block;
            if cut == 0 {
                // Nothing but blank lines: the block itself becomes the paragraph.
                self.update_block(i, |b| {
                    b.remove(0..len);
                    b.set_kind(BlockKind::Paragraph);
                });
                self.caret_to(Position::new(i, 0));
            } else {
                self.update_block(i, |b| b.remove(cut..len));
                self.splice(i + 1, 0, vec![Block::new(BlockKind::Paragraph)]);
                self.caret_to(Position::new(i + 1, 0));
            }
            return;
        }
        let ls = text::line_start(t, o);
        let indent: String = t[ls..o]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let ins = format!("\n{indent}");
        let attrs = inherited_attrs(b, o);
        let p = self.insert_in_block(pos, &ins, &attrs);
        self.caret_to(p);
    }

    /// Leaves the current block: inserts an empty paragraph after the block
    /// at the selection end and moves the caret there (for code blocks,
    /// quotes and lists).
    pub fn exit_block(&mut self) -> bool {
        self.edit(EditKind::Other, |ed| {
            let i = ed.selection.end().block;
            ed.splice(i + 1, 0, vec![Block::new(BlockKind::Paragraph)]);
            ed.caret_to(Position::new(i + 1, 0));
        })
    }

    /// Splits the block at `pos` (see [`EditorState::insert_paragraph_break`]
    /// for the kind rules) and returns the start of the second block.
    pub(crate) fn split_block(&mut self, pos: Position) -> Position {
        let b = &self.doc.blocks[pos.block];
        if b.is_void() {
            return self.leave_void(pos);
        }
        if b.kind.is_table() {
            // Never split: a paragraph after the table instead.
            self.splice(pos.block + 1, 0, vec![Block::new(BlockKind::Paragraph)]);
            return Position::new(pos.block + 1, 0);
        }
        let at_start = pos.offset == 0 && !b.is_empty();
        let at_end = pos.offset >= b.len();
        let (first, second) = split_pieces(b.clone(), pos.offset);
        if at_start {
            // Only the new empty block is stored: the block with the text
            // keeps its id and its revision stamp.
            self.splice(pos.block, 0, vec![first]);
        } else if at_end {
            self.splice(pos.block + 1, 0, vec![second]);
        } else {
            self.splice(pos.block, 1, vec![first, second]);
        }
        Position::new(pos.block + 1, 0)
    }

    // ----- deletion -------------------------------------------------------------------

    /// Deletes the selection. Returns false when it is collapsed.
    ///
    /// Across blocks the head of the first block and the tail of the last
    /// merge into the first block, which keeps its id and kind. One case is
    /// different: a selection of whole blocks, from offset 0 of one block to
    /// offset 0 of a later text block (what shift-down or a linewise Vim
    /// motion selects), removes exactly those blocks; the block the
    /// selection ends at keeps its id, kind and content. A void block at
    /// either end of the selection is deleted with it (a void block's one
    /// position means "before it" at the start of a range and "after it" at
    /// the end), so select-all deletes a trailing divider too.
    pub fn delete_selection(&mut self) -> bool {
        self.edit(EditKind::Other, |ed| ed.delete_selection_impl())
    }

    /// Deletes `range` (clamped) and puts the caret at its start.
    pub fn delete_range(&mut self, range: TextRange) -> bool {
        let s = self.doc.clamp_position(range.start);
        let e = self.doc.clamp_position(range.end);
        self.edit(EditKind::Other, |ed| {
            ed.set_sel(Selection::new(s, e));
            ed.delete_selection_impl();
        })
    }

    pub(crate) fn delete_selection_impl(&mut self) {
        let r = self.selection.range();
        if r.is_empty() {
            return;
        }
        let p = self.delete_range_impl(r.start, r.end);
        self.caret_to(p);
    }

    /// Deletes the selection for something that takes its place: typed or
    /// pasted text, a link, a line break, the text an input method
    /// composes. It is [`EditorState::delete_selection`] with one
    /// difference: **text that replaces a selection which starts outside a
    /// table never goes into a cell.** Where the deletion would leave the
    /// caret in a table only because the blocks before it went whole (a
    /// range from a divider to the divider right above it, from a
    /// paragraph's start to the table's start or into its rows, from after
    /// one table into the next), an empty paragraph stays there, above the
    /// table, with the caret in it. A selection that starts in a table
    /// (its rows, its cells, a rectangle) is deleted as before and the
    /// text goes into its first covered cell. Delete and Backspace keep
    /// the plain rule (no paragraph is left behind,
    /// docs/tables-design.md 3.4). One undo step; false when the selection
    /// is collapsed.
    pub fn delete_selection_to_type(&mut self) -> bool {
        self.edit(EditKind::Other, |ed| {
            ed.delete_selection_to_replace();
        })
    }

    /// [`EditorState::delete_selection_to_type`] inside a transaction;
    /// true when it kept an empty paragraph above a table (the caret is
    /// in it).
    pub(crate) fn delete_selection_to_replace(&mut self) -> bool {
        let r = self.selection.range();
        if r.is_empty() {
            return false;
        }
        let first = &self.doc.blocks[r.start.block];
        let starts_in_a_table = first.kind.is_table()
            && (r.start.block == r.end.block
                || matches!(table_end(first, r.start.offset, true), TableEnd::Inside(_)));
        self.delete_selection_impl();
        let h = self.selection.head;
        if starts_in_a_table || !self.doc.blocks[h.block].kind.is_table() {
            return false;
        }
        self.splice(h.block, 0, vec![Block::new(BlockKind::Paragraph)]);
        self.caret_to(Position::new(h.block, 0));
        true
    }

    /// Deletes `s..e` (valid, ordered) and returns where the caret goes.
    ///
    /// Across blocks: the head of the first block and the tail of the last
    /// block merge into the first block (keeping its id and kind). A range
    /// of whole blocks (from offset 0 to offset 0 of a later text block)
    /// removes exactly those blocks and leaves the last one untouched. A
    /// void block at either end of a range is part of it and is removed
    /// (its one position stands for "before it" as a start and "after it"
    /// as an end), so a selection made with shift-arrows onto a divider, or
    /// select-all in a document ending with one, deletes it.
    ///
    /// **A table at either end** (its shape never changes by a deletion,
    /// and it is never merged): an end at a table's offset 0 is before it
    /// and one at its end after it, for a start in an empty one-cell table
    /// after it and for an end there before it. A table the range covers
    /// from outside (from before it, or to after it) is removed whole, as a
    /// void block at an end is; a table with an end inside it has the rows
    /// the range covers emptied (from the start's row to its last row, or
    /// from its first row to the end's row) and keeps its shape, and the
    /// rest of the range is deleted without being merged into it. The
    /// caret then goes to the first emptied cell when the range starts in
    /// a table. With both ends in one table, in two cells, the rectangle of
    /// cells between them is emptied (each cell whole, nothing outside it:
    /// what [`Document::fragment`](crate::document::Document::fragment)
    /// copies), and the caret goes to its first cell.
    pub(crate) fn delete_range_impl(&mut self, s: Position, e: Position) -> Position {
        // What is covered of a table at either end, by the one rule of
        // `tables::table_end` and `tables::covered_rect` that the selected
        // ranges and the cells drawn selected read too.
        if s.block == e.block {
            if let Some(rect) = covered_rect(&self.doc, s, e, s.block) {
                // Two cells of one table: the rectangle of cells between
                // them is emptied, each cell whole and nothing outside it,
                // as a copy takes it; the caret to its first cell.
                let first = Cell::new(rect.rows.start, rect.columns.start);
                self.update_block(s.block, |b| b.empty_cells(&rect));
                let at = self.doc.blocks[s.block]
                    .cell_range(first)
                    .map_or(s.offset, |r| r.start);
                return Position::new(s.block, at);
            }
            if s.offset < e.offset {
                // In a table, `Block::remove` keeps every separator.
                self.update_block(s.block, |b| b.remove(s.offset..e.offset));
            }
            return s;
        }
        let mut s = s;
        let mut caret = None;
        let first = &self.doc.blocks[s.block];
        if first.kind.is_table() {
            match table_end(first, s.offset, true) {
                // Before the table: it is covered whole (below).
                TableEnd::Before => {}
                // After the table: nothing of it is covered.
                TableEnd::After => s = Position::new(s.block + 1, 0),
                // Inside it: its rows from here on are emptied.
                TableEnd::Inside(c) => {
                    let len = first.len();
                    let from = first.cell_range(Cell::new(c.row, 0)).map_or(0, |r| r.start);
                    self.update_block(s.block, |b| b.remove(from..len));
                    caret = Some(Position::new(s.block, from));
                    s = Position::new(s.block + 1, 0);
                }
            }
        }
        let last = &self.doc.blocks[e.block];
        let mut before_table = false;
        if last.kind.is_table() {
            match table_end(last, e.offset, false) {
                // Before the table: nothing of it is covered.
                TableEnd::Before => before_table = true,
                // After the table: it is covered whole (below).
                TableEnd::After => {}
                // Inside it: its rows up to here are emptied.
                TableEnd::Inside(c) => {
                    let to = last
                        .cell_range(Cell::new(c.row, last.column_count() - 1))
                        .map_or(last.len(), |r| r.end);
                    self.update_block(e.block, |b| b.remove(0..to));
                    before_table = true;
                }
            }
        }
        if before_table {
            // The range ends just before the table, which stays: the blocks
            // from the start up to it go, the first one only from the
            // start on when that is inside its text. Nothing is merged.
            if s.block >= e.block {
                return caret.unwrap_or(s);
            }
            let p = if s.offset == 0 {
                self.splice(s.block, e.block - s.block, Vec::new());
                Position::new(s.block, 0)
            } else {
                let len = self.doc.blocks[s.block].len();
                if s.offset < len {
                    self.update_block(s.block, |b| b.remove(s.offset..len));
                }
                self.splice(s.block + 1, e.block - s.block - 1, Vec::new());
                s
            };
            return caret.unwrap_or(p);
        }
        if s >= e {
            // The start moved past a table onto the end itself. When that
            // is a void block's one position it is still covered, as a void
            // block at an end always is, and as a copy of the range takes
            // it: cut must not leave behind what it copied.
            if s == e && self.doc.blocks[e.block].kind.is_void() {
                let p = self.remove_whole(e.block, e.block);
                return caret.unwrap_or(p);
            }
            return caret.unwrap_or(s);
        }
        let p = self.delete_whole_or_merge(s, e);
        caret.unwrap_or(p)
    }

    /// [`EditorState::delete_range_impl`] once a table at an end is
    /// settled: a table at either end is now covered whole (at offset 0 as
    /// the start, at its end as the end).
    fn delete_whole_or_merge(&mut self, s: Position, e: Position) -> Position {
        if s.block == e.block {
            if self.doc.blocks[s.block].kind.is_table() {
                // From its start to its end: covered whole.
                return self.remove_whole(s.block, e.block);
            }
            if s.offset < e.offset {
                self.update_block(s.block, |b| b.remove(s.offset..e.offset));
            }
            return s;
        }
        let first = &self.doc.blocks[s.block];
        let last = &self.doc.blocks[e.block];
        let first_void = first.kind.stands_apart();
        let last_void = last.kind.stands_apart();
        if first_void && last_void {
            return self.remove_whole(s.block, e.block);
        }
        if first_void || (s.offset == 0 && e.offset == 0 && !last_void) {
            // The range starts on a void block, or covers whole blocks only
            // (it ends at the very start of a text block): the blocks before
            // the last one go, and the last block keeps its id and kind.
            if e.offset > 0 {
                self.update_block(e.block, |b| b.remove(0..e.offset));
            }
            self.splice(s.block, e.block - s.block, Vec::new());
            return Position::new(s.block, 0);
        }
        if last_void {
            let len = self.doc.blocks[s.block].len();
            if s.offset < len {
                self.update_block(s.block, |b| b.remove(s.offset..len));
            }
            self.splice(s.block + 1, e.block - s.block, Vec::new());
            return s;
        }
        debug_assert!(
            !self.doc.blocks[s.block].kind.stands_apart()
                && !self.doc.blocks[e.block].kind.stands_apart(),
            "a merge reached a block that stands apart"
        );
        let mut merged = self.doc.blocks[s.block].clone();
        let len = merged.len();
        merged.remove(s.offset..len);
        let last = &self.doc.blocks[e.block];
        let tail = last.slice(e.offset..last.len());
        merged.append(&tail);
        merged.mark_dirty();
        self.splice(s.block, e.block - s.block + 1, vec![merged]);
        s
    }

    /// Removes blocks `from..=to` whole; a document left empty gets an
    /// empty paragraph. Returns where the caret goes: the start of the
    /// block after them, else the end of the block before; when that is a
    /// table (which would take what is typed next into its last cell) an
    /// empty paragraph after it, as a table that ends a document has one
    /// when it is made.
    pub(crate) fn remove_whole(&mut self, from: usize, to: usize) -> Position {
        let n = to - from + 1;
        if n == self.doc.blocks.len() {
            self.splice(0, n, vec![Block::new(BlockKind::Paragraph)]);
            return Position::ZERO;
        }
        self.splice(from, n, Vec::new());
        if from < self.doc.blocks.len() {
            Position::new(from, 0)
        } else if self.doc.blocks[from - 1].kind.is_table() {
            self.splice(from, 0, vec![Block::new(BlockKind::Paragraph)]);
            Position::new(from, 0)
        } else {
            let i = from - 1;
            Position::new(i, self.doc.blocks[i].len())
        }
    }

    /// Removes the void block at `index`; the caret goes to the end of the
    /// previous block (`Backward`) or the start of the next (`Forward`).
    pub(crate) fn remove_void(&mut self, index: usize, dir: Dir) {
        if self.doc.blocks.len() == 1 {
            self.splice(0, 1, vec![Block::new(BlockKind::Paragraph)]);
            self.caret_to(Position::ZERO);
            return;
        }
        self.splice(index, 1, Vec::new());
        let n = self.doc.blocks.len();
        let p = match dir {
            Dir::Backward if index > 0 => {
                Position::new(index - 1, self.doc.blocks[index - 1].len())
            }
            Dir::Backward => Position::ZERO,
            Dir::Forward if index < n => Position::new(index, 0),
            Dir::Forward => Position::new(n - 1, self.doc.blocks[n - 1].len()),
        };
        self.caret_to(p);
    }

    /// Merges block `i + 1` into block `i` (keeping block `i`'s id and kind).
    /// Never a block that stands apart: its callers ask first (a debug build
    /// asserts it), and were one ever asked, nothing is merged.
    fn merge_with_next(&mut self, i: usize) {
        let stands_apart =
            self.doc.blocks[i].kind.stands_apart() || self.doc.blocks[i + 1].kind.stands_apart();
        debug_assert!(!stands_apart, "a merge reached a block that stands apart");
        if stands_apart {
            return;
        }
        let mut a = self.doc.blocks[i].clone();
        let b = self.doc.blocks[i + 1].clone();
        a.append(&b);
        a.mark_dirty();
        self.splice(i, 2, vec![a]);
    }

    /// Backspace. With a selection, deletes it. Inside text, deletes the
    /// previous grapheme. On a void block, removes the block. At the start of
    /// a block: an indented list item or paragraph outdents; a list item,
    /// heading or quote becomes a paragraph; a code block becomes paragraphs
    /// (one per line); a paragraph merges into the previous block (which
    /// keeps its id and kind), or removes it if that is a divider, a page
    /// break or an empty block above a paragraph with text (so deleting the
    /// empty line under a heading's empty sibling never restyles the text).
    ///
    /// **An image above is selected first, not removed**: at the start of a
    /// paragraph below an image the caret goes onto the image, and only the
    /// next Backspace (now on the image) removes it. A picture is not
    /// deleted by one key press too many at the start of a line. An empty
    /// paragraph the caret was in goes in the same step (the line was
    /// deleted); from a paragraph with text only the caret moves, the
    /// document is as it was and the result is `false`.
    pub fn backspace(&mut self) -> bool {
        if !self.selection.is_collapsed() {
            return self.delete_selection();
        }
        let pos = self.selection.head;
        let b = &self.doc.blocks[pos.block];
        if b.kind.is_table() && at_cell_start(b, pos.offset) {
            // A cell edge is a wall: nothing merges two cells.
            return false;
        }
        if !b.is_void() && pos.offset > 0 {
            let start = text::prev_grapheme_boundary(&b.text, pos.offset);
            let class = b.text[start..pos.offset].chars().next().map(char_class);
            return self.edit(EditKind::Backspace, |ed| {
                ed.set_tx_classes(class, class);
                ed.update_block(pos.block, |b| b.remove(start..pos.offset));
                ed.caret_to(Position::new(pos.block, start));
            });
        }
        if b.kind == BlockKind::Paragraph
            && b.indent == 0
            && pos.block > 0
            && self.doc.blocks[pos.block - 1].kind.is_image()
        {
            return self.select_image_beside(pos.block, pos.block - 1);
        }
        if b.kind == BlockKind::Paragraph
            && b.indent == 0
            && pos.block > 0
            && self.doc.blocks[pos.block - 1].kind.is_table()
        {
            // Into the table's last cell, at its end; nothing is merged.
            let table = pos.block - 1;
            let end = Position::new(table, self.doc.blocks[table].len());
            return self.go_beside(pos.block, end);
        }
        self.edit(EditKind::Other, |ed| ed.backspace_at_block_start(pos.block))
    }

    /// The caret, in the text block `from`, goes to `to` in the table right
    /// above or below it instead of merging the two (see
    /// [`EditorState::backspace`] and [`EditorState::delete_forward`]). An
    /// empty `from` is removed in the same step, which is then one undo
    /// step; otherwise nothing but the selection changes. Returns whether
    /// the document changed.
    fn go_beside(&mut self, from: usize, to: Position) -> bool {
        if self.doc.blocks[from].is_empty() {
            return self.edit(EditKind::Other, |ed| {
                ed.splice(from, 1, Vec::new());
                let block = if to.block > from {
                    to.block - 1
                } else {
                    to.block
                };
                ed.caret_to(Position::new(block, to.offset));
            });
        }
        self.set_caret(to);
        false
    }

    /// The caret, in the text block `from`, goes onto the image at block
    /// `image` right above or below it instead of deleting it (see
    /// [`EditorState::backspace`]). An empty `from` is removed in the same
    /// step, which is then one undo step; otherwise nothing but the
    /// selection changes. Returns whether the document changed.
    fn select_image_beside(&mut self, from: usize, image: usize) -> bool {
        if self.doc.blocks[from].is_empty() {
            return self.edit(EditKind::Other, |ed| {
                ed.splice(from, 1, Vec::new());
                let image = if image > from { image - 1 } else { image };
                ed.caret_to(Position::new(image, 0));
            });
        }
        self.set_caret(Position::new(image, 0));
        false
    }

    fn backspace_at_block_start(&mut self, i: usize) {
        let b = &self.doc.blocks[i];
        if b.is_void() {
            self.remove_void(i, Dir::Backward);
            return;
        }
        match &b.kind {
            k if k.is_list_item() && b.indent > 0 => {
                let n = b.indent - 1;
                self.update_block(i, |b| b.set_indent(n));
            }
            k if k.is_list_item() || matches!(k, BlockKind::Heading { .. } | BlockKind::Quote) => {
                self.update_block(i, |b| b.set_kind(BlockKind::Paragraph));
            }
            BlockKind::CodeBlock { .. } => {
                self.convert_blocks(i..i + 1, &BlockKind::Paragraph);
                self.caret_to(Position::new(i, 0));
            }
            _ if b.indent > 0 => {
                let n = b.indent - 1;
                self.update_block(i, |b| b.set_indent(n));
            }
            _ => {
                if i == 0 {
                    return;
                }
                let prev = &self.doc.blocks[i - 1];
                if prev.kind.is_table() {
                    // Never merged into a table (`backspace` goes into it
                    // first; this is the safety net).
                    self.caret_to(Position::new(i - 1, prev.len()));
                    return;
                }
                if prev.is_void() || (prev.is_empty() && !b.is_empty()) {
                    // A void block, or an empty block above text, is simply
                    // removed: the block with the text keeps its id and kind.
                    // (An image never gets here: `backspace` selects it.)
                    self.splice(i - 1, 1, Vec::new());
                    self.caret_to(Position::new(i - 1, 0));
                } else {
                    let len = self.doc.blocks[i - 1].len();
                    self.merge_with_next(i - 1);
                    self.caret_to(Position::new(i - 1, len));
                }
            }
        }
    }

    /// Forward delete. With a selection, deletes it. Inside text, deletes the
    /// next grapheme. On a void block, removes the block. At the end of a
    /// block, merges the next block into this one, which keeps its id and
    /// kind (or removes the next block if it is a divider or a page break).
    /// In an empty block above a block with text, removes the empty block
    /// instead, so the text below keeps its kind (a heading stays a
    /// heading).
    ///
    /// **An image below is selected first, not removed**, as
    /// [`EditorState::backspace`] does with an image above: at the end of
    /// a block above an image the caret goes onto the image, and the next
    /// press removes it. An empty block the caret was in goes in the same
    /// step; from a block with text only the caret moves and the result is
    /// `false`.
    pub fn delete_forward(&mut self) -> bool {
        if !self.selection.is_collapsed() {
            return self.delete_selection();
        }
        let pos = self.selection.head;
        let b = &self.doc.blocks[pos.block];
        if b.is_void() {
            return self.edit(EditKind::Other, |ed| {
                ed.remove_void(pos.block, Dir::Forward)
            });
        }
        if b.kind.is_table() && at_cell_end(b, pos.offset) {
            // A cell edge is a wall, the end of the last cell included: an
            // empty one-cell table above text is never removed as "an empty
            // block above text".
            return false;
        }
        if pos.offset < b.len() {
            let end = text::next_grapheme_boundary(&b.text, pos.offset);
            let class = b.text[pos.offset..end].chars().next().map(char_class);
            return self.edit(EditKind::DeleteForward, |ed| {
                ed.set_tx_classes(class, class);
                ed.update_block(pos.block, |b| b.remove(pos.offset..end));
                ed.caret_to(pos);
            });
        }
        if pos.block + 1 >= self.doc.blocks.len() {
            return false;
        }
        if self.doc.blocks[pos.block + 1].kind.is_image() {
            return self.select_image_beside(pos.block, pos.block + 1);
        }
        if self.doc.blocks[pos.block + 1].kind.is_table() {
            // Into the table's first cell; nothing is merged.
            return self.go_beside(pos.block, Position::new(pos.block + 1, 0));
        }
        self.edit(EditKind::Other, |ed| {
            let next = &ed.doc.blocks[pos.block + 1];
            if next.is_void() {
                ed.splice(pos.block + 1, 1, Vec::new());
            } else if pos.offset == 0 && !next.is_empty() {
                // An empty block above text is simply removed: the block
                // with the text keeps its id and kind.
                ed.splice(pos.block, 1, Vec::new());
            } else {
                ed.merge_with_next(pos.block);
            }
            ed.caret_to(pos);
        })
    }

    /// Option-backspace: deletes back to the start of the word before the
    /// caret within the block; at the start of a block behaves like
    /// [`EditorState::backspace`].
    pub fn delete_word_backward(&mut self) -> bool {
        if !self.selection.is_collapsed() {
            return self.delete_selection();
        }
        let pos = self.selection.head;
        let b = &self.doc.blocks[pos.block];
        if b.is_void() || pos.offset == 0 || (b.kind.is_table() && at_cell_start(b, pos.offset)) {
            return self.backspace();
        }
        // Never past the start of the cell.
        let floor = b.cell_at(pos.offset).map_or(0, |(_, r)| r.start);
        let start = text::word_start_before(&b.text, pos.offset)
            .unwrap_or(0)
            .max(floor);
        self.delete_range(TextRange::in_block(pos.block, start, pos.offset))
    }

    /// Option-delete: deletes to the end of the word after the caret within
    /// the block; at the end of a block behaves like
    /// [`EditorState::delete_forward`].
    pub fn delete_word_forward(&mut self) -> bool {
        if !self.selection.is_collapsed() {
            return self.delete_selection();
        }
        let pos = self.selection.head;
        let b = &self.doc.blocks[pos.block];
        if b.is_void() || pos.offset >= b.len() || (b.kind.is_table() && at_cell_end(b, pos.offset))
        {
            return self.delete_forward();
        }
        // Never past the end of the cell.
        let ceiling = b.cell_at(pos.offset).map_or(b.len(), |(_, r)| r.end);
        let end = text::word_end_after(&b.text, pos.offset)
            .unwrap_or(b.len())
            .min(ceiling);
        self.delete_range(TextRange::in_block(pos.block, pos.offset, end))
    }

    /// Deletes back to the start of the hard line (cmd-backspace uses the
    /// visual line, which the UI computes and passes to
    /// [`EditorState::delete_range`]). At a line start behaves like backspace.
    pub fn delete_to_line_start(&mut self) -> bool {
        if !self.selection.is_collapsed() {
            return self.delete_selection();
        }
        let pos = self.selection.head;
        let b = &self.doc.blocks[pos.block];
        let start = text::line_start(&b.text, pos.offset);
        if b.is_void() || start == pos.offset {
            return self.backspace();
        }
        self.delete_range(TextRange::in_block(pos.block, start, pos.offset))
    }

    /// Deletes to the end of the hard line (ctrl-k). At a line end behaves
    /// like forward delete.
    pub fn delete_to_line_end(&mut self) -> bool {
        if !self.selection.is_collapsed() {
            return self.delete_selection();
        }
        let pos = self.selection.head;
        let b = &self.doc.blocks[pos.block];
        let end = text::line_end(&b.text, pos.offset);
        if b.is_void() || end == pos.offset {
            return self.delete_forward();
        }
        self.delete_range(TextRange::in_block(pos.block, pos.offset, end))
    }
}
