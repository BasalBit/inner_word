//! Tables in the editor: what the caret's table is, the commands of a
//! table, and the drag of a column's border with the pointer
//! (`docs/tables-design.md`, 3, 4.5, 4.11 and 5).
//!
//! The editing engine (`innerword_core::EditorState`) does every change;
//! this module decides when a command is a table's and says so to whoever
//! asks.
//!
//! **A command of a table** (Insert Row Above and the others of
//! [`crate::actions`]) is taken only while the caret is in a table; anywhere
//! else, and in a compact editor, it does nothing and the action travels on,
//! so that whoever is further out can say what it needs (as the image's
//! commands do). Insert Table is taken anywhere in a document editor. The
//! commands that have a key of their own and mean something else in a table
//! (`tab`, `shift-tab`, `alt-up`, `alt-down`, `cmd-enter`, the align keys)
//! decide in the engine, from the selection when the key arrives: never
//! from a key context set by an earlier frame.
//!
//! **The drag of a column's border.** Over an inner border of a table (3
//! window pixels on either side of its rule, over the table's whole height
//! on every sheet, the copy of its header included) the pointer is the
//! resize cursor, and a press there starts a drag that trades width between
//! the two columns beside the border; the others do not move. Each keeps
//! [`MIN_COLUMN_WIDTH`], the share moves in steps of five thousandths and
//! snaps to where the border stands under equal shares when it comes within
//! [`SNAP_DISTANCE`] window pixels of it. A chip near the pointer says the
//! two shares. While the button is held nothing of the document changes:
//! the layout shows the table at the dragged widths
//! (`DocumentLayout::set_table_preview`). The release stores them as one
//! undo step, unless they are the widths the table had; `escape` ends the
//! drag with nothing changed. The drag holds the table by the id of its
//! block and the number of its columns at the press: when a change made
//! meanwhile (an agent's, an undo, a command of the menu bar) removes the
//! table or changes its number of columns, the drag ends as `escape` ends
//! it.

use gpui::{Bounds, Context, Pixels, Window, px};
use innerword_core::{
    Alignment, BlockId, Cell, CellRect, EditorState, Fragment,
    table::{MAX_ROWS, MIN_COLUMN_WIDTH, equal_widths},
};

use crate::{
    editor::Editor,
    events::{EditorEvent, TableNotice},
    mouse::Drag,
    scroll::Autoscroll,
};

/// A border that is dragged snaps to where it stands under equal shares
/// when it is this close to it, in window pixels (an image's width snaps
/// as close).
pub(crate) const SNAP_DISTANCE: f32 = 6.;
/// How far on either side of a column's rule a press takes the border, in
/// window pixels.
pub(crate) const BORDER_SLACK: Pixels = px(3.);
/// The steps a dragged border moves in, in thousandths of the table.
const DRAG_STEP: f32 = 5.;

/// The caret's table, as the tools and the app see it
/// ([`Editor::table_at_caret`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableAtCaret {
    /// The index of the table's block.
    pub block: usize,
    /// The cell the caret (the selection's head) is in.
    pub cell: Cell,
    /// How many rows the table has.
    pub rows: usize,
    /// How many columns the table has.
    pub columns: usize,
    /// Its first row is a header row.
    pub header: bool,
    /// The alignment of the caret's column.
    pub align: Alignment,
    /// The alignments of the columns the table commands act on (the
    /// covered columns, or the caret's column), each once, in the order
    /// the columns have them. One entry when they all agree: what a menu
    /// checks.
    pub column_aligns: Vec<Alignment>,
    /// The widths the writer set (thousandths of the table's width), or
    /// `None`: equal shares.
    pub widths: Option<Vec<u16>>,
    /// The cells the selection covers in this table as cells (a rectangle,
    /// or the rows up to its edge when the selection runs out of it);
    /// `None` for a caret or a selection inside one cell.
    pub covered: Option<CellRect>,
}

