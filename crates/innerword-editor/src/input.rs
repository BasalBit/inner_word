//! Platform text input: typed characters, IME composition, dead keys, the
//! emoji palette. Implements GPUI's `EntityInputHandler` for [`Editor`]; the
//! element registers it every frame while the editor is focused, editable
//! and [`Editor::text_input_enabled`].
//!
//! The platform talks in UTF-16 offsets into "the document". For the editor
//! that document is one block: the block holding the composition, or else
//! the block of the selection's start; in a table, one cell of it (the
//! cell of the composition, or of the selection's start), so that an input
//! method never sees, counts or replaces a separator between cells
//! (`docs/tables-design.md`, 3.3). Conversions use innerword-core's
//! block-local helpers.
//!
//! A composition that starts over cells a selection covers as cells
//! empties them first and composes in the first of them, as typing does;
//! a replacement the engine refuses (it would run across cells) leaves
//! nothing marked.
//!
//! A composition is kept as a marked byte range in the UI ([`MarkedText`])
//! and written into the document with `replace_range` inside one undo group,
//! as innerword-core's guide prescribes, so a whole composition is one undo
//! step. The element draws the marked range underlined; the part of it the
//! input method reports as selected is the editor's selection.

use std::{ops::Range, time::Duration};

use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window};
use innerword_core::{Position, Selection, TextRange};

use crate::{editor::Editor, events::EditorEvent, scroll::Autoscroll};

/// A pause in typing this long ends the undo step: `cmd-z` after it takes
/// back what was typed since, not the whole paragraph.
pub(crate) const TYPING_PAUSE: Duration = Duration::from_millis(800);

/// UTF-16 code units of the characters that start in `bytes` (a slice of
/// UTF-8 text, which may begin or end inside a character).
fn utf16_units(bytes: &[u8]) -> usize {
    // One unit per character, two for those outside the basic plane (four
    // bytes of UTF-8). Counted in blocks, so that the loop over one block
    // is plain byte arithmetic the compiler can vectorise.
    bytes
        .chunks(4096)
        .map(|block| {
            block.iter().fold(0u32, |units, byte| {
                units + u32::from(byte & 0xC0 != 0x80) + u32::from(*byte >= 0xF0)
            }) as usize
        })
        .sum()
}

/// The UTF-16 offset of byte `offset` in `text` (rounded down to the
/// start of a character). Like `innerword_core::text::utf8_to_utf16`, but
/// fast enough to answer the platform about a position deep in a
/// megabyte of text several times per keystroke.
pub(crate) fn offset_to_utf16(text: &str, offset: usize) -> usize {
    let offset = innerword_core::text::floor_char_boundary(text, offset);
    utf16_units(&text.as_bytes()[..offset])
}

/// The byte offset of UTF-16 offset `target` in `text` (clamped; an
/// offset inside a surrogate pair gives the start of that character).
/// The counterpart of [`offset_to_utf16`].
pub(crate) fn utf16_to_offset(text: &str, target: usize) -> usize {
    const BLOCK: usize = 4096;
    let bytes = text.as_bytes();
    let mut units = 0;
    let mut at = 0;
    // Whole blocks that end before the target.
    while at < bytes.len() {
        let end = (at + BLOCK).min(bytes.len());
        let here = utf16_units(&bytes[at..end]);
        if units + here > target {
            break;
        }
        units += here;
        at = end;
    }
    // A block may end inside a character, which was counted with it.
    let at = innerword_core::text::ceil_char_boundary(text, at);
    for (index, character) in text[at..].char_indices() {
        let next = units + character.len_utf16();
        if next > target {
            return at + index;
        }
        units = next;
    }
    text.len()
}

/// An IME composition in progress: bytes `range` of block `block`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MarkedText {
    pub(crate) block: usize,
    pub(crate) range: Range<usize>,
}

impl Editor {
    /// The block the platform input handler currently talks about.
    fn input_block(&self) -> usize {
        self.input_scope().0
    }

    /// The document the platform input handler talks about: a block, and
    /// the bytes of it that are that document (the whole block, or in a
    /// table the cell of the composition or of the selection's start).
    pub(crate) fn input_scope(&self) -> (usize, Range<usize>) {
        let document = self.state.document();
        let (index, at) = match &self.marked {
            Some(marked) => (marked.block, Some(marked.range.start)),
            None => {
                let start = self.state.selection().start();
                (start.block, Some(start.offset))
            }
        };
        let index = index.min(document.block_count() - 1);
        let Some(block) = document.block(index) else {
            return (index, 0..0);
        };
        let whole = 0..block.len();
        if !block.is_table() {
            return (index, whole);
        }
        let cell = at
            .and_then(|offset| block.cell_at(offset))
            .map(|(_, range)| range);
        (index, cell.unwrap_or(whole))
    }

