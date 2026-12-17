//! Tables in the workspace: what the app adds to what the editor and its
//! tools do with a table (`docs/tables-design.md`, 5).
//!
//! The editing engine changes a table, the editor lays it out, takes the
//! commands of a table while the caret is in one and lets them travel on
//! otherwise, and its tools have the table's rows in the format menu, the
//! text menu and the format bar. What is left for the workspace:
//!
//! - **A command of a table chosen outside one.** The fifteen commands are
//!   in the menu bar and the palette whenever a document is open; the
//!   fourteen that need a table come up to the workspace root when the
//!   caret is not in one, and the writer is told what they need
//!   ([`PUT_THE_CARET_IN_A_TABLE`]). Turn Into with nothing but tables
//!   under the selection comes up the same way and is told
//!   [`A_TABLE_IS_NOT_TURNED_INTO`], and Justify the same
//!   ([`A_TABLE_IS_NOT_JUSTIFIED`]); Align Left, Centre and Right with the
//!   caret in a table go to the text from a tool's field. A command the
//!   editor stopped at a table's limits says why ([`innerword_editor::TableNotice`], in
//!   `Workspace::on_editor_event`).
//! - **The status bar item "Table"** while the caret is in a table: the
//!   caret's place, and the table's menu on a click or a right-click
//!   ([`super::MenuKind::Table`], [`Workspace::table_menu_items`]): the
//!   visible control of product rule 1.
//! - **What a scripted run says about the caret's table**
//!   ([`Workspace::describe_table`]) and its `table:` steps
//!   ([`Workspace::table_step`]).

use gpui::{Action, Context, Focusable, Window};
use innerword_core::{Alignment, Block, BlockKind, Cell, Fragment, Position, table::Table};
use innerword_editor::{Autoscroll, TableAtCaret, actions as editor};
use innerword_ui::{ContextMenuItem, Toast};

use super::Workspace;

/// What is said when a command that needs a table is chosen with the
/// caret outside one.
pub const PUT_THE_CARET_IN_A_TABLE: &str = "Put the caret in a table first.";

/// What is said when Turn Into is chosen with nothing but a table under
/// the selection.
pub const A_TABLE_IS_NOT_TURNED_INTO: &str = "A table cannot be turned into another kind of block.";

/// What is said when Justify is chosen with nothing but a table under the
/// selection (a table's columns are aligned left, centre or right).
pub const A_TABLE_IS_NOT_JUSTIFIED: &str =
    "A table's columns align left, centre or right; they cannot be justified.";

/// Whether `action` is one of the fourteen commands that act on the
/// caret's table (every command of a table but Insert Table).
pub fn is_table_command(action: &dyn Action) -> bool {
    let needs_a_table: [&dyn Action; 14] = [
        &editor::InsertRowAbove,
        &editor::InsertRowBelow,
        &editor::InsertColumnLeft,
        &editor::InsertColumnRight,
        &editor::DeleteRow,
        &editor::DeleteColumn,
        &editor::DeleteTable,
        &editor::ToggleHeaderRow,
        &editor::WidenColumn,
        &editor::NarrowColumn,
        &editor::EqualColumnWidths,
        &editor::SelectTable,
        &editor::ParagraphAboveTable,
        &editor::ParagraphBelowTable,
    ];
    needs_a_table
        .iter()
        .any(|command| command.name() == action.name())
}

/// Whether `action` is Align Left, Centre or Right, which align the
/// columns of the caret's table while the caret is in one.
pub fn is_column_alignment(action: &dyn Action) -> bool {
    let alignments: [&dyn Action; 3] = [
        &editor::AlignLeft,
        &editor::AlignCenter,
        &editor::AlignRight,
    ];
    alignments
        .iter()
        .any(|command| command.name() == action.name())
}

/// Whether `action` is one of the Turn Into commands (a paragraph, a
/// heading, a list, a quote, a code block), which a table never takes.
pub fn is_turn_into(action: &dyn Action) -> bool {
    let turn_into: [&dyn Action; 12] = [
        &editor::SetParagraph,
        &editor::SetHeading1,
        &editor::SetHeading2,
        &editor::SetHeading3,
        &editor::SetHeading4,
        &editor::SetHeading5,
        &editor::SetHeading6,
        &editor::ToggleBulletList,
        &editor::ToggleNumberedList,
        &editor::ToggleTodoList,
        &editor::ToggleQuote,
        &editor::ToggleCodeBlock,
    ];
    turn_into
        .iter()
        .any(|command| command.name() == action.name())
}