/// A place where a press takes a column's border: the rule between column
/// `border` and the next one of the table of block `block`, in window
/// coordinates, as the last frame drew it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BorderZone {
    pub(crate) block: BlockId,
    pub(crate) border: usize,
    pub(crate) bounds: Bounds<Pixels>,
}

/// The pointer holds the border between column `border` and the next one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ColumnResize {
    pub(crate) block: BlockId,
    /// The table's number of columns at the press.
    columns: usize,
    pub(crate) border: usize,
    /// The widths in force at the press.
    start: Box<[u16]>,
    /// Window x of the press.
    pressed_x: Pixels,
    /// How wide the table is, in layout units.
    table_width: Pixels,
    /// The pointer has moved since the press.
    moved: bool,
    /// The widths that are shown now.
    pub(crate) widths: Box<[u16]>,
}

impl ColumnResize {
    /// What the chip says: the shares of the two columns beside the
    /// border, in whole percent ("35 % · 15 %").
    pub(crate) fn label(&self) -> String {
        let percent = |width: u16| (u32::from(width) + 5) / 10;
        let left = self.widths.get(self.border).copied().unwrap_or(0);
        let right = self.widths.get(self.border + 1).copied().unwrap_or(0);
        format!("{} % \u{00B7} {} %", percent(left), percent(right))
    }
}

/// The widths after the border right of column `border` moved by `delta`
/// thousandths from where it stood in `start`: the two columns beside it
/// trade, each keeping [`MIN_COLUMN_WIDTH`], in steps of [`DRAG_STEP`]
/// from where the border stood (the move is stepped, not the share, so a
/// border off the grid of steps, which Wider and Narrower Column leave,
/// stays where it is until the pointer has moved half a step); within
/// `snap` thousandths of where the border stands under equal shares it
/// stands there.
fn dragged_widths(start: &[u16], border: usize, delta: f32, snap: f32) -> Box<[u16]> {
    let mut widths: Box<[u16]> = start.into();
    let (Some(&left), Some(&right)) = (start.get(border), start.get(border + 1)) else {
        return widths;
    };
    // Under half a step the border stands where it stood, also when that
    // is near where equal shares put it.
    if delta.abs() < DRAG_STEP / 2. {
        return widths;
    }
    let pair = f32::from(left) + f32::from(right);
    let min = f32::from(MIN_COLUMN_WIDTH);
    let before: f32 = start[..border].iter().map(|width| f32::from(*width)).sum();
    let equal = equal_widths(start.len());
    let equal_border: f32 = equal[..=border].iter().map(|width| f32::from(*width)).sum();
    let wanted = f32::from(left) + delta;
    let snapped = equal_border - before;
    let new_left = if (before + wanted - equal_border).abs() <= snap
        && (min..=pair - min).contains(&snapped)
    {
        snapped
    } else {
        (f32::from(left) + (delta / DRAG_STEP).round() * DRAG_STEP).clamp(min, pair - min)
    };
    widths[border] = new_left.round() as u16;
    widths[border + 1] = (pair - new_left).round() as u16;
    widths
}

impl Editor {
    /// The table the caret is in, with the caret's cell and what the
    /// selection covers there: what the tools (the format menu, the text
    /// menu) and the app (the status bar's item) ask. `None` when the
    /// selection's head is not in a table.
    pub fn table_at_caret(&self) -> Option<TableAtCaret> {
        let (block, cell) = self.state.table_at_caret()?;
        let table_block = self.state.document().block(block)?;
        let table = table_block.as_table()?;
        let covered = self
            .state
            .covered_cells()
            .filter(|(index, _)| *index == block)
            .map(|(_, rect)| rect);
        let mut column_aligns = Vec::new();
        if let Some((_, rect)) = self.state.table_target() {
            for column in rect.columns {
                let align = table.align(column);
                if !column_aligns.contains(&align) {
                    column_aligns.push(align);
                }
            }
        }
        Some(TableAtCaret {
            block,
            cell,
            rows: table_block.row_count(),
            columns: table.columns(),
            header: table.header(),
            align: table.align(cell.column),
            column_aligns,
            widths: table.widths_set().then(|| table.widths().into_owned()),
            covered,
        })
    }