    /// The text of the input scope.
    fn scope_text(&self, index: usize, scope: &Range<usize>) -> &str {
        self.state
            .document()
            .block(index)
            .and_then(|block| block.text().get(scope.clone()))
            .unwrap_or("")
    }

    /// Ends a composition: forgets the marked range and closes its undo
    /// group. The composed text stays in the document.
    pub(crate) fn end_composition(&mut self) {
        if self.marked.take().is_some() {
            self.state.end_undo_group();
        }
    }

    /// The marked text range in document positions, while an IME
    /// composition is in progress.
    pub fn marked_range(&self) -> Option<TextRange> {
        self.marked
            .as_ref()
            .map(|marked| TextRange::in_block(marked.block, marked.range.start, marked.range.end))
    }

    /// Block-local byte range for a platform UTF-16 range of the input
    /// scope (it never leaves the scope).
    fn bytes_for_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let (index, scope) = self.input_scope();
        let text = self.scope_text(index, &scope);
        let start = utf16_to_offset(text, range.start);
        // The end is usually close to the start.
        let length = range.end.saturating_sub(range.start);
        let end = start + utf16_to_offset(&text[start..], length);
        scope.start + start..scope.start + end
    }

    /// The UTF-16 range in the input scope of block-local bytes `range`
    /// (clamped to the scope).
    fn utf16_for_bytes(&self, range: &Range<usize>) -> Range<usize> {
        let (index, scope) = self.input_scope();
        let text = self.scope_text(index, &scope);
        let clamp = |offset: usize| offset.clamp(scope.start, scope.end) - scope.start;
        let start_byte = innerword_core::text::floor_char_boundary(text, clamp(range.start));
        let end_byte =
            innerword_core::text::floor_char_boundary(text, clamp(range.end)).max(start_byte);
        let start = offset_to_utf16(text, start_byte);
        start..start + utf16_units(&text.as_bytes()[start_byte..end_byte])
    }

    /// The selection clipped to the input scope, as block-local bytes.
    fn selection_in_scope(&self) -> Range<usize> {
        let (block, scope) = self.input_scope();
        let selection = self.state.selection();
        let range = self
            .state
            .document()
            .range_in_block(selection.range(), block)
            .unwrap_or_else(|| {
                let offset = if selection.head.block == block {
                    selection.head.offset
                } else {
                    0
                };
                offset..offset
            });
        let clamp = |offset: usize| offset.clamp(scope.start, scope.end);
        clamp(range.start)..clamp(range.end)
    }

    /// Ends the typing undo step after a pause (see [`TYPING_PAUSE`]).
    /// Called after every typed insertion; each call restarts the wait.
    fn break_undo_after_pause(&mut self, cx: &mut Context<Self>) {
        self.typing_pause = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING_PAUSE).await;
            this.update(cx, |editor, _| {
                if editor.marked.is_none() {
                    editor.state.break_undo_group();
                }
            })
            .ok();
        }));
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let index = self.input_block();
        let block = self.state.document().block(index)?;
        let range = self.bytes_for_utf16(&range_utf16);
        let text = block.text().get(range.clone()).map(str::to_string);
        adjusted_range.replace(self.utf16_for_bytes(&range));
        text
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let index = self.input_block();
        self.state.document().block(index)?;
        let range = self.selection_in_scope();
        Some(UTF16Selection {
            range: self.utf16_for_bytes(&range),
            reversed: self.state.selection().is_reversed(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.marked.as_ref()?;
        self.state.document().block(marked.block)?;
        Some(self.utf16_for_bytes(&marked.range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.end_composition();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config.read_only || !self.text_input_enabled {
            return;
        }
        let index = self.input_block();
        let explicit = range_utf16
            .as_ref()
            .map(|range| self.bytes_for_utf16(range))
            .or_else(|| self.marked.as_ref().map(|marked| marked.range.clone()));
        let selection_before = self.state.selection();
        self.in_ime_edit = true;
        let composing = explicit.is_some();
        // A range that is not the composition's own marked text: the
        // platform replaces text that was committed earlier.
        let replaced = explicit
            .as_ref()
            .filter(|range| {
                self.marked
                    .as_ref()
                    .is_none_or(|marked| marked.block != index || marked.range != **range)
            })
            .map(|range| TextRange::in_block(index, range.start, range.end));
        match explicit {
            // Plain typing: the engine replaces the selection and runs the
            // input rules and smart punctuation.
            None => {
                self.state.insert_text(text);
            }
            // The end of a composition, or the platform replacing a range
            // (accent menu, text replacement): no input rules.
            Some(range) => {
                let range = TextRange::in_block(index, range.start, range.end);
                if self.marked.is_none() {
                    self.state.begin_undo_group();
                }
                self.state.set_caret(range.start);
                if self.state.replace_range(range, text) {
                    let inserted = innerword_core::text::normalize_input(text).len();
                    self.state
                        .set_caret(Position::new(index, range.start.offset + inserted));
                }
                self.state.end_undo_group();
            }
        }
        // The composition, if any, is over; its undo group was closed above
        // or is closed here.
        if !composing {
            self.end_composition();
        } else {
            self.marked = None;
        }
        // Reported when the document changed, ahead of `Edited`. An empty
        // text that only removed a composition typed nothing.
        let input = (!text.is_empty() || replaced.is_some()).then(|| EditorEvent::TextInput {
            text: text.to_string(),
            replaced,
        });
        self.finish_edit_announced(selection_before, Autoscroll::Fit, input, cx);
        self.in_ime_edit = false;
        self.break_undo_after_pause(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config.read_only || !self.text_input_enabled {
            return;
        }
        let selection_before = self.state.selection();
        self.in_ime_edit = true;
        if self.marked.is_none() {
            // The whole composition is one undo step.
            self.state.begin_undo_group();
            // A composition that starts over a selection of several blocks,
            // or over cells a selection covers as cells, deletes it first,
            // as typing does: covered cells are emptied and it composes in
            // the first one; a selection that starts outside a table never
            // composes in a cell (an empty paragraph stays above the
            // table, `EditorState::delete_selection_to_type`).
            if range_utf16.is_none() {
                let selection = self.state.selection().range();
                if selection.start.block != selection.end.block
                    || !self.state.covered_tables().is_empty()
                {
                    self.state.delete_selection_to_type();
                }
            }
        }
        let index = self.input_block();
        let range = range_utf16
            .as_ref()
            .map(|range| self.bytes_for_utf16(range))
            .or_else(|| self.marked.as_ref().map(|marked| marked.range.clone()))
            .unwrap_or_else(|| self.selection_in_scope());
        self.state.set_caret(Position::new(index, range.start));
        let replaced = self
            .state
            .replace_range(TextRange::in_block(index, range.start, range.end), new_text);
        if !replaced {
            // The engine refused (a range across cells): nothing is
            // marked, and the composition's undo step ends.
            self.marked = None;
            self.state.end_undo_group();
            self.finish_edit(selection_before, Autoscroll::Fit, cx);
            self.in_ime_edit = false;
            return;
        }
        let inserted = innerword_core::text::normalize_input(new_text);
        // The part of the composition the input method has selected (the
        // clause being converted), relative to the inserted text; without
        // one the caret goes to its end.
        let selected = new_selected_range_utf16
            .map(|selected| {
                innerword_core::text::utf16_to_utf8(&inserted, selected.start)
                    ..innerword_core::text::utf16_to_utf8(&inserted, selected.end)
            })
            .unwrap_or(inserted.len()..inserted.len());
        self.state.set_selection(Selection::new(
            Position::new(index, range.start + selected.start),
            Position::new(index, range.start + selected.end.max(selected.start)),
        ));
        if inserted.is_empty() {
            // The composition was cancelled.
            self.marked = None;
            self.state.end_undo_group();
        } else {
            self.marked = Some(MarkedText {
                block: index,
                range: range.start..range.start + inserted.len(),
            });
        }
        self.finish_edit(selection_before, Autoscroll::Fit, cx);
        self.in_ime_edit = false;
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let index = self.input_block();
        let range = self.bytes_for_utf16(&range_utf16);
        if range.is_empty() {
            let position = Position::new(index, range.start);
            // The input method's window goes where the caret is drawn.
            if position == self.state.selection().head && self.caret_is_upstream() {
                return self.caret_line_bounds();
            }
            return self.position_bounds(position);
        }
        self.range_bounds(TextRange::in_block(index, range.start, range.end))?
            .into_iter()
            .next()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let position = self.position_at_point(point)?;
        let (index, scope) = self.input_scope();
        if position.block != index {
            let block = self.state.document().block(position.block)?;
            return Some(offset_to_utf16(block.text(), position.offset));
        }
        // Only the scope is the input method's document: a point over
        // another cell answers nothing.
        if !scope.contains(&position.offset) && position.offset != scope.end {
            return None;
        }
        let text = self.scope_text(index, &scope);
        Some(offset_to_utf16(text, position.offset - scope.start))
    }
}