impl Workspace {
    /// A command for the text came up to the workspace root while the
    /// keyboard is in the text or in one of its tools. When it is a
    /// command of a table ([`is_table_command`]) or a Turn Into that a
    /// table refused, this deals with it and returns true:
    ///
    /// - a command of a table with the caret outside one: nothing changes,
    ///   and the writer is told ([`PUT_THE_CARET_IN_A_TABLE`]);
    /// - a command of a table with the caret in one while the keyboard is
    ///   beside the text (a tool's field, the field a comment is written
    ///   in): the command goes to the text, which takes the keyboard;
    /// - Insert Table while the keyboard is in another editor (the field a
    ///   comment is written in, which takes no table): the command goes to
    ///   the text, which takes the keyboard, as it does from the library;
    /// - Align Left, Centre or Right with the caret in a table while the
    ///   keyboard is beside the text: the command goes to the text, which
    ///   takes the keyboard and aligns the table's columns;
    /// - Turn Into in the text with only tables under the selection: the
    ///   writer is told ([`A_TABLE_IS_NOT_TURNED_INTO`]); so is Justify
    ///   ([`A_TABLE_IS_NOT_JUSTIFIED`]).
    pub(crate) fn table_command_came_this_far(
        &mut self,
        action: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if is_table_command(action) {
            let (in_table, focus) = {
                let editor = self.editor.read(cx);
                (editor.table_at_caret().is_some(), editor.focus_handle(cx))
            };
            if !in_table {
                self.show_toast(Toast::new(PUT_THE_CARET_IN_A_TABLE), cx);
            } else if !focus.is_focused(window) {
                window.focus(&focus);
                window.dispatch_action(action.boxed_clone(), cx);
            }
            return true;
        }
        if action.name() == editor::InsertTable.name() {
            let focus = self.editor.read(cx).focus_handle(cx);
            if focus.is_focused(window) {
                return false;
            }
            window.focus(&focus);
            window.dispatch_action(action.boxed_clone(), cx);
            return true;
        }
        if is_column_alignment(action) {
            // Align Left, Centre and Right are the text's own alignment
            // commands outside a table; with the caret in one they align
            // its columns, and from a tool's field or the field a comment
            // is written in they go to the text, which takes the keyboard,
            // as the other items of the table's menu do. Outside a table
            // they travel on as they always did.
            let (in_table, focus) = {
                let editor = self.editor.read(cx);
                (editor.table_at_caret().is_some(), editor.focus_handle(cx))
            };
            if in_table && !focus.is_focused(window) {
                window.focus(&focus);
                window.dispatch_action(action.boxed_clone(), cx);
                return true;
            }
            return false;
        }
        if action.name() == editor::AlignJustify.name() {
            // Only what the text itself refused: a Justify from another
            // editor (the field of a comment) is that editor's business.
            let editor = self.editor.read(cx);
            if editor.focus_handle(cx).is_focused(window) && only_tables_selected(editor) {
                self.show_toast(Toast::new(A_TABLE_IS_NOT_JUSTIFIED), cx);
                return true;
            }
            return false;
        }
        if is_turn_into(action) {
            let editor = self.editor.read(cx);
            // Only what the text itself refused: a Turn Into from another
            // editor (the field of a comment) is that editor's business.
            if editor.focus_handle(cx).is_focused(window) && only_tables_selected(editor) {
                self.show_toast(Toast::new(A_TABLE_IS_NOT_TURNED_INTO), cx);
                return true;
            }
        }
        false
    }

    /// What the status bar's item says while the caret is in a table
    /// ("Table, row 2 of 5"); `None` outside a table and while no document
    /// is open.
    pub fn table_status_label(&self, cx: &gpui::App) -> Option<String> {
        self.session.as_ref()?;
        let table = self.editor.read(cx).table_at_caret()?;
        Some(match &table.covered {
            Some(rect) => format!(
                "Table, {} \u{00D7} {} cells",
                rect.rows.len(),
                rect.columns.len()
            ),
            None => format!("Table, row {} of {}", table.cell.row + 1, table.rows),
        })
    }