    /// Runs a command of a table: only with the caret in a table of a
    /// document editor; anywhere else the action travels on. Returns what
    /// the command answered (`None` when it was not run, or in read-only
    /// mode).
    fn table_command(
        &mut self,
        cx: &mut Context<Self>,
        command: impl FnOnce(&mut EditorState) -> bool,
    ) -> Option<bool> {
        if self.config.mode.is_compact() || self.state.table_at_caret().is_none() {
            cx.propagate();
            return None;
        }
        self.user_edit(command, cx)
    }

    /// Tells whoever shows toasts why a command of a table did nothing.
    pub(crate) fn table_notice(&mut self, notice: TableNotice, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::TableNotice(notice));
    }

    /// Whether the caret is in the last cell of a table that has as many
    /// rows as a table can have: where `tab` cannot add a row.
    pub(crate) fn in_the_last_cell_of_a_full_table(&self) -> bool {
        let Some((block, cell)) = self.state.table_at_caret() else {
            return false;
        };
        let Some(table) = self.state.document().block(block) else {
            return false;
        };
        let rows = table.row_count();
        rows >= MAX_ROWS && cell.row + 1 == rows && cell.column + 1 == table.column_count()
    }

    /// Whether pasting `fragment` here fills a table past its limits, which
    /// joins what does not fit into its last row or column.
    pub(crate) fn paste_overflows(&self, fragment: &Fragment) -> bool {
        self.state.paste_overflows_table(fragment)
    }

    /// Pastes `text` as plain text, as Paste does with text and Paste as
    /// Plain Text always does: tab-separated text pasted into a table
    /// fills its cells, and when it fills them past the table's limits the
    /// writer is told that what did not fit was joined.
    pub(crate) fn paste_plain_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let joins = text.contains('\t') && self.paste_overflows(&Fragment::from_plain_text(text));
        let pasted = self.user_edit(|state| state.paste_plain_text(text), cx) == Some(true);
        if pasted && joins {
            self.table_notice(TableNotice::PasteJoined, cx);
        }
    }

    pub(crate) fn insert_table(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.config.mode.is_compact() {
            cx.propagate();
            return;
        }
        self.user_edit(|state| state.insert_table(), cx);
    }

    pub(crate) fn insert_row_above(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.table_command(cx, |state| state.insert_rows_above()) == Some(false) {
            self.table_notice(TableNotice::TooManyRows, cx);
        }
    }

    pub(crate) fn insert_row_below(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.table_command(cx, |state| state.insert_rows_below()) == Some(false) {
            self.table_notice(TableNotice::TooManyRows, cx);
        }
    }

    pub(crate) fn insert_column_left(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.table_command(cx, |state| state.insert_columns_left()) == Some(false) {
            self.table_notice(TableNotice::TooManyColumns, cx);
        }
    }

    pub(crate) fn insert_column_right(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.table_command(cx, |state| state.insert_columns_right()) == Some(false) {
            self.table_notice(TableNotice::TooManyColumns, cx);
        }
    }

    pub(crate) fn delete_row(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.table_command(cx, |state| state.delete_rows());
    }

    pub(crate) fn delete_column(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.table_command(cx, |state| state.delete_columns());
    }

    pub(crate) fn delete_table(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.table_command(cx, |state| state.delete_table());
    }

    pub(crate) fn toggle_header_row(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.table_command(cx, |state| state.toggle_header_row());
    }

    pub(crate) fn widen_column(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.table_command(cx, |state| state.widen_column()) == Some(false) {
            self.table_notice(TableNotice::CannotWiden, cx);
        }
    }

    pub(crate) fn narrow_column(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.table_command(cx, |state| state.narrow_column()) == Some(false) {
            self.table_notice(TableNotice::CannotNarrow, cx);
        }
    }

    pub(crate) fn equal_column_widths(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.table_command(cx, |state| state.equal_column_widths());
    }

    /// Select Table changes the selection only: also in read-only mode.
    pub(crate) fn select_table(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.config.mode.is_compact() || self.state.table_at_caret().is_none() {
            cx.propagate();
            return;
        }
        self.edit(|state| state.select_table(), cx);
    }

    pub(crate) fn paragraph_above_table(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.table_command(cx, |state| state.paragraph_above_table());
    }

    pub(crate) fn paragraph_below_table(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.table_command(cx, |state| state.paragraph_below_table());
    }
}

