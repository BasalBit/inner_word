//! Randomised tests: long seeded sequences of commands on random (often
//! out-of-range or mid-character) selections.
//!
//! - `random_command_sequences` / `long_random_sequences`: invariants are
//!   checked after every step, change reports are checked against block
//!   revision stamps, then everything is undone (must equal the original
//!   document) and redone (must equal the final one).
//! - `every_command_undoes_exactly`: every single command is undone and
//!   redone on the spot, and must restore the document, the selection and
//!   every block's `(id, revision)` exactly.
//! - Documents and fragments round-trip through JSON; corrupted JSON never
//!   panics.
//!
//! `INNERWORD_CORE_SEEDS=n` runs `n` seeds instead of the default.

use std::collections::HashMap;

use innerword_core::{
    Alignment, Block, BlockId, BlockKind, CommentId, Document, EditorOptions, EditorState,
    Fragment, Highlight, Image, ImageId, ImageWidth, InlineAttrs, InlineStyle, Movement, Position,
    Rgb, SearchOptions, Selection, Table, TextRange,
};

/// xorshift64*: small, deterministic, good enough for test generation.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

fn seeds(default: u64) -> u64 {
    std::env::var("INNERWORD_CORE_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

const PIECES: &[&str] = &[
    "a",
    "b",
    "word",
    " ",
    "  ",
    "é",
    "e\u{301}",
    "\u{1F469}\u{200D}\u{1F469}\u{200D}\u{1F467}",
    "中文",
    "שלום",
    "\n",
    "\u{1100}",
    "\u{1161}",
    "\u{1F1EB}\u{1F1F7}",
    "*",
    "**",
    "_",
    "`",
    "#",
    "-",
    "\"",
    "'",
    ".",
    "=",
    "~",
    "1.",
    "[ ]",
    ">",
    "x",
    "\t",
    "\r\n",
    "Σ",
    "ς",
    "İ",
    "  \n",
    "\u{0}",
    "\u{2028}",
    "a\u{308}\u{301}",
];

const TYPED: &[&str] = &[
    "a",
    "b",
    "c",
    " ",
    " ",
    " ",
    "*",
    "_",
    "`",
    "~",
    "=",
    "#",
    "-",
    "\"",
    "'",
    ".",
    "1",
    ")",
    "[",
    "]",
    "x",
    ">",
    "é",
    "\u{301}",
    "中",
    "ש",
    "\u{1F600}",
    "\u{200D}",
    "\u{1100}",
    "\u{1161}",
    "+",
    "\u{1F1EB}",
    "(",
    "\t",
];

/// An image with values from all over their ranges, and beyond: whoever
/// takes it has to bring them into range.
fn random_image(r: &mut Rng) -> Image {
    let mut image = Image::new(
        ImageId::from_bytes([r.below(4) as u8; 16]),
        *r.pick(&[
            (800, 600),
            (1170, 2532),
            (1, 1),
            (0, 0),
            (4096, 9),
            (u32::MAX, 3),
        ]),
        *r.pick(&[72, 144, 300, 0, u16::MAX]),
    );
    image.width = *r.pick(&[
        ImageWidth::FULL,
        ImageWidth::MIN,
        ImageWidth::new(333),
        ImageWidth::new(713),
        ImageWidth::new(999),
    ]);
    image.description = r
        .pick(&["", "A boat", " two\nlines\t", "e\u{301}\u{2028}x", "\u{0}"])
        .to_string();
    image
}

fn random_alignment(r: &mut Rng) -> Alignment {
    *r.pick(&[
        Alignment::Left,
        Alignment::Center,
        Alignment::Right,
        Alignment::Justify,
    ])
}

fn random_kind(r: &mut Rng) -> BlockKind {
    match r.below(13) {
        0 => BlockKind::heading(1 + r.below(6) as u8),
        1 => BlockKind::BulletItem,
        2 => BlockKind::NumberedItem,
        3 => BlockKind::TodoItem {
            checked: r.chance(50),
        },
        4 => BlockKind::Quote,
        5 => BlockKind::CodeBlock {
            language: r.chance(50).then(|| "rust".to_string()),
        },
        6 => BlockKind::Divider,
        7 => BlockKind::PageBreak,
        8 => BlockKind::Image(random_image(r)),
        _ => BlockKind::Paragraph,
    }
}

fn random_attrs(r: &mut Rng) -> InlineAttrs {
    let mut a = InlineAttrs::default();
    if r.chance(60) {
        return a;
    }
    a.bold = r.chance(30);
    a.italic = r.chance(30);
    a.underline = r.chance(15);
    a.strikethrough = r.chance(10);
    a.code = r.chance(10);
    if r.chance(15) {
        a.highlight = Some(*r.pick(&Highlight::ALL));
    }
    if r.chance(10) {
        a.color = Some(Rgb::new(r.below(256) as u8, 0, 9));
    }
    if r.chance(10) {
        a.font = Some(if r.chance(80) {
            "Menlo".into()
        } else {
            "  ".into()
        });
    }
    if r.chance(10) {
        a.link = Some(format!("https://example.com/{}", r.below(3)));
    }
    if r.chance(5) {
        // Anchors to threads that do not exist: must be removed on load.
        a.comments.insert(CommentId(r.below(4) as u64));
    }
    a
}

fn random_text_block(r: &mut Rng, kind: BlockKind) -> Block {
    let mut b = Block::new(kind);
    for _ in 0..r.below(6) {
        let piece = *r.pick(PIECES);
        b = b.with_span(piece, random_attrs(r));
    }
    b.with_alignment(*r.pick(&[
        Alignment::Left,
        Alignment::Center,
        Alignment::Right,
        Alignment::Justify,
    ]))
    .with_indent(if r.chance(30) { r.below(4) as u8 } else { 0 })
    .with_text_size(if r.chance(10) { Some(20.0) } else { None })
}

/// A table of up to four rows and four columns, its cells random text
/// blocks (their kind, alignment and indent are the cell's no more).
fn random_table(r: &mut Rng) -> Block {
    let columns = 1 + r.below(4);
    let mut table = Table::new(columns, r.chance(30));
    if r.chance(30) {
        table = table.with_align(r.below(columns), random_alignment(r));
    }
    let rows = (0..1 + r.below(4))
        .map(|_| {
            (0..columns)
                .map(|_| random_text_block(r, BlockKind::Paragraph))
                .collect()
        })
        .collect();
    Block::table_with_cells(table, rows)
}

fn random_document(r: &mut Rng) -> Document {
    let n = 1 + r.below(10);
    let blocks = (0..n)
        .map(|_| {
            if r.chance(12) {
                return random_table(r);
            }
            let k = random_kind(r);
            random_text_block(r, k)
        })
        .collect();
    Document::from_blocks(blocks)
}

/// A position that is often invalid: past the last block, past the end of
/// the text, inside a multi-byte character or a grapheme cluster.
fn random_position(r: &mut Rng, d: &Document) -> Position {
    if r.chance(2) {
        return Position::new(usize::MAX, usize::MAX);
    }
    let b = r.below(d.block_count() + 1);
    let len = d.block(b.min(d.block_count() - 1)).map_or(0, |b| b.len());
    Position::new(b, r.below(len + 3))
}

fn random_range(r: &mut Rng, d: &Document) -> TextRange {
    let a = random_position(r, d);
    let b = if r.chance(50) {
        Position::new(a.block, r.below(a.offset.saturating_add(6).min(1 << 20)))
    } else {
        random_position(r, d)
    };
    TextRange::new(a, b)
}

fn random_block_range(r: &mut Rng, d: &Document) -> std::ops::Range<usize> {
    let a = r.below(d.block_count() + 2);
    let b = a + r.below(4);
    a..b
}

fn stamps(d: &Document) -> Vec<(BlockId, u64)> {
    d.blocks().iter().map(|b| (b.id(), b.revision())).collect()
}

/// Whether a command goes through the undo history.
#[derive(PartialEq)]
enum Undoable {
    Yes,
    /// Settings changes are not undoable by design.
    No,
    /// Several commands, the first of which only moves the selection: undo
    /// restores the document but the selection only to after that move.
    Compound,
}

struct Runner {
    r: Rng,
    e: EditorState,
    clipboard: Vec<Fragment>,
    depth: usize,
    /// Every (id, revision) seen, with the content it had.
    versions: HashMap<(BlockId, u64), Block>,
    now: i64,
}

impl Runner {
    fn comment_id(&mut self) -> CommentId {
        let ids: Vec<CommentId> = self.e.document().comments().map(|t| t.id).collect();
        if ids.is_empty() || self.r.chance(5) {
            CommentId(self.r.below(50) as u64)
        } else {
            *self.r.pick(&ids)
        }
    }

    /// One random public command (never undo/redo/grouping).
    fn command(&mut self) -> (String, Undoable) {
        let r = &mut self.r;
        let e = &mut self.e;
        let op = r.below(130);
        let name: String = match op {
            0..=9 => {
                let a = random_position(r, e.document());
                let h = match r.below(10) {
                    0..=6 => a,
                    7..=8 => {
                        Position::new(a.block, r.below(a.offset.saturating_add(8).min(1 << 20)))
                    }
                    _ => random_position(r, e.document()),
                };
                e.set_selection(Selection::new(a, h));
                format!("select {a:?} {h:?}")
            }
            10..=29 => {
                let t = *r.pick(TYPED);
                e.insert_text(t);
                format!("type {t:?}")
            }
            30..=31 => {
                let mut s = String::new();
                for _ in 0..1 + r.below(4) {
                    s.push_str(r.pick(PIECES));
                }
                if r.chance(50) {
                    e.insert_text(&s);
                } else {
                    e.paste_plain_text(&s);
                }
                format!("insert {s:?}")
            }
            32..=35 => {
                e.insert_paragraph_break();
                "enter".into()
            }
            36 => {
                e.insert_soft_break();
                "soft break".into()
            }
            37 => {
                e.exit_block();
                "exit block".into()
            }
            38..=42 => {
                e.backspace();
                "backspace".into()
            }
            43..=44 => {
                e.delete_forward();
                "delete".into()
            }
            45 => {
                match r.below(5) {
                    0 => e.delete_word_backward(),
                    1 => e.delete_word_forward(),
                    2 => e.delete_to_line_start(),
                    3 => e.delete_to_line_end(),
                    _ => e.delete_selection(),
                };
                "word/line delete".into()
            }
            46..=50 => {
                let m = *r.pick(&[
                    Movement::Left,
                    Movement::Right,
                    Movement::WordLeft,
                    Movement::WordRight,
                    Movement::LineStart,
                    Movement::LineEnd,
                    Movement::BlockStart,
                    Movement::BlockEnd,
                    Movement::DocStart,
                    Movement::DocEnd,
                ]);
                let ext = r.chance(40);
                e.move_caret(m, ext);
                format!("move {m:?} {ext}")
            }
            51 => {
                match r.below(5) {
                    0 => e.select_all(),
                    1 => {
                        let p = random_position(r, e.document());
                        e.select_word_at(p)
                    }
                    2 => {
                        let i = r.below(e.document().block_count() + 1);
                        e.select_block(i)
                    }
                    3 => {
                        let br = random_block_range(r, e.document());
                        e.select_blocks(br)
                    }
                    _ => {
                        let t = random_range(r, e.document());
                        e.select_range(t)
                    }
                }
                "select special".into()
            }
            52..=55 => {
                let s = *r.pick(&InlineStyle::ALL);
                match r.below(6) {
                    0 => e.toggle_bold(),
                    1 => e.toggle_italic(),
                    2 => e.toggle_underline(),
                    3 => e.toggle_strikethrough(),
                    4 => e.toggle_code(),
                    _ => e.toggle_style(s),
                };
                format!("toggle {s:?}")
            }
            56 => {
                match r.below(8) {
                    0 => e.set_highlight(if r.chance(70) {
                        Some(*r.pick(&Highlight::ALL))
                    } else {
                        None
                    }),
                    1 => e.set_text_color(if r.chance(70) {
                        Some(Rgb::new(1, 2, 3))
                    } else {
                        None
                    }),
                    2 => e.set_font_family(if r.chance(70) {
                        Some("Georgia")
                    } else {
                        Some(" ")
                    }),
                    3 => e.set_link(if r.chance(80) { "https://l.ink" } else { "  " }),
                    4 => e.remove_link(),
                    5 => e.toggle_highlight(*r.pick(&Highlight::ALL)),
                    _ => e.clear_formatting(),
                };
                "attr".into()
            }
            57 => {
                e.insert_link(if r.chance(80) { "link" } else { "a\nb" }, "https://x.y");
                "insert link".into()
            }
            58..=61 => {
                let k = random_kind(r);
                e.set_block_kind(k.clone());
                format!("kind {k:?}")
            }
            62 => {
                match r.below(7) {
                    0 => e.toggle_todo_checked(),
                    1 => e.set_alignment(*r.pick(&[
                        Alignment::Left,
                        Alignment::Center,
                        Alignment::Justify,
                    ])),
                    2 => e.step_text_size(*r.pick(&[1, -2, 30, i32::MIN])),
                    3 => e.set_text_size(Some(*r.pick(&[0.0, 13.0, 500.0, f32::NAN]))),
                    4 => e.reset_text_size(),
                    5 => e.set_code_language(if r.chance(70) { Some("py") } else { None }),
                    _ => e.set_alignment(Alignment::Right),
                };
                "block attr".into()
            }
            63..=64 => {
                if r.chance(50) {
                    e.indent();
                } else {
                    e.outdent();
                }
                "indent".into()
            }
            65..=66 => {
                match r.below(4) {
                    0 => e.move_blocks_up(),
                    1 => e.move_blocks_down(),
                    2 => e.duplicate_blocks(),
                    _ => e.delete_blocks(),
                };
                "block op".into()
            }
            67 => {
                match r.below(4) {
                    0 => e.insert_divider(),
                    1 => e.insert_page_break(),
                    2 => e.insert_block_before(),
                    _ => e.insert_block_after(),
                };
                "insert block".into()
            }
            68..=69 => {
                let f = match r.below(4) {
                    0 => e.cut(),
                    1 => {
                        let br = random_block_range(r, e.document());
                        e.document().block_fragment(br)
                    }
                    2 => {
                        let t = random_range(r, e.document());
                        e.document().fragment(t)
                    }
                    _ => e.copy(),
                };
                // Round-trip through JSON as the clipboard would.
                let back = Fragment::from_json(&f.to_json()).expect("fragment json");
                assert_eq!(back, f);
                assert_eq!(
                    Fragment::from_plain_text(&f.to_plain_text()).to_plain_text(),
                    f.to_plain_text()
                );
                self.clipboard.push(f);
                "copy/cut".into()
            }
            70..=72 => {
                if !self.clipboard.is_empty() {
                    let f = r.pick(&self.clipboard).clone();
                    match r.below(5) {
                        0 => {
                            let i = r.below(e.document().block_count() + 2);
                            e.insert_blocks_at(i, &f);
                        }
                        1 => {
                            e.paste_plain_text(&f.to_plain_text());
                        }
                        _ => {
                            e.paste(&f);
                        }
                    }
                }
                "paste".into()
            }
            73..=75 => {
                self.now += 1;
                e.add_comment("note", " me ", self.now);
                "add comment".into()
            }
            76..=78 => {
                let id = self.comment_id();
                let r = &mut self.r;
                let e = &mut self.e;
                match r.below(7) {
                    0 => {
                        e.edit_comment(id, "edited\r\n");
                    }
                    1 => {
                        e.add_reply(id, "reply", "you", 7);
                    }
                    2 => {
                        let rid = e
                            .document()
                            .comment(id)
                            .and_then(|t| t.replies.first().map(|r| r.id));
                        if let Some(rid) = rid {
                            e.edit_reply(id, rid, "changed");
                        }
                    }
                    3 => {
                        let rid = e
                            .document()
                            .comment(id)
                            .and_then(|t| t.replies.last().map(|r| r.id));
                        if let Some(rid) = rid {
                            e.delete_reply(id, rid);
                        }
                    }
                    4 => {
                        e.resolve_comment(id);
                    }
                    5 => {
                        e.reopen_comment(id);
                    }
                    _ => {
                        e.delete_comment(id);
                    }
                }
                let d = e.document();
                let _ = d.comment_ranges(id);
                let _ = d.is_orphaned(id);
                let p = random_position(r, d);
                let _ = d.next_comment(p, true);
                let _ = d.prev_comment(p, false);
                let _ = d.comments_at(p);
                let _ = d.threads_in_order();
                "comment op".into()
            }
            79..=80 => {
                let q = *r.pick(&["a", "word", " ", "é", "中", "σ", "A", "\n", "e\u{301}"]);
                let rep = *r.pick(&["", "z", "longer text", "\u{1F600}", "Z", "a\nb"]);
                let opts = SearchOptions {
                    case_sensitive: r.chance(50),
                    whole_word: r.chance(30),
                };
                match r.below(3) {
                    0 => {
                        e.replace_all(q, opts, rep);
                    }
                    1 => {
                        let m = e.document().find_all(q, opts);
                        if !m.is_empty() {
                            let t = m[r.below(m.len())];
                            e.replace_range(t, rep);
                        }
                    }
                    _ => {
                        let t = random_range(r, e.document());
                        e.replace_range(t, rep);
                    }
                }
                "replace".into()
            }
            81 => {
                e.set_options(EditorOptions {
                    input_rules: r.chance(70),
                    smart_punctuation: r.chance(70),
                });
                "options".into()
            }
            82 => {
                let t = random_range(r, e.document());
                e.delete_range(t);
                "delete range".into()
            }
            83 => {
                // An IME composition: marked text replaced a few times, then
                // committed, as one undo step.
                let at = e.selection().head;
                e.begin_undo_group();
                let mut range = TextRange::empty(at);
                for s in ["k", "ka", "\u{304B}"] {
                    e.replace_range(range, s);
                    let end = e.selection().head;
                    range = TextRange::new(
                        Position::new(end.block, end.offset - s.len().min(end.offset)),
                        end,
                    );
                }
                e.end_undo_group();
                "ime".into()
            }
            84 => {
                let d = e.document().clone();
                let mut s = d.settings().clone();
                s.page_view = !s.page_view;
                s.typography.base_size = *r.pick(&[17.0, 1.0, 1e9]);
                if r.chance(50) {
                    e.set_page_view(!d.settings().page_view);
                } else {
                    e.set_settings(s);
                }
                return ("settings".into(), Undoable::No);
            }
            85..=96 => {
                // Grow the document: several pieces, sometimes multi-line.
                let mut s = String::new();
                for _ in 0..2 + r.below(8) {
                    s.push_str(r.pick(PIECES));
                    s.push(' ');
                }
                e.paste_plain_text(&s);
                format!("grow {s:?}")
            }
            97..=100 => {
                // Comment a random word.
                let p = random_position(r, e.document());
                e.select_word_at(p);
                self.now += 1;
                e.add_comment("word note", "me", self.now);
                e.move_caret(Movement::Right, false);
                return ("comment word".into(), Undoable::Compound);
            }
            101..=103 => {
                // Toggle a style on a collapsed caret, then type: pending attrs.
                let s = *r.pick(&InlineStyle::ALL);
                e.toggle_style(s);
                if r.chance(30) {
                    let id = self.comment_id();
                    self.e.delete_comment(id);
                }
                let t = *self.r.pick(TYPED);
                self.e.insert_text(t);
                "pending then type".into()
            }
            104..=105 => {
                // A checkbox click on any block, in or out of range.
                let i = r.below(e.document().block_count() + 2);
                let sel = e.selection();
                e.set_todo_checked(i, r.chance(50));
                assert_eq!(e.selection(), sel, "checkbox click moved the selection");
                "todo click".into()
            }
            106..=109 => {
                // Whole-line selections (offset 0 to offset 0 of a later
                // block), then delete, cut and paste back, or type over.
                let n = e.document().block_count();
                let a = r.below(n);
                let b = (a + 1 + r.below(3)).min(n - 1);
                let sel = if r.chance(50) {
                    Selection::new(Position::new(a, 0), Position::new(b, 0))
                } else {
                    Selection::new(Position::new(b, 0), Position::new(a, 0))
                };
                e.set_selection(sel);
                match r.below(4) {
                    0 => {
                        e.delete_selection();
                    }
                    1 => {
                        let f = e.cut();
                        let at = random_position(r, e.document());
                        e.set_caret(at);
                        e.paste(&f);
                    }
                    2 => {
                        e.insert_text("x");
                    }
                    _ => {
                        let _ = e.selected_text();
                        let r0 = e.document().block_range(a);
                        assert_eq!(r0.start, Position::new(a, 0));
                        e.backspace();
                    }
                }
                return ("whole lines".into(), Undoable::Compound);
            }
            110..=112 => {
                // A picture where an insertion goes, or several at a
                // boundary between blocks (a drop), in or out of range.
                if r.chance(60) {
                    let image = random_image(r);
                    let alignment = random_alignment(r);
                    assert!(e.insert_image(image, alignment));
                    assert!(e.selected_image().is_some(), "the new image is selected");
                } else {
                    let at = r.below(e.document().block_count() + 3);
                    let images: Vec<(Image, Alignment)> = (0..r.below(4))
                        .map(|_| (random_image(r), random_alignment(r)))
                        .collect();
                    let n = images.len();
                    assert_eq!(e.insert_images_at(at, images), n > 0);
                    if n > 0 {
                        assert!(e.selected_image().is_some(), "the last one is selected");
                    }
                }
                "insert image".into()
            }
            113..=115 => {
                // Width and description of any block, image or not, in or
                // out of range: none of them moves the selection.
                let i = r.below(e.document().block_count() + 2);
                let sel = e.selection();
                let was = e.document().block(i).and_then(Block::as_image).cloned();
                let changed = match r.below(4) {
                    0 => e.set_image_width(i, random_image(r).width),
                    1 => e.step_image_width(i, *r.pick(&[1, -1, 3, -20, i32::MAX, 0])),
                    2 => e.set_image_original_size(i),
                    _ => e.set_image_description(i, &random_image(r).description),
                };
                assert_eq!(e.selection(), sel, "an image command moved the selection");
                let is = e.document().block(i).and_then(Block::as_image).cloned();
                assert_eq!(changed, was != is);
                if changed && let (Some(was), Some(is)) = (&was, &is) {
                    if was.width != is.width {
                        // A width that was set is one the page allows.
                        assert!(is.width <= e.max_image_width(is));
                    }
                    assert_eq!(was.id, is.id);
                    assert_eq!(was.pixels, is.pixels);
                }
                "image width or description".into()
            }
            116..=118 => {
                // A block dragged to another place.
                let n = e.document().block_count();
                let from = r.below(n + 1);
                let to = r.below(n + 3);
                let before: Vec<BlockId> = e.document().blocks().iter().map(|b| b.id()).collect();
                let held = e.document().block(e.selection().head.block).map(|b| b.id());
                let moved = e.move_block_to(from, to);
                let after: Vec<BlockId> = e.document().blocks().iter().map(|b| b.id()).collect();
                let mut expected = before.clone();
                if from < n {
                    let id = expected.remove(from);
                    let to = to.min(n);
                    expected.insert(if to > from { to - 1 } else { to }, id);
                }
                assert_eq!(after, expected, "move {from} to {to}");
                assert_eq!(moved, after != before);
                assert_eq!(
                    e.document().block(e.selection().head.block).map(|b| b.id()),
                    held,
                    "the caret left its block"
                );
                "move block".into()
            }
            119..=120 => {
                // A paragraph above or below a void block: only with the
                // caret on one.
                let on_void = e.selection().is_collapsed()
                    && e.document().blocks()[e.selection().head.block].is_void();
                let above = r.chance(50);
                let void = e.selection().head.block;
                assert_eq!(e.insert_paragraph_beside_void(above), on_void);
                if on_void {
                    let at = if above { void } else { void + 1 };
                    assert_eq!(e.selection(), Selection::caret(Position::new(at, 0)));
                    assert_eq!(e.document().blocks()[at].kind(), &BlockKind::Paragraph);
                }
                "paragraph beside void".into()
            }
            _ => {
                self.queries();
                "queries".into()
            }
        };
        (name, Undoable::Yes)
    }

    /// Read-only queries with cross-checks between related answers.
    fn queries(&mut self) {
        let r = &mut self.r;
        let e = &mut self.e;
        let d = e.document();
        let _ = d.title();
        let _ = e.selection_stats();
        let _ = e.format_state();
        let _ = e.current_attrs();
        let p = random_position(r, d);
        let _ = d.link_at(p);
        let _ = d.text_in(TextRange::new(p, d.end()));
        let _ = d.moved(p, Movement::WordLeft);
        let _ = d.find_in_block(p.block, "a", SearchOptions::default());
        let s = e.stats();
        assert_eq!(s, e.document().stats());
        assert_eq!(
            e.has_something_to_copy(),
            !e.selection().is_collapsed() || e.selected_image().is_some()
        );
        if let Some((i, image)) = e.selected_image() {
            assert_eq!(e.document().blocks()[i].as_image(), Some(image));
            assert_eq!(e.copy().blocks().len(), 1);
        }
        let d = e.document();
        assert_eq!(d.has_images(), d.images().count() > 0);
        for (i, image) in d.images() {
            assert_eq!(d.blocks()[i].as_image(), Some(image));
            assert!(e.original_image_width(image) <= e.max_image_width(image));
        }
        let d = e.document();
        let all = d.numbered_ordinals(0..d.block_count());
        for (i, o) in all.iter().enumerate() {
            assert_eq!(*o, d.numbered_ordinal(i));
        }
        let from = r.below(d.block_count() + 1);
        assert_eq!(
            d.numbered_ordinals(from..d.block_count() + 3),
            all[from.min(all.len())..].to_vec()
        );
        let flat = d.plain_text();
        let p = d.clamp_position(random_position(r, d));
        assert_eq!(d.position_from_flat(d.flat_offset(p)), p);
        assert_eq!(
            &flat[d.flat_offset(Position::ZERO)..d.flat_offset(p)],
            d.text_in(TextRange::new(Position::ZERO, p))
        );
        let b = d.block(p.block).unwrap();
        let u = b.offset_to_utf16(p.offset);
        assert_eq!(b.utf16_to_offset(u), p.offset);
        for m in d.find_all("a", SearchOptions::default()) {
            assert!(d.is_valid_position(m.start) && d.is_valid_position(m.end));
            assert_eq!(d.text_in(m).to_lowercase(), "a");
        }
        for (id, range) in d.all_comment_ranges() {
            assert!(d.comment(id).is_some());
            assert!(!d.is_orphaned(id));
            assert!(!range.is_empty());
        }
        for t in d.comments() {
            assert_eq!(d.is_orphaned(t.id), d.comment_ranges(t.id).is_empty());
        }
        let order = d.threads_in_order();
        assert_eq!(order.len(), d.comment_count());
    }

    fn step(&mut self) -> String {
        let op = self.r.below(100);
        match op {
            0..=5 => {
                self.e.undo();
                self.depth = 0;
                "undo".into()
            }
            6..=8 => {
                self.e.redo();
                self.depth = 0;
                "redo".into()
            }
            9..=10 => {
                self.e.break_undo_group();
                "break".into()
            }
            11 => {
                if self.depth < 2 {
                    self.e.begin_undo_group();
                    self.depth += 1;
                }
                "begin group".into()
            }
            12 => {
                if self.depth > 0 {
                    self.e.end_undo_group();
                    self.depth -= 1;
                }
                "end group".into()
            }
            _ => {
                let (name, undoable) = self.command();
                if undoable == Undoable::No {
                    // Keep the undo-everything check meaningful: put the
                    // settings back (not undoable by design).
                    self.e
                        .set_settings(innerword_core::DocumentSettings::default());
                }
                name
            }
        }
    }

    fn record_versions(&mut self) {
        for b in self.e.document().blocks() {
            let key = (b.id(), b.revision());
            match self.versions.get(&key) {
                Some(old) => assert_eq!(old, b, "revision stamp reused for different content"),
                None => {
                    self.versions.insert(key, b.clone());
                }
            }
        }
    }
}

fn runner(seed: u64) -> (Runner, Document) {
    let mut r = Rng::new(seed);
    let original = random_document(&mut r);
    original.check_invariants().unwrap();
    // JSON round trip of the random document.
    assert_eq!(Document::from_json(&original.to_json()).unwrap(), original);
    let mut e = EditorState::new(original.clone());
    e.set_undo_limit(usize::MAX);
    let run = Runner {
        r,
        e,
        clipboard: Vec::new(),
        depth: 0,
        versions: HashMap::new(),
        now: 0,
    };
    (run, original)
}

fn run_seed(seed: u64, steps: usize) {
    let (mut run, original) = runner(seed);
    run.record_versions();
    let mut log: Vec<String> = Vec::new();
    for step in 0..steps {
        let before = stamps(run.e.document());
        let rev_before = run.e.revision();
        let what = run.step();
        log.push(what);
        if let Err(err) = run.e.check_invariants() {
            panic!(
                "seed {seed} step {step}: invariant violated: {err}\nlast ops: {:?}",
                &log[log.len().saturating_sub(8)..]
            );
        }
        // Change reports: blocks outside the reported range are untouched.
        let after = stamps(run.e.document());
        match run.e.take_changes() {
            None => {
                assert_eq!(
                    before,
                    after,
                    "seed {seed} step {step}: unreported change ({:?})",
                    log.last()
                );
                assert_eq!(run.e.revision(), rev_before);
            }
            Some(c) => {
                assert!(run.e.revision() > rev_before);
                assert_eq!(c.revision, run.e.revision());
                if let Some(s) = c.blocks {
                    assert_eq!(before.len() - s.old_len + s.new_len, after.len());
                    assert_eq!(
                        before[..s.start],
                        after[..s.start],
                        "seed {seed} step {step}"
                    );
                    assert_eq!(
                        before[s.start + s.old_len..],
                        after[s.start + s.new_len..],
                        "seed {seed} step {step}: {:?}",
                        log.last()
                    );
                } else {
                    assert_eq!(before, after);
                }
            }
        }
        run.record_versions();
    }
    while run.depth > 0 {
        run.e.end_undo_group();
        run.depth -= 1;
    }
    let final_doc = run.e.document().clone();
    if std::env::var_os("INNERWORD_CORE_RANDOM_STATS").is_some() {
        let d = &final_doc;
        eprintln!(
            "seed {seed}: revision {} versions {} blocks {} chars {} threads {} anchored {} undo depth {}",
            run.e.revision(),
            run.versions.len(),
            d.block_count(),
            d.plain_text().len(),
            d.comment_count(),
            d.all_comment_ranges().len(),
            run.e.undo_depth(),
        );
    }
    assert_eq!(
        Document::from_json(&final_doc.to_json()).unwrap(),
        final_doc,
        "seed {seed}"
    );
    let mut undos = 0;
    while run.e.undo() {
        undos += 1;
        run.e.check_invariants().unwrap();
        run.record_versions();
    }
    assert_eq!(
        run.e.document(),
        &original,
        "seed {seed}: undo all ({undos} steps)"
    );
    // Redo exactly what was undone (steps undone before the end of the
    // sequence may still be on the redo stack beyond that).
    for _ in 0..undos {
        assert!(run.e.redo(), "seed {seed}: redo available");
        run.e.check_invariants().unwrap();
        run.record_versions();
    }
    assert_eq!(run.e.document(), &final_doc, "seed {seed}: redo all");
}

#[test]
fn random_command_sequences() {
    for seed in 1..=seeds(150) {
        run_seed(seed, 500);
    }
}

#[test]
fn long_random_sequences() {
    run_seed(0xC0FFEE, 4000);
    run_seed(0xBADC0DE, 4000);
}

/// Every command, undone and redone on the spot, restores the document,
/// the selection and the block stamps exactly.
#[test]
fn every_command_undoes_exactly() {
    for seed in 1..=seeds(150) {
        let (mut run, _) = runner(seed ^ 0x5EED);
        for step in 0..300 {
            run.e.break_undo_group();
            let doc0 = run.e.document().clone();
            let sel0 = run.e.selection();
            let stamps0 = stamps(&doc0);
            let depth0 = run.e.undo_depth();
            let (what, undoable) = run.command();
            run.e
                .check_invariants()
                .unwrap_or_else(|err| panic!("seed {seed} step {step} {what}: {err}"));
            if undoable == Undoable::No {
                continue;
            }
            let doc1 = run.e.document().clone();
            let sel1 = run.e.selection();
            let stamps1 = stamps(&doc1);
            let k = run.e.undo_depth() - depth0;
            if doc1 != doc0 {
                assert!(
                    k >= 1,
                    "seed {seed} step {step} {what}: change without an undo step"
                );
            }
            if k == 0 || run.r.chance(30) {
                continue;
            }
            for _ in 0..k {
                assert!(run.e.undo());
                run.e.check_invariants().unwrap();
            }
            let ctx = format!("seed {seed} step {step} {what} ({k} undo steps)");
            assert_eq!(run.e.document(), &doc0, "{ctx}: undo document");
            if undoable == Undoable::Yes {
                assert_eq!(
                    run.e.selection(),
                    run.e.document().clamp_selection(sel0),
                    "{ctx}: undo selection"
                );
            }
            assert_eq!(stamps(run.e.document()), stamps0, "{ctx}: undo stamps");
            for _ in 0..k {
                assert!(run.e.redo());
                run.e.check_invariants().unwrap();
            }
            assert_eq!(run.e.document(), &doc1, "{ctx}: redo document");
            if undoable == Undoable::Yes {
                assert_eq!(run.e.selection(), sel1, "{ctx}: redo selection");
            }
            assert_eq!(stamps(run.e.document()), stamps1, "{ctx}: redo stamps");
        }
    }
}

#[test]
fn random_documents_round_trip() {
    let mut r = Rng::new(42);
    for _ in 0..200 {
        let d = random_document(&mut r);
        let json = d.to_json();
        let back = Document::from_json(&json).unwrap();
        assert_eq!(back, d);
        back.check_invariants().unwrap();
        let pretty: Document = serde_json::from_str(&d.to_json_pretty()).unwrap();
        assert_eq!(pretty, d);
        // A second round trip is byte-identical (stable output).
        assert_eq!(back.to_json(), json);
    }
}

#[test]
fn corrupted_json_never_panics() {
    let mut r = Rng::new(7);
    for _ in 0..2000 {
        let d = random_document(&mut r);
        let mut json = d.to_json().into_bytes();
        // Flip, delete or duplicate random bytes.
        for _ in 0..1 + r.below(4) {
            if json.is_empty() {
                break;
            }
            let i = r.below(json.len());
            match r.below(3) {
                0 => json[i] = *r.pick(b"0123456789{}[]\",:-tfn \\e.E"),
                1 => {
                    json.remove(i);
                }
                _ => {
                    let c = json[i];
                    json.insert(i, c);
                }
            }
        }
        let s = String::from_utf8_lossy(&json);
        if let Ok(doc) = Document::from_json(&s) {
            doc.check_invariants().unwrap();
            // A repaired document is editable and round-trips.
            let back = Document::from_json(&doc.to_json()).unwrap();
            assert_eq!(back, doc);
            let mut e = EditorState::new(doc);
            e.select_all();
            e.toggle_bold();
            e.insert_text("x");
            e.check_invariants().unwrap();
        }
        if let Ok(f) = Fragment::from_json(&s) {
            let mut e = EditorState::new(Document::new());
            e.paste(&f);
            e.check_invariants().unwrap();
        }
    }
}

// ----- tables: random edits and commands keep every cell's text ----------------------------
//
// Stage 2a of docs/tables-design.md: random typing, deletion, selection,
// Select All, paste, Turn Into, case changes (`replace_range`), shape and
// width commands on documents with tables. After every step the document
// holds its invariants (`Block::check` among them) and no cell's text is
// lost by an operation that is not meant to remove it: a table nobody
// covered keeps its grid, text deletion empties only the cells it covers
// and never changes a table's shape, a paste changes only cells from where
// it fills, and the shape commands keep the text of every cell they do not
// remove.

use innerword_core::{Cell, CellRect};

/// Every table's cell texts by its block id, row by row.
type Grids = HashMap<BlockId, Vec<Vec<String>>>;

fn grids(d: &Document) -> Grids {
    let mut out = HashMap::new();
    for b in d.blocks() {
        if !b.is_table() {
            continue;
        }
        let mut g: Vec<Vec<String>> = Vec::new();
        for (cell, range) in b.cells() {
            if cell.column == 0 {
                g.push(Vec::new());
            }
            g.last_mut().unwrap().push(b.text()[range].to_string());
        }
        out.insert(b.id(), g);
    }
    out
}

fn nonempty(g: &[Vec<String>]) -> Vec<String> {
    let mut v: Vec<String> = g
        .iter()
        .flatten()
        .filter(|t| !t.is_empty())
        .cloned()
        .collect();
    v.sort();
    v
}

/// What an operation may do to the cells of tables.
enum Allowed {
    /// Nothing: every table keeps every cell's text.
    Nothing,
    /// Case only: each cell keeps its length in characters.
    Case,
    /// Cells added or moved: each table keeps the same non-empty texts.
    Rearrange,
    /// Text edited: in each table the covered cells and the caret's cell
    /// before and after may change, its shape may not, and it may go only
    /// when it was covered whole from outside.
    Edit,
    /// A paste: as an edit, and the cells right of and below where it
    /// fills may change, and the table may grow.
    Paste,
    /// Text typed or pasted over the selection, a line break, a link, or a
    /// cut (`paste` says whether a paste): when the selection starts
    /// outside every table, no cell takes anything in (review K1): the
    /// cells the selection covers are emptied, every other cell keeps its
    /// text, and no table changes its shape. Otherwise an edit or a paste.
    Replace { paste: bool },
    /// Vim's put (`paste_inserting`): text is added and none removed. Each
    /// cell the selection did not cover keeps its text, with what was put
    /// before it, after it or (in the caret's cell) inside it, and no
    /// table shrinks.
    Insert,
    /// Rows, columns or the table at `id` removed: its cells outside the
    /// rectangle keep their texts.
    Remove { id: BlockId, rect: CellRect },
}

struct Before {
    grids: Grids,
    /// Per table: what the selection covers of it.
    covered: HashMap<BlockId, CellRect>,
    /// Per table: whether the selection's ends are in different blocks.
    spans_out: bool,
    /// The caret's table and cell, and where a paste fills from.
    caret: Option<(BlockId, Cell)>,
    fill: Option<(BlockId, Cell)>,
    /// The table and cell that hold both ends of the selection, when one
    /// does: only there is a replacement text replaced as text.
    within: Option<(BlockId, Cell)>,
    /// The selection is a range that starts outside every table: before
    /// its first character, after its last, or in a block that is none.
    from_outside: bool,
}

fn before(e: &EditorState) -> Before {
    let d = e.document();
    let id_of = |i: usize| d.blocks()[i].id();
    let covered = e
        .covered_tables()
        .into_iter()
        .map(|(i, rect)| (id_of(i), rect))
        .collect();
    let caret = e.table_at_caret().map(|(i, c)| (id_of(i), c));
    let sel = e.selection();
    let range = sel.range();
    let fill = if sel.is_collapsed() {
        caret
    } else {
        let s = range.start;
        let b = &d.blocks()[s.block];
        if !b.is_table() {
            None
        } else if let Some((i, rect)) = e.covered_cells().filter(|(i, _)| *i == s.block) {
            let first = if range.end.block == s.block {
                Cell::new(rect.rows.start, rect.columns.start)
            } else {
                Cell::new(rect.rows.start, 0)
            };
            Some((id_of(i), first))
        } else if range.end.block == s.block {
            // Within one cell.
            b.cell_at(s.offset).map(|(c, _)| (b.id(), c))
        } else {
            None
        }
    };
    let within = if range.start.block == range.end.block {
        let b = &d.blocks()[range.start.block];
        match (b.cell_at(range.start.offset), b.cell_at(range.end.offset)) {
            (Some((a, _)), Some((z, _))) if a == z => Some((b.id(), a)),
            _ => None,
        }
    } else {
        None
    };
    let from_outside = !sel.is_collapsed() && {
        let s = range.start;
        let b = &d.blocks()[s.block];
        let inside =
            b.is_table() && (s.block == range.end.block || (s.offset > 0 && s.offset < b.len()));
        !inside
    };
    Before {
        grids: grids(d),
        covered,
        spans_out: range.start.block != range.end.block,
        caret,
        fill,
        within,
        from_outside,
    }
}

fn check_cells(e: &EditorState, was: &Before, allowed: &Allowed, what: &str) {
    // Text over a selection from outside every table: nothing goes into a
    // cell, so only what the selection covers of a table changes.
    let strict = matches!(allowed, Allowed::Replace { .. }) && was.from_outside;
    let allowed = match allowed {
        Allowed::Replace { paste: true } => &Allowed::Paste,
        Allowed::Replace { paste: false } => &Allowed::Edit,
        other => other,
    };
    let now = grids(e.document());
    let after_caret = e
        .table_at_caret()
        .map(|(i, c)| (e.document().blocks()[i].id(), c));
    for (id, old) in &was.grids {
        let rows = old.len();
        let columns = old[0].len();
        let whole = |rect: &CellRect| rect.rows == (0..rows) && rect.columns == (0..columns);
        let Some(new) = now.get(id) else {
            match allowed {
                Allowed::Edit | Allowed::Paste | Allowed::Insert => assert!(
                    was.spans_out && was.covered.get(id).is_some_and(whole),
                    "{what}: a table that was not covered whole went"
                ),
                Allowed::Remove { id: gone, rect } => {
                    assert!(
                        gone == id
                            && (rect.rows == (0..rows)
                                || rect.columns == (0..columns)
                                || whole(rect)),
                        "{what}: the wrong table went"
                    )
                }
                _ => panic!("{what}: a table went"),
            }
            continue;
        };
        match allowed {
            Allowed::Nothing => assert_eq!(new, old, "{what}"),
            Allowed::Case => {
                assert_eq!(new.len(), rows, "{what}");
                // Inside one cell the text is replaced as text: its length
                // may change (`İ` lowercased is two characters).
                // Only a range inside one cell: a range from outside that
                // stops before the table, or whose deletion would leave the
                // caret in it, never makes a cell take in text.
                let one_cell = was
                    .within
                    .filter(|(t, _)| t == id && !was.covered.contains_key(id))
                    .map(|(_, c)| c.row * columns + c.column);
                // A replacement over blocks with a table among them is made
                // block by block or not at all: no cell takes in outside
                // text, also where it only touches the table at an edge.
                for (k, (a, b)) in old.iter().flatten().zip(new.iter().flatten()).enumerate() {
                    if Some(k) == one_cell {
                        continue;
                    }
                    assert_eq!(
                        a.chars().count(),
                        b.chars().count(),
                        "{what}: {a:?} -> {b:?}"
                    );
                    if a.is_ascii() {
                        assert_eq!(a.to_lowercase(), b.to_lowercase(), "{what}");
                    }
                }
            }
            Allowed::Rearrange => assert_eq!(nonempty(new), nonempty(old), "{what}"),
            Allowed::Remove { id: target, rect } if target == id => {
                let kept: Vec<Vec<String>> = old
                    .iter()
                    .enumerate()
                    .filter(|(r, _)| !(rect.rows.contains(r) && rect.columns == (0..columns)))
                    .map(|(r, row)| {
                        row.iter()
                            .enumerate()
                            .filter(|(c, _)| {
                                !rect.contains(Cell::new(r, *c)) || rect.columns == (0..columns)
                            })
                            .map(|(_, t)| t.clone())
                            .collect()
                    })
                    .collect();
                assert_eq!(nonempty(new), nonempty(&kept), "{what}");
            }
            Allowed::Remove { .. } => assert_eq!(new, old, "{what}"),
            Allowed::Replace { .. } => unreachable!("read as an edit or a paste above"),
            Allowed::Insert => {
                assert!(
                    new.len() >= rows && new[0].len() >= columns,
                    "{what}: shrank"
                );
                let covered = was.covered.get(id);
                let within = was.within.filter(|(t, _)| t == id).map(|(_, c)| c);
                for (r, row) in old.iter().enumerate() {
                    for (c, text) in row.iter().enumerate() {
                        let cell = Cell::new(r, c);
                        if covered.is_some_and(|rect| rect.contains(cell)) || within == Some(cell) {
                            continue;
                        }
                        let now = &new[r][c];
                        let kept = now.len() >= text.len()
                            && (0..=text.len())
                                .filter(|k| text.is_char_boundary(*k))
                                .any(|k| now.starts_with(&text[..k]) && now.ends_with(&text[k..]));
                        assert!(kept, "{what}: cell {cell:?} lost text: {text:?} -> {now:?}");
                    }
                }
            }
            Allowed::Edit | Allowed::Paste if strict => {
                assert_eq!((new.len(), new[0].len()), (rows, columns), "{what}: shape");
                let covered = was.covered.get(id);
                for (r, row) in old.iter().enumerate() {
                    for (c, text) in row.iter().enumerate() {
                        let cell = Cell::new(r, c);
                        let expected = if covered.is_some_and(|rect| rect.contains(cell)) {
                            ""
                        } else {
                            text.as_str()
                        };
                        assert_eq!(
                            new[r][c], expected,
                            "{what}: cell {cell:?} took text in over a selection from outside"
                        );
                    }
                }
            }
            Allowed::Edit | Allowed::Paste => {
                let paste = matches!(allowed, Allowed::Paste);
                if paste {
                    assert!(
                        new.len() >= rows && new[0].len() >= columns,
                        "{what}: shrank"
                    );
                } else {
                    assert_eq!((new.len(), new[0].len()), (rows, columns), "{what}: shape");
                }
                let covered = was.covered.get(id);
                let fill = was.fill.filter(|(t, _)| t == id).map(|(_, c)| c);
                for (r, row) in old.iter().enumerate() {
                    for (c, text) in row.iter().enumerate() {
                        let cell = Cell::new(r, c);
                        let may = covered.is_some_and(|rect| rect.contains(cell))
                            || was.caret == Some((*id, cell))
                            || after_caret == Some((*id, cell))
                            || (paste && fill.is_some_and(|f| r >= f.row && c >= f.column));
                        if !may {
                            assert_eq!(
                                &new[r][c], text,
                                "{what}: cell {cell:?} of a table changed"
                            );
                        }
                    }
                }
            }
        }
    }
}

const CELL_TEXT: &[&str] = &["a", "word ", "\n", "é", "x\ty", "  ", "中", "Σ"];

fn random_table_document(r: &mut Rng) -> Document {
    let mut blocks: Vec<Block> = random_document(r).blocks().to_vec();
    for _ in 0..1 + r.below(2) {
        let at = r.below(blocks.len() + 1);
        blocks.insert(at, random_table(r));
        if r.chance(40) {
            // Void blocks right above it: a range from one to the last of
            // them removes them whole and would leave the caret in the
            // table's first cell.
            for _ in 0..1 + r.below(2) {
                let kind = match r.below(3) {
                    0 => BlockKind::Divider,
                    1 => BlockKind::PageBreak,
                    _ => BlockKind::Image(random_image(r)),
                };
                blocks.insert(at, Block::new(kind));
            }
        }
    }
    if r.chance(15) {
        blocks.insert(0, Block::table(1, 1, false));
    }
    Document::from_blocks(blocks)
}

/// A step that selects up to the void block right above a table; the
/// runner changes the case over that selection right after it.
const SELECT_ABOVE_A_TABLE: &str = "select up to a void block above a table";

/// `replace_range` over the selection with its text upper- or lowercased.
fn change_case(r: &mut Rng, e: &mut EditorState) {
    let range = e.selection().range();
    let flat = e.document().text_in(range);
    let new = if r.chance(50) {
        flat.to_uppercase()
    } else {
        flat.to_lowercase()
    };
    e.replace_range(range, &new);
}

fn table_step(r: &mut Rng, e: &mut EditorState, clip: &mut Vec<Fragment>) -> (String, Allowed) {
    let d = e.document().clone();
    let tables: Vec<usize> = (0..d.block_count())
        .filter(|&i| d.blocks()[i].is_table())
        .collect();
    match r.below(36) {
        0 | 1 => {
            e.set_selection(Selection::from_range(random_range(r, &d)));
            let _ = (e.covered_cells(), e.selected_text(), e.selection_stats());
            clip.push(e.copy());
            ("select and copy".into(), Allowed::Nothing)
        }
        2 | 3 if !tables.is_empty() => {
            // Between two cells of one table, or from a cell out of it.
            let i = *r.pick(&tables);
            let b = &d.blocks()[i];
            let a = Position::new(i, r.below(b.len() + 1));
            let z = if r.chance(70) {
                Position::new(i, r.below(b.len() + 1))
            } else {
                random_position(r, &d)
            };
            e.set_selection(Selection::new(a, z));
            let _ = (e.covered_cells(), e.selected_text(), e.selection_stats());
            clip.push(e.copy());
            ("select cells".into(), Allowed::Nothing)
        }
        4 => {
            e.select_all();
            ("select all".into(), Allowed::Nothing)
        }
        5 | 6 => {
            let t = *r.pick(CELL_TEXT);
            e.insert_text(t);
            (format!("type {t:?}"), Allowed::Replace { paste: false })
        }
        7 => {
            e.insert_paragraph_break();
            ("enter".into(), Allowed::Replace { paste: false })
        }
        8 => {
            e.insert_soft_break();
            ("soft break".into(), Allowed::Replace { paste: false })
        }
        9 => {
            e.backspace();
            ("backspace".into(), Allowed::Edit)
        }
        10 => {
            e.delete_forward();
            ("delete".into(), Allowed::Edit)
        }
        11 => {
            match r.below(4) {
                0 => e.delete_word_backward(),
                1 => e.delete_word_forward(),
                2 => e.delete_to_line_start(),
                _ => e.delete_to_line_end(),
            };
            ("delete a word or a line".into(), Allowed::Edit)
        }
        12 => {
            e.delete_selection();
            ("delete selection".into(), Allowed::Edit)
        }
        13 => {
            e.cut();
            ("cut".into(), Allowed::Replace { paste: false })
        }
        14 | 15 if !clip.is_empty() => {
            let f = r.pick(clip).clone();
            if r.chance(35) {
                // Vim's put.
                e.paste_inserting(&f);
                ("paste inserting".into(), Allowed::Insert)
            } else {
                e.paste(&f);
                ("paste".into(), Allowed::Replace { paste: true })
            }
        }
        16 => {
            let rows = 1 + r.below(3);
            let text: Vec<String> = (0..rows)
                .map(|k| {
                    (0..1 + r.below(3))
                        .map(|c| format!("{k}{c}"))
                        .collect::<Vec<_>>()
                        .join("\t")
                })
                .collect();
            match r.below(5) {
                4 => {
                    e.paste_inserting(&Fragment::from_plain_text(&text.join("\n")));
                    ("paste tab-separated text inserting".into(), Allowed::Insert)
                }
                0 => {
                    e.paste_plain_text("pasted words");
                    ("paste plain text".into(), Allowed::Replace { paste: true })
                }
                1 => {
                    e.insert_link("a link", "https://example.com");
                    ("insert link".into(), Allowed::Replace { paste: false })
                }
                _ => {
                    e.paste_plain_text(&text.join("\n"));
                    (
                        "paste tab-separated text".into(),
                        Allowed::Replace { paste: true },
                    )
                }
            }
        }
        17 => {
            let kind = random_kind(r);
            e.set_block_kind(kind.clone());
            (format!("turn into {kind:?}"), Allowed::Nothing)
        }
        18 => {
            change_case(r, e);
            ("change case".into(), Allowed::Case)
        }
        19 => {
            match r.below(3) {
                0 => e.toggle_style(InlineStyle::Bold),
                1 => e.set_highlight(Some(Highlight::Yellow)),
                _ => e.clear_formatting(),
            };
            ("format".into(), Allowed::Nothing)
        }
        20 => {
            if r.chance(50) {
                e.indent();
            } else {
                e.outdent();
            }
            ("tab".into(), Allowed::Rearrange)
        }
        21 => {
            if r.chance(50) {
                e.move_blocks_up();
            } else {
                e.move_blocks_down();
            }
            ("move".into(), Allowed::Rearrange)
        }
        22 | 23 => {
            match r.below(4) {
                0 => e.insert_rows_above(),
                1 => e.insert_rows_below(),
                2 => e.insert_columns_left(),
                _ => e.insert_columns_right(),
            };
            ("insert rows or columns".into(), Allowed::Rearrange)
        }
        24 => {
            let Some((i, rect)) = e.table_target() else {
                return ("nothing to delete".into(), Allowed::Nothing);
            };
            let id = e.document().blocks()[i].id();
            let columns = e.document().blocks()[i].column_count();
            let rows = e.document().blocks()[i].row_count();
            let (what, rect) = match r.below(3) {
                0 => {
                    e.delete_rows();
                    (
                        "delete rows",
                        CellRect {
                            rows: rect.rows,
                            columns: 0..columns,
                        },
                    )
                }
                1 => {
                    e.delete_columns();
                    (
                        "delete columns",
                        CellRect {
                            rows: 0..rows,
                            columns: rect.columns,
                        },
                    )
                }
                _ => {
                    e.delete_table();
                    (
                        "delete table",
                        CellRect {
                            rows: 0..rows,
                            columns: 0..columns,
                        },
                    )
                }
            };
            (what.into(), Allowed::Remove { id, rect })
        }
        25 => {
            match r.below(4) {
                0 => e.widen_column(),
                1 => e.narrow_column(),
                2 => e.equal_column_widths(),
                _ => {
                    let w: Vec<u16> = (0..1 + r.below(5)).map(|_| r.below(900) as u16).collect();
                    let i = tables.first().copied().unwrap_or(0);
                    e.set_column_widths(i, Some(&w))
                }
            };
            ("widths".into(), Allowed::Nothing)
        }
        26 => {
            e.toggle_header_row();
            ("header row".into(), Allowed::Nothing)
        }
        27 => {
            e.set_alignment(random_alignment(r));
            ("align".into(), Allowed::Nothing)
        }
        28 => {
            match r.below(5) {
                0 => e.insert_table(),
                1 => e.paragraph_above_table(),
                2 => e.paragraph_below_table(),
                3 => e.insert_page_break(),
                _ => e.insert_divider(),
            };
            ("insert beside".into(), Allowed::Nothing)
        }
        29 => {
            e.select_table();
            ("select table".into(), Allowed::Nothing)
        }
        30 => {
            if r.chance(50) {
                e.next_cell();
            } else {
                e.previous_cell();
            }
            ("next or previous cell".into(), Allowed::Rearrange)
        }
        32 | 33 => {
            // A case change over a range that ends on the void block right
            // above a table, from anywhere before it.
            let ends: Vec<usize> = (0..d.block_count().saturating_sub(1))
                .filter(|&i| d.blocks()[i].kind().is_void() && d.blocks()[i + 1].is_table())
                .collect();
            let Some(&end) = (!ends.is_empty()).then(|| r.pick(&ends)) else {
                return ("no void block above a table".into(), Allowed::Nothing);
            };
            let from = r.below(end + 1);
            let b = &d.blocks()[from];
            let start = Position::new(
                from,
                if r.chance(50) {
                    0
                } else {
                    r.below(b.len() + 1)
                },
            );
            let range = TextRange::new(start, Position::new(end, 0));
            e.set_selection(Selection::from_range(range));
            // The runner changes the case next, from this selection.
            (SELECT_ABOVE_A_TABLE.into(), Allowed::Nothing)
        }
        31 if !tables.is_empty() => {
            let i = *r.pick(&tables);
            let b = &d.blocks()[i];
            e.set_caret(Position::new(i, r.below(b.len() + 1)));
            ("caret in a table".into(), Allowed::Nothing)
        }
        _ => {
            if r.chance(50) {
                e.undo();
            } else {
                e.redo();
            }
            ("undo or redo".into(), Allowed::Rearrange)
        }
    }
}

#[test]
fn random_edits_and_commands_keep_every_invariant_and_every_cells_text() {
    for seed in 0..seeds(60) {
        let mut r = Rng::new(seed.wrapping_add(0x7AB1E));
        let doc = random_table_document(&mut r);
        let mut e = EditorState::new(doc.clone());
        let mut clip = Vec::new();
        let mut log: Vec<String> = Vec::new();
        for _ in 0..160 {
            let was = before(&e);
            let (what, allowed) = table_step(&mut r, &mut e, &mut clip);
            log.push(what.clone());
            if let Err(err) = e.check_invariants() {
                panic!("seed {seed}: after {log:?}: {err}");
            }
            if !matches!(what.as_str(), "undo or redo") {
                check_cells(&e, &was, &allowed, &format!("seed {seed}: {log:?}"));
            }
            if what == SELECT_ABOVE_A_TABLE {
                // A case change, or text in place of what is selected
                // (review K1), over that selection.
                let was = before(&e);
                let (what, allowed) = match r.below(6) {
                    0 => {
                        e.insert_text("typed");
                        ("type over it", Allowed::Replace { paste: false })
                    }
                    1 if !clip.is_empty() => {
                        let f = r.pick(&clip).clone();
                        e.paste(&f);
                        ("paste over it", Allowed::Replace { paste: true })
                    }
                    2 => {
                        e.insert_paragraph_break();
                        ("enter over it", Allowed::Replace { paste: false })
                    }
                    3 => {
                        e.cut();
                        ("cut it", Allowed::Replace { paste: false })
                    }
                    _ => {
                        change_case(&mut r, &mut e);
                        ("change case", Allowed::Case)
                    }
                };
                log.push(what.into());
                if let Err(err) = e.check_invariants() {
                    panic!("seed {seed}: after {log:?}: {err}");
                }
                check_cells(&e, &was, &allowed, &format!("seed {seed}: {log:?}"));
            }
        }
        // Everything undone is the document it began as.
        while e.undo() {}
        assert_eq!(e.document(), &doc, "seed {seed}: undo all");
    }
}