    /// The items of the table's menu (the status bar item "Table"): the
    /// commands of Format > Table in its groups, with Header Row checked
    /// while the header is on, the column's alignment under "Align
    /// Column" with the one in force checked, and Equal Column Widths
    /// checked while no widths are set. Empty outside a table.
    pub fn table_menu_items(&self, cx: &gpui::App) -> Vec<ContextMenuItem> {
        let editor = self.editor.read(cx);
        let Some(table) = editor.table_at_caret() else {
            return Vec::new();
        };
        let off = editor.is_read_only();
        let item = |label: &'static str, action: &dyn Action| {
            ContextMenuItem::action_boxed(label, action.boxed_clone()).disabled(off)
        };
        // Checked only while every column the commands act on has it, as
        // the text's menu has it.
        let aligned =
            |wanted: Alignment| matches!(table.column_aligns.as_slice(), [only] if *only == wanted);
        vec![
            item("Insert Row Above", &editor::InsertRowAbove),
            item("Insert Row Below", &editor::InsertRowBelow),
            item("Insert Column Left", &editor::InsertColumnLeft),
            item("Insert Column Right", &editor::InsertColumnRight),
            ContextMenuItem::separator(),
            item("Delete Row", &editor::DeleteRow),
            item("Delete Column", &editor::DeleteColumn),
            item("Delete Table", &editor::DeleteTable),
            ContextMenuItem::separator(),
            item("Header Row", &editor::ToggleHeaderRow).checked(table.header),
            ContextMenuItem::section("Align Column"),
            item("Left", &editor::AlignLeft).checked(aligned(Alignment::Left)),
            item("Centre", &editor::AlignCenter).checked(aligned(Alignment::Center)),
            item("Right", &editor::AlignRight).checked(aligned(Alignment::Right)),
            ContextMenuItem::separator(),
            item("Wider Column", &editor::WidenColumn),
            item("Narrower Column", &editor::NarrowColumn),
            item("Equal Column Widths", &editor::EqualColumnWidths).checked(table.widths.is_none()),
            ContextMenuItem::separator(),
            ContextMenuItem::action("Select Table", editor::SelectTable),
            item("Paragraph Above Table", &editor::ParagraphAboveTable),
            item("Paragraph Below Table", &editor::ParagraphBelowTable),
        ]
    }

    /// The caret's table in a scripted run's `state`:
    /// `row=2/5 column=1/3 covered=2x1 header=on widths=equal` (or
    /// `widths=300,700`), or `none`.
    pub fn describe_table(&self, cx: &gpui::App) -> String {
        if self.session.is_none() {
            return "none".into();
        }
        match self.editor.read(cx).table_at_caret() {
            Some(table) => describe(&table),
            None => "none".into(),
        }
    }
}