// --- The drag of a column's border ----------------------------------------------

impl Editor {
    /// The border zone under a window point, as the last frame drew it.
    pub(crate) fn border_zone_at(&self, at: gpui::Point<Pixels>) -> Option<BorderZone> {
        // The last zone drawn wins, as the last cursor set does.
        self.border_zones
            .iter()
            .rev()
            .find(|zone| zone.bounds.contains(&at))
            .copied()
    }

    /// A press on the border of a column. Says whether a drag began.
    pub(crate) fn start_column_resize(
        &mut self,
        zone: BorderZone,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.config.read_only || self.config.mode.is_compact() {
            return false;
        }
        let Some(index) = self.block_index(zone.block) else {
            return false;
        };
        let Some(table) = self
            .state
            .document()
            .block(index)
            .and_then(|b| b.as_table())
        else {
            return false;
        };
        let columns = table.columns();
        if zone.border + 1 >= columns {
            return false;
        }
        let start: Box<[u16]> = table.widths().into_owned().into();
        let table_width = self
            .with_layout(|lay| {
                let placed = lay.placed(index)?;
                let edges = &placed.layout.table.as_ref()?.edges;
                Some(*edges.last()? - *edges.first()?)
            })
            .flatten()
            .unwrap_or(px(0.));
        if table_width <= px(0.) {
            return false;
        }
        self.end_composition();
        self.state.break_undo_group();
        self.drag = Some(Drag::ResizeColumn(ColumnResize {
            block: zone.block,
            columns,
            border: zone.border,
            widths: start.clone(),
            start,
            pressed_x: at.x,
            table_width,
            moved: false,
        }));
        self.last_mouse = at;
        self.watch_escape(cx);
        cx.notify();
        true
    }

    /// The index of the table a column drag holds, while it is the table
    /// the drag began on: the block is there and has as many columns as at
    /// the press.
    fn resized_table(&self, resize: &ColumnResize) -> Option<usize> {
        let index = self.block_index(resize.block)?;
        let table = self.state.document().block(index)?.as_table()?;
        (table.columns() == resize.columns).then_some(index)
    }

    /// The border follows the pointer: the layout shows the table at the
    /// new widths, and the document stays as it is.
    pub(crate) fn resize_column_to_pointer(&mut self, cx: &mut Context<Self>) {
        let Some(Drag::ResizeColumn(mut resize)) = self.drag.clone() else {
            return;
        };
        if self.resized_table(&resize).is_none() {
            return self.cancel_pointer_drag(cx);
        }
        let zoom = self.view_zoom().max(0.01);
        let per_thousandth = resize.table_width / 1000.;
        let sideways = (self.last_mouse.x - resize.pressed_x) / zoom;
        let delta = sideways / per_thousandth;
        let snap = SNAP_DISTANCE / (f32::from(per_thousandth) * zoom).max(0.0001);
        let widths = dragged_widths(&resize.start, resize.border, delta, snap);
        if resize.moved && widths == resize.widths {
            return;
        }
        resize.moved = true;
        resize.widths = widths.clone();
        let block = resize.block;
        self.drag = Some(Drag::ResizeColumn(resize));
        self.layout
            .borrow_mut()
            .set_table_preview(Some((block, widths)), self.state.document());
        cx.notify();
    }

