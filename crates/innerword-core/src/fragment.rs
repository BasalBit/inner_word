//! Clipboard fragments.

use crate::block::{Block, BlockId};
use crate::document::Document;
use crate::position::TextRange;
use crate::table::CellRect;
use crate::text;

/// A piece of rich text for the clipboard: a list of (possibly partial)
/// blocks with their kinds and inline attributes.
///
/// - A fragment copied from inside one block has one block; pasting it
///   inlines the text into the current block, which keeps its kind.
/// - A fragment spanning blocks has the tail of the first block, the whole
///   blocks in between, and the head of the last block (an empty block when
///   the copied range ended at offset 0 of a text block; a void block at
///   either end is included whole).
/// - [`Document::block_fragment`] copies whole blocks (Vim linewise yank);
///   [`EditorState::insert_blocks_at`](crate::EditorState::insert_blocks_at)
///   inserts them as whole blocks.
///
/// **Comment anchors never travel in fragments**: copying drops them and
/// pasting strips any that are present, so a thread is never duplicated.
/// Links and all other attributes are kept. Fragment blocks carry
/// [`BlockId::UNASSIGNED`]; pasting mints fresh ids.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fragment {
    pub(crate) blocks: Vec<Block>,
}

impl Fragment {
    /// A fragment from blocks (repaired, ids cleared, anchors stripped).
    pub fn new(blocks: Vec<Block>) -> Fragment {
        let mut out = Vec::with_capacity(blocks.len());
        for mut b in blocks {
            let extra = b.repair();
            out.push(b);
            if let Some(e) = extra {
                out.push(e);
            }
        }
        for b in &mut out {
            b.id = BlockId::UNASSIGNED;
            b.strip_comments();
            b.revision = 0;
        }
        Fragment { blocks: out }
    }

    /// A fragment from plain text: each line becomes a paragraph. Empty text
    /// gives an empty fragment.
    pub fn from_plain_text(text: &str) -> Fragment {
        let text = text::normalize_input(text);
        if text.is_empty() {
            return Fragment::default();
        }
        Fragment {
            blocks: text.split('\n').map(Block::paragraph).collect(),
        }
    }

    /// The blocks of the fragment.
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Whether the fragment holds no text and no void block.
    pub fn is_empty(&self) -> bool {
        self.blocks.iter().all(|b| b.is_empty() && !b.is_void())
    }

    /// Plain text: blocks joined by `\n`; void blocks become empty lines, a
    /// table its flat text ([`Block::flat_text`]: tab-separated rows, which
    /// a spreadsheet reads as cells).
    pub fn to_plain_text(&self) -> String {
        let mut out = String::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&b.flat_text());
        }
        out
    }

    /// Whether the fragment is a single block that does not stand apart
    /// (pasted inline as running text). A void block and a table never
    /// are ([`BlockKind::stands_apart`](crate::BlockKind::stands_apart)).
    pub fn is_inline(&self) -> bool {
        self.blocks.len() == 1 && !self.blocks[0].kind.stands_apart()
    }

    /// The fragment as a standalone document (fresh ids, default settings),
    /// so document exporters can also produce clipboard formats.
    pub fn to_document(&self) -> Document {
        Document::from_blocks(self.blocks.clone())
    }
}

impl Document {
    /// All blocks of the document as a fragment (without comment anchors),
    /// for example to paste a document produced by an importer.
    pub fn to_fragment(&self) -> Fragment {
        Fragment::new(self.blocks.clone())
    }
}

impl Document {
    /// Copies the whole blocks `range` (clamped) as a [`Fragment`], void
    /// blocks included: a linewise yank. Comment anchors are dropped. An
    /// empty range gives an empty fragment.
    pub fn block_fragment(&self, range: std::ops::Range<usize>) -> Fragment {
        let end = range.end.min(self.blocks.len());
        let start = range.start.min(end);
        let mut blocks: Vec<Block> = self.blocks[start..end].to_vec();
        for b in &mut blocks {
            b.id = BlockId::UNASSIGNED;
            b.strip_comments();
            b.revision = 0;
        }
        Fragment { blocks }
    }

