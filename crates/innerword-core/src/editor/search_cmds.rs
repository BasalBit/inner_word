//! Replace commands.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::history::EditKind;
use crate::position::{Position, Selection, TextRange};
use crate::search::SearchOptions;
use crate::text;

use super::{EditorState, inherited_attrs};

impl EditorState {
    /// Replaces `range` (clamped) with `replacement` and puts the caret at
    /// its end; one undo step (wrap several in an undo group for IME
    /// composition). A `\n` in the replacement is a soft line break.
    ///
    /// Attributes: inside one block, when the replacement has as many
    /// characters as the replaced text, each character keeps the attributes
    /// of the one it replaces (Vim `~`, `r`, case changes); otherwise the
    /// replacement takes the attributes of the first replaced character
    /// (comment anchors and link included). An empty `range` inserts with
    /// the pending attributes when the caret is there, else the inherited
    /// ones, exactly like typing (IME marked text uses this).
    ///
    /// **Text never moves between cells of a table**: inside one table
    /// block a range that crosses a cell edge is replaced cell by cell when
    /// the replacement lines up with the old text character for character
    /// (a separator facing any character, which is dropped, as the tab or
    /// line break of the flat text is), and otherwise not at all: then
    /// nothing changes and the answer is `false`
    /// ([`ACROSS_CELLS`](crate::table::ACROSS_CELLS) is the sentence for
    /// it). A range over several blocks with a table among them (covering
    /// cells of it, or only starting at its end or ending at its start),
    /// or one from a void block to the void block right above a table
    /// (whose deletion would leave the caret in the table's first cell),
    /// is the same: a replacement that lines up with its flat text
    /// ([`Document::text_in`](crate::Document::text_in)) character for
    /// character is made block by block, each block and each cell keeping
    /// its place (a case change over a table and the text around it); any
    /// other is refused, so no text outside a table ever moves into a cell.
    pub fn replace_range(&mut self, range: TextRange, replacement: &str) -> bool {
        let s = self.doc.clamp_position(range.start);
        let e = self.doc.clamp_position(range.end);
        let (s, e) = if s <= e { (s, e) } else { (e, s) };
        let rep = text::normalize_input(replacement).into_owned();
        if s == e && rep.is_empty() {
            return false;
        }
        let sb = &self.doc.blocks[s.block];
        if s < e && s.block == e.block && !sb.replacement_lines_up(s.offset..e.offset, &rep) {
            // Text never moves between cells of a table: a replacement
            // across a cell edge that does not line up changes nothing.
            return false;
        }
        if s.block != e.block
            && ((s.block..=e.block).any(|i| self.doc.blocks[i].kind.is_table())
                || self.deletion_lands_in_a_table(s, e))
        {
            // A table among the blocks, covered or only touched at an
            // edge, or right below blocks the deletion would remove whole:
            // block by block or not at all. A deletion and an insertion
            // would put the outside text into a cell (the caret lands in
            // the table's first cell when the blocks before it go whole)
            // or a line break before the text after it.
            return self.replace_block_by_block(s, e, &rep);
        }
        let attrs = if s < e {
            sb.attrs_at(s.offset)
                .cloned()
                .unwrap_or_else(|| inherited_attrs(sb, s.offset))
        } else if self.selection == Selection::caret(s) && self.pending.is_some() {
            self.current_attrs()
        } else {
            inherited_attrs(sb, s.offset)
        };
        self.edit(EditKind::Other, |ed| {
            let end = if s < e && s.block == e.block {
                let before = ed.doc.blocks[s.block].len();
                ed.update_block(s.block, |b| {
                    b.replace_text(s.offset..e.offset, &rep, &attrs);
                });
                let after = ed.doc.blocks[s.block].len();
                Position::new(s.block, (e.offset + after).saturating_sub(before))
            } else {
                let p = if s < e { ed.delete_range_impl(s, e) } else { s };
                let p = ed.leave_void(p);
                ed.insert_in_block(p, &rep, &attrs)
            };
            let o = text::ceil_grapheme_boundary(&ed.doc.blocks[end.block].text, end.offset);
            ed.caret_to(Position::new(end.block, o));
            ed.pending = None;
        })
    }