    /// The border was let go: the widths that were shown are stored, as
    /// one undo step, when they are not the ones the table has.
    pub(crate) fn finish_column_resize(&mut self, resize: ColumnResize, cx: &mut Context<Self>) {
        // The widths are stored while the preview still shows them, so the
        // table laid out again at them takes over every cell, and then the
        // preview goes, which changes nothing that is shown.
        if let Some(index) = self
            .resized_table(&resize)
            .filter(|_| !self.config.read_only)
        {
            let current = self
                .state
                .document()
                .block(index)
                .and_then(|block| block.as_table())
                .map(|table| table.widths().into_owned());
            if resize.moved && current.as_deref() != Some(&resize.widths[..]) {
                // Nothing scrolls: the table is where the pointer is.
                self.edit_with(
                    Autoscroll::None,
                    |state| state.set_column_widths(index, Some(&resize.widths)),
                    cx,
                );
                self.state.break_undo_group();
            }
        }
        self.layout
            .borrow_mut()
            .set_table_preview(None, self.state.document());
        cx.notify();
    }

    /// After a change of the document while a border is dragged: when its
    /// table is gone or has another number of columns, the drag ends as
    /// `escape` ends it.
    pub(crate) fn check_column_resize(&mut self, cx: &mut Context<Self>) {
        if let Some(Drag::ResizeColumn(resize)) = &self.drag
            && self.resized_table(resize).is_none()
        {
            self.cancel_pointer_drag(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_border_trades_between_its_two_columns_in_steps() {
        let start = [250, 250, 250, 250];
        // 23 thousandths to the right: 25 (steps of five).
        assert_eq!(&*dragged_widths(&start, 1, 23., 0.), &[250, 275, 225, 250]);
        // Never below the minimum on either side.
        assert_eq!(
            &*dragged_widths(&start, 1, 900., 0.),
            &[250, 500 - MIN_COLUMN_WIDTH, MIN_COLUMN_WIDTH, 250]
        );
        assert_eq!(
            &*dragged_widths(&start, 1, -900., 0.),
            &[250, MIN_COLUMN_WIDTH, 500 - MIN_COLUMN_WIDTH, 250]
        );
        // Near where equal shares put it, it snaps there.
        let set = [400, 100, 500];
        let equal = equal_widths(3);
        let snapped = dragged_widths(&set, 0, -60., 10.);
        assert_eq!(&*snapped, &[equal[0], 500 - equal[0], 500]);
    }

    #[test]
    fn a_border_off_the_grid_of_steps_stays_until_the_pointer_moves_half_a_step() {
        // What Wider Column leaves of four equal columns.
        let start = [300, 233, 233, 234];
        for delta in [0., 2.4, -2.4] {
            assert_eq!(&*dragged_widths(&start, 1, delta, 6.), &start, "{delta}");
        }
        // A step is five thousandths from where it stood.
        assert_eq!(&*dragged_widths(&start, 1, 2.6, 6.), &[300, 238, 228, 234]);
        assert_eq!(&*dragged_widths(&start, 1, -5., 6.), &[300, 228, 238, 234]);
    }

    #[test]
    fn the_limits_are_what_the_sentences_say() {
        use innerword_core::table::MAX_COLUMNS;
        assert_eq!(MAX_ROWS, 1000);
        assert!(TableNotice::TooManyRows.sentence().contains("1,000"));
        assert_eq!(MAX_COLUMNS, 20);
        assert!(TableNotice::TooManyColumns.sentence().contains("20"));
        assert!(
            TableNotice::PasteJoined
                .sentence()
                .contains("1,000 rows and 20 columns")
        );
    }
}