impl Workspace {
    /// Carries out a scripted run's `table:` step and says what came of it
    /// (`crate::automation::TableStep`).
    pub fn table_step(
        &mut self,
        step: &crate::automation::TableStep,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        use crate::automation::TableStep;
        if self.session.is_none() {
            return Err("no document is open".into());
        }
        match step {
            TableStep::Insert { rows, columns } => {
                let started = std::time::Instant::now();
                let block = generated_table(*rows, *columns);
                let (rows, columns) = (block.row_count(), block.column_count());
                let middle = Cell::new(rows / 2, columns / 2);
                let at = self.editor.update(cx, |editor, cx| {
                    editor.edit(
                        |state| {
                            state.break_undo_group();
                            let at = state.selection().head.block + 1;
                            let mut blocks = vec![block];
                            if at >= state.document().block_count() {
                                blocks.push(Block::new(BlockKind::Paragraph));
                            }
                            if !state.insert_blocks_at(at, &Fragment::new(blocks)) {
                                return None;
                            }
                            let offset = state.document().block(at)?.cell_range(middle)?.end;
                            state.set_caret(Position::new(at, offset));
                            state.break_undo_group();
                            Some(at)
                        },
                        cx,
                    )
                });
                let at = at.ok_or("the table could not be inserted")?;
                self.editor.update(cx, |editor, cx| {
                    editor.scroll_to_caret(Autoscroll::Center, cx)
                });
                Ok(format!(
                    "inserted {rows}x{columns} at block {at} in {:.1} ms, caret in row {}, column {}",
                    started.elapsed().as_secs_f64() * 1000.,
                    middle.row + 1,
                    middle.column + 1
                ))
            }
            TableStep::Cell(row, column) => {
                let cell = Cell::new(row - 1, column - 1);
                let moved = self.editor.update(cx, |editor, cx| {
                    let (index, _) = editor.state().table_at_caret()?;
                    let offset = editor.document().block(index)?.cell_range(cell)?.end;
                    editor.edit(|state| state.set_caret(Position::new(index, offset)), cx);
                    editor.scroll_to_caret(Autoscroll::Center, cx);
                    Some(index)
                });
                match moved {
                    Some(index) => Ok(format!(
                        "caret in row {row}, column {column} of block {index}"
                    )),
                    None => Err(format!(
                        "the caret is not in a table, or it has no row {row}, column {column}"
                    )),
                }
            }
            TableStep::Widths(widths) => {
                let table = self
                    .editor
                    .read(cx)
                    .table_at_caret()
                    .ok_or(PUT_THE_CARET_IN_A_TABLE)?;
                if let Some(widths) = widths {
                    if widths.len() != table.columns {
                        return Err(format!(
                            "the table has {} columns, {} widths were given",
                            table.columns,
                            widths.len()
                        ));
                    }
                    let sum: u32 = widths.iter().map(|width| u32::from(*width)).sum();
                    if sum != 1000 {
                        return Err(format!("the widths add up to {sum}, not 1000"));
                    }
                }
                // As the release of a dragged border stores them: one undo
                // step, nothing scrolls.
                let changed = self.editor.update(cx, |editor, cx| {
                    editor.edit_with(
                        Autoscroll::None,
                        |state| {
                            state.break_undo_group();
                            let changed = state.set_column_widths(table.block, widths.as_deref());
                            state.break_undo_group();
                            changed
                        },
                        cx,
                    )
                });
                let now = self
                    .editor
                    .read(cx)
                    .table_at_caret()
                    .map(|table| describe(&table))
                    .unwrap_or_default();
                Ok(format!(
                    "{} {now}",
                    if changed {
                        "widths set:"
                    } else {
                        "widths unchanged:"
                    }
                ))
            }
        }
    }
}

/// A table of `rows` and `columns` (clamped to the limits) for a scripted
/// run, a header row on, every cell holding a few words.
fn generated_table(rows: usize, columns: usize) -> Block {
    let table = Table::new(columns, true);
    let columns = table.columns();
    let rows = rows.clamp(1, innerword_core::table::MAX_ROWS);
    let grid = (0..rows)
        .map(|row| {
            (0..columns)
                .map(|column| {
                    let text = if row == 0 {
                        format!("Column {}", column + 1)
                    } else {
                        format!("Row {row}, column {}", column + 1)
                    };
                    Block::with_text(BlockKind::Paragraph, &text)
                })
                .collect()
        })
        .collect();
    // Equal shares, as a new table has: no widths stored.
    Block::table_with_cells(table, grid)
}

/// Whether every block under the editor's selection is a table.
fn only_tables_selected(editor: &innerword_editor::Editor) -> bool {
    // The editor's own reason for letting Turn Into travel on.
    editor.state().turn_into_meets_only_tables()
}

fn describe(table: &TableAtCaret) -> String {
    let covered = match &table.covered {
        Some(rect) => format!("{}x{}", rect.rows.len(), rect.columns.len()),
        None => "none".into(),
    };
    let widths = match &table.widths {
        Some(widths) => widths
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(","),
        None => "equal".into(),
    };
    format!(
        "row={}/{} column={}/{} covered={covered} header={} widths={widths}",
        table.cell.row + 1,
        table.rows,
        table.cell.column + 1,
        table.columns,
        if table.header { "on" } else { "off" },
    )
}