    /// Whether deleting `s..e` (over several blocks, no table among them)
    /// would leave the caret in a table: a range from a void block to a
    /// void block removes every block it touches
    /// ([`EditorState::delete_range_impl`]), and the caret goes to the
    /// block after them, where the insertion would then write into the
    /// first cell when that block is a table.
    fn deletion_lands_in_a_table(&self, s: Position, e: Position) -> bool {
        let blocks = &self.doc.blocks;
        blocks[s.block].kind.is_void()
            && blocks[e.block].kind.is_void()
            && blocks.get(e.block + 1).is_some_and(|b| b.kind.is_table())
    }

    /// A replacement of `s..e` (over several blocks, a table among them or
    /// right below them) made block by block, when it lines up with the flat text
    /// character for character; `false` and nothing changed otherwise.
    fn replace_block_by_block(&mut self, s: Position, e: Position, rep: &str) -> bool {
        let old = self.doc.text_in(TextRange::new(s, e));
        if old.chars().count() != rep.chars().count() {
            return false;
        }
        // Each block's part of the replacement: as many characters as its
        // part of the flat text has, the line break between two blocks
        // facing the character it faces (dropped).
        let mut parts: Vec<(usize, std::ops::Range<usize>, String)> = Vec::new();
        let mut chars = rep.chars();
        for i in s.block..=e.block {
            if i > s.block {
                chars.next();
            }
            let b = &self.doc.blocks[i];
            let from = if i == s.block { s.offset } else { 0 };
            let to = if i == e.block { e.offset } else { b.len() }.max(from);
            let n = b.text[from..to].chars().count();
            let part: String = chars.by_ref().take(n).collect();
            if from < to && b.text[from..to] != part {
                parts.push((i, from..to, part));
            }
        }
        if parts.is_empty() {
            return false;
        }
        self.edit(EditKind::Other, |ed| {
            for (i, range, part) in parts {
                let attrs = ed.doc.blocks[i]
                    .attrs_at(range.start)
                    .cloned()
                    .unwrap_or_default();
                ed.update_block(i, |b| {
                    b.replace_text(range, &part, &attrs);
                });
            }
            let end = ed.doc.clamp_position(e);
            ed.caret_to(end);
            ed.pending = None;
        })
    }

    /// Replaces every match of `query` with `replacement` as one undo step;
    /// returns the number of replacements. Attributes follow
    /// [`EditorState::replace_range`]: per character when the lengths in
    /// characters match, else those of the first replaced character
    /// (comment anchors included, so replacing commented text keeps the
    /// thread anchored). The selection is kept in place (moved to the start
    /// of a match it was inside).
    pub fn replace_all(&mut self, query: &str, opts: SearchOptions, replacement: &str) -> usize {
        let matches = self.doc.find_all(query, opts);
        if matches.is_empty() {
            return 0;
        }
        let rep = text::normalize_input(replacement).into_owned();
        let mut by_block: BTreeMap<usize, Vec<Range<usize>>> = BTreeMap::new();
        for m in &matches {
            by_block
                .entry(m.start.block)
                .or_default()
                .push(m.start.offset..m.end.offset);
        }
        let map_pos = |p: Position, by_block: &BTreeMap<usize, Vec<Range<usize>>>| -> Position {
            let Some(rs) = by_block.get(&p.block) else {
                return p;
            };
            let mut off = p.offset as isize;
            for r in rs.iter().rev() {
                if p.offset >= r.end {
                    off += rep.len() as isize - r.len() as isize;
                } else if p.offset > r.start {
                    off -= (p.offset - r.start) as isize;
                }
            }
            Position::new(p.block, off.max(0) as usize)
        };
        let sel = self.selection;
        let new_sel = Selection::new(map_pos(sel.anchor, &by_block), map_pos(sel.head, &by_block));
        self.edit(EditKind::Other, |ed| {
            for (i, rs) in &by_block {
                ed.update_block(*i, |b| {
                    for r in rs.iter().rev() {
                        let attrs = b.attrs_at(r.start).cloned().unwrap_or_default();
                        // A match never crosses a cell edge (the query
                        // holds no separator), so this is never refused.
                        b.replace_text(r.clone(), &rep, &attrs);
                    }
                });
            }
            ed.set_sel(new_sel);
        });
        matches.len()
    }
}