    /// Copies `range` (clamped) as a [`Fragment`]. Comment anchors are
    /// dropped. Like deletion, a void block at either end of a multi-block
    /// range is included.
    pub fn fragment(&self, range: TextRange) -> Fragment {
        let s = self.clamp_position(range.start);
        let e = self.clamp_position(range.end);
        let (s, e) = if s <= e { (s, e) } else { (e, s) };
        if s == e {
            return Fragment::default();
        }
        let mut blocks = Vec::new();
        if s.block == e.block {
            let b = &self.blocks[s.block];
            blocks.extend(match (b.cell_at(s.offset), b.cell_at(e.offset)) {
                (Some((a, _)), Some((z, _))) if a != z => {
                    b.sub_table(&CellRect::spanning(a, z))
                }
                _ => Some(b.slice(s.offset..e.offset)),
            });
        } else {
            let first = &self.blocks[s.block];
            if first.kind.is_table() {
                // Its start at the table's very end (or at the one position
                // of an empty one-cell table) is after it; at offset 0
                // before it, so the table is copied whole; inside it, the
                // rows from there to the table's end.
                if s.offset < first.len() {
                    let row = first.cell_at(s.offset).map_or(0, |(c, _)| c.row);
                    let from = if s.offset == 0 { 0 } else { row };
                    blocks.extend(first.sub_table(&CellRect {
                        rows: from..first.row_count(),
                        columns: 0..first.column_count(),
                    }));
                }
            } else {
                blocks.push(first.slice(s.offset..first.len()));
            }
            for b in &self.blocks[s.block + 1..e.block] {
                if b.kind.stands_apart() {
                    let mut whole = b.clone();
                    whole.id = BlockId::UNASSIGNED;
                    blocks.push(whole);
                } else {
                    blocks.push(b.slice(0..b.len()));
                }
            }
            let last = &self.blocks[e.block];
            if last.kind.is_table() {
                // Its end at offset 0 is before the table; at its very end
                // after it, so the table is copied whole; inside it, the
                // rows from the table's start to there.
                if e.offset > 0 {
                    let row = last.cell_at(e.offset).map_or(0, |(c, _)| c.row);
                    let to = if e.offset == last.len() {
                        last.row_count()
                    } else {
                        row + 1
                    };
                    blocks.extend(last.sub_table(&CellRect {
                        rows: 0..to,
                        columns: 0..last.column_count(),
                    }));
                }
            } else {
                blocks.push(last.slice(0..e.offset));
            }
        }
        for b in &mut blocks {
            b.strip_comments();
            b.revision = 0;
        }
        Fragment { blocks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attrs::{CommentId, InlineAttrs};
    use crate::block::BlockKind;
    use crate::position::Position;

    #[test]
    fn plain_text_round_trip() {
        let f = Fragment::from_plain_text("a\r\nb\n");
        assert_eq!(f.blocks().len(), 3);
        assert_eq!(f.to_plain_text(), "a\nb\n");
        assert!(Fragment::from_plain_text("").is_empty());
        assert!(Fragment::from_plain_text("x").is_inline());
    }

    #[test]
    fn new_strips_anchors_and_ids() {
        let mut a = InlineAttrs::default();
        a.comments.insert(CommentId(1));
        let mut b = Block::paragraph("").with_span("x", a);
        b.id = BlockId(7);
        let f = Fragment::new(vec![b]);
        assert_eq!(f.blocks()[0].id(), BlockId::UNASSIGNED);
        assert!(f.blocks()[0].comment_ids().is_empty());
    }

    #[test]
    fn fragment_of_ranges() {
        let d = Document::from_blocks(vec![
            Block::with_text(BlockKind::heading(1), "Title"),
            Block::paragraph("body"),
            Block::new(BlockKind::Divider),
        ]);
        let f = d.fragment(TextRange::new(Position::new(0, 2), Position::new(1, 2)));
        assert_eq!(f.blocks().len(), 2);
        assert_eq!(f.blocks()[0].kind(), &BlockKind::heading(1));
        assert_eq!(f.to_plain_text(), "tle\nbo");
        let f = d.fragment(TextRange::new(Position::new(1, 0), Position::new(2, 0)));
        assert_eq!(f.to_plain_text(), "body\n");
        assert!(
            f.blocks()[1].is_void(),
            "a range ending on a void block includes it"
        );
        let lines = d.block_fragment(2..3);
        assert_eq!(lines.blocks().len(), 1);
        assert!(lines.blocks()[0].is_void());
        assert_eq!(d.block_fragment(0..2).to_plain_text(), "Title\nbody");
        assert!(d.block_fragment(5..9).blocks().is_empty());
        let f = d.fragment(TextRange::new(Position::new(1, 4), Position::new(1, 1)));
        assert_eq!(f.to_plain_text(), "ody");
        let whole = d.to_fragment();
        assert_eq!(whole.blocks().len(), 3);
        assert!(whole.blocks()[2].is_void());
        let back = whole.to_document();
        assert_eq!(back.plain_text(), d.plain_text());
        back.check_invariants().unwrap();
    }
}
