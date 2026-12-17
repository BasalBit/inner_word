//! Copy, cut and paste.

use crate::block::{Block, BlockId};
use crate::fragment::Fragment;
use crate::history::EditKind;
use crate::position::Position;

use super::blocks::clean_fragment_blocks;
use super::tables::grid_of;
use super::text_cmds::Dir;
use super::{EditorState, inherited_attrs};

/// Joins two neighbouring blocks if possible. A non-void block with text
/// absorbs the other's text (keeping its own id and kind); an empty non-void
/// block gives way to the other block (which takes over its id); blocks
/// that stand apart (void blocks, tables) never merge.
fn join(a: Block, b: Block) -> Vec<Block> {
    if a.kind.stands_apart() || b.kind.stands_apart() {
        if !a.kind.stands_apart() && a.is_empty() {
            return vec![b];
        }
        if !b.kind.stands_apart() && b.is_empty() {
            return vec![a];
        }
        return vec![a, b];
    }
    if a.is_empty() {
        let mut r = b;
        r.id = a.id;
        r.mark_dirty();
        return vec![r];
    }
    let mut r = a;
    r.append(&b);
    vec![r]
}

impl EditorState {
    /// Whether [`EditorState::copy`] would give something: the selection is
    /// a range, or the caret is on an image.
    pub fn has_something_to_copy(&self) -> bool {
        !self.selection.is_collapsed() || self.selected_image().is_some()
    }

    /// The selection as a [`Fragment`] (without comment anchors). With the
    /// caret on an image ([`EditorState::selected_image`]) that is the
    /// image: a fragment of its one block, with its width, its alignment
    /// and its description, which [`EditorState::paste`] puts back as a
    /// block of its own. A caret anywhere else gives an empty fragment.
    pub fn copy(&self) -> Fragment {
        if let Some((index, _)) = self.selected_image() {
            return self.doc.block_fragment(index..index + 1);
        }
        self.doc.fragment(self.selection.range())
    }

    /// Copies the selection and deletes it (one undo step), as typing over
    /// it deletes it ([`EditorState::delete_selection_to_type`]): over
    /// blocks right above a table an empty paragraph stays, so a paste of
    /// the cut puts it back where it was and not into the table's first
    /// cell. With the caret on an image that is the image: its block is
    /// removed and the caret goes where Backspace on it leaves it (the end
    /// of the block before).
    pub fn cut(&mut self) -> Fragment {
        let f = self.copy();
        if let Some((index, _)) = self.selected_image() {
            self.edit(EditKind::Other, |ed| ed.remove_void(index, Dir::Backward));
        } else {
            // A paste of the cut goes back where it came from: over blocks
            // right above a table an empty paragraph stays there, so it
            // never goes into the table's first cell.
            self.delete_selection_to_type();
        }
        f
    }

    /// Pastes `fragment` at the selection (replacing it), as one undo step.
    ///
    /// - Into a code block: the fragment's plain text is inserted.
    /// - A single-block fragment is inlined: its text and attributes go into
    ///   the current block, which keeps its kind.
    /// - A multi-block fragment splits the current block at the caret. The
    ///   first fragment block joins the head (the head keeps its kind unless
    ///   it is empty, then it takes the fragment block's kind); the last
    ///   fragment block joins the tail (the joined block takes the fragment
    ///   block's kind unless that block is empty); blocks in between are
    ///   inserted whole. Void blocks and tables never merge: a fragment
    ///   that is one table goes in as a block of its own.
    /// - Into a table, a fragment of one table (cells copied here) or text
    ///   with a tab in it (cells copied from a spreadsheet: each block a
    ///   row, its tabs between the cells) fills the grid from the caret's
    ///   cell to the right and down, replacing what those cells hold, and
    ///   the table grows by rows and columns to take it all (past
    ///   [`MAX_ROWS`](crate::table::MAX_ROWS) or
    ///   [`MAX_COLUMNS`](crate::table::MAX_COLUMNS) what does not fit is
    ///   joined into the last row or column:
    ///   [`EditorState::paste_overflows_table`] says so beforehand); the
    ///   caret goes to the end of the last cell filled. Any other fragment
    ///   goes into the caret's cell as running text (several blocks joined
    ///   by line breaks, a table's cells by spaces), formatting kept; void
    ///   blocks (a picture, a divider) go below the table, the caret onto
    ///   the last of them.
    /// - Over cells the selection covers (a rectangle, or rows when it
    ///   runs out of a table) the selection is first deleted as typing
    ///   deletes it (the cells emptied, never removed), and the paste goes
    ///   where typing would: into the first covered cell when the
    ///   selection starts in the table. Over a selection that starts
    ///   outside every table it never goes into a cell: where deleting it
    ///   would leave the caret in a table, an empty paragraph stays above
    ///   the table and the paste goes there
    ///   ([`EditorState::delete_selection_to_type`]).
    ///
    /// Comment anchors in the fragment are dropped. The caret ends after the
    /// pasted content.
    pub fn paste(&mut self, fragment: &Fragment) -> bool {
        self.edit(EditKind::Other, |ed| ed.paste_impl(fragment))
    }

    /// Pastes `fragment` at the selection as [`EditorState::paste`] does,
    /// except that cells put into a table **insert and never replace**:
    /// what Vim's put does (`p`, `P`, a put over a Visual selection, Insert
    /// mode's `ctrl-r`), which adds text and never removes any. Where the
    /// caret is in a cell once the selection is deleted and the fragment is
    /// cells (one table, or text with a tab in it), its first cell with
    /// text goes in at the caret and every later one at the start of the
    /// cell that lies from the caret's cell as it lies from that first one
    /// in the fragment, the table growing to take them (`Block::insert_cells`
    /// has the whole rule); the caret goes to the end of the last cell put.
    /// Anything else is pasted as `paste` pastes it. One undo step.
    pub fn paste_inserting(&mut self, fragment: &Fragment) -> bool {
        self.edit(EditKind::Other, |ed| {
            ed.delete_selection_to_replace();
            let pos = ed.selection.head;
            let b = &ed.doc.blocks[pos.block];
            if b.kind.is_table() {
                let blocks = clean_fragment_blocks(fragment);
                if let Some(grid) = grid_of(&blocks)
                    && let Some((cell, range)) = b.cell_at(pos.offset)
                {
                    ed.pending = None;
                    if !grid
                        .iter()
                        .flatten()
                        .any(|b| !b.is_void() && !b.text.is_empty())
                    {
                        return;
                    }
                    let offset = pos.offset - range.start;
                    let mut end = None;
                    ed.update_block(pos.block, |b| end = b.insert_cells(cell, offset, grid));
                    if let Some((cell, offset)) = end {
                        let b = &ed.doc.blocks[pos.block];
                        let start = b.cell_range(cell).map_or(0, |r| r.start);
                        ed.caret_to(Position::new(pos.block, start + offset));
                    }
                    return;
                }
            }
            ed.paste_impl(fragment);
        })
    }

    pub(crate) fn paste_impl(&mut self, fragment: &Fragment) {
        self.delete_selection_to_replace();
        let blocks = clean_fragment_blocks(fragment);
        if blocks.is_empty() {
            return;
        }
        let pos = self.leave_void(self.selection.head);
        self.pending = None;
        let target = &self.doc.blocks[pos.block];
        if target.kind.is_table() {
            if let Some(grid) = grid_of(&blocks) {
                // Cells (a copied table, or tab-separated text): they fill
                // the grid from the caret's cell on, the table growing to
                // take them all.
                self.fill_from(pos, grid);
                return;
            }
            let (voids, texts): (Vec<Block>, Vec<Block>) =
                blocks.into_iter().partition(|b| b.is_void());
            let mut running = Block::new(crate::block::BlockKind::Paragraph);
            for b in &texts {
                if !running.text.is_empty() {
                    let at = running.len();
                    running.insert(at, "\n", &crate::attrs::InlineAttrs::default());
                }
                running.append(&b.as_running_text());
            }
            let before = target.len();
            self.update_block(pos.block, |b| b.insert_content(pos.offset, &running));
            let after = self.doc.blocks[pos.block].len();
            self.caret_to(Position::new(pos.block, pos.offset + after - before));
            if !voids.is_empty() {
                // A picture (or a divider) cannot go into a cell: it goes
                // below the table, as a picture inserted there does, and
                // the caret onto the last of them.
                let last = pos.block + voids.len();
                self.splice(pos.block + 1, 0, voids);
                self.caret_to(Position::new(last, 0));
            }
            return;
        }
        if target.kind.is_code() {
            let text = fragment.to_plain_text();
            let attrs = inherited_attrs(target, pos.offset);
            let p = self.insert_in_block(pos, &text, &attrs);
            self.caret_to(p);
            return;
        }
        if blocks.len() == 1 && !blocks[0].kind.stands_apart() {
            let f = &blocks[0];
            let len = f.len();
            self.update_block(pos.block, |b| b.insert_content(pos.offset, f));
            self.caret_to(Position::new(pos.block, pos.offset + len));
            return;
        }
        let mut left = target.clone();
        let right = left.split_off(pos.offset);
        let n = blocks.len();
        let mut it = blocks.into_iter();
        let first = it.next().expect("non-empty");
        let mut out = join(left, first);
        for _ in 1..n.saturating_sub(1) {
            out.push(it.next().expect("middle block"));
        }
        let last = if n > 1 {
            it.next().expect("last block")
        } else {
            out.pop().expect("joined block")
        };
        let caret_rel;
        if last.kind.stands_apart() {
            out.push(last);
            out.push(right);
            caret_rel = (out.len() - 1, 0);
        } else if last.is_empty() {
            out.push(right);
            caret_rel = (out.len() - 1, 0);
        } else {
            let mut m = last;
            let l = m.len();
            m.append(&right);
            out.push(m);
            caret_rel = (out.len() - 1, l);
        }
        // The pasted-into block's id survives: when its head gave way to a
        // void block, the block holding its tail takes the id.
        let target_id = self.doc.blocks[pos.block].id;
        if !out.iter().any(|b| b.id == target_id)
            && let Some(b) = out
                .iter_mut()
                .rev()
                .find(|b| !b.kind.stands_apart() && b.id == BlockId::UNASSIGNED)
        {
            b.id = target_id;
        }
        self.splice(pos.block, 1, out);
        self.caret_to(Position::new(pos.block + caret_rel.0, caret_rel.1));
    }
}
