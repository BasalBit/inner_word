//! Shared helpers: a focused editor wrapped in `EditorTools`, in an active
//! test window.

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use innerword_core::{Block, Cell, Document, Position, Selection, Table, TextRange};
use innerword_editor::{Editor, EditorConfig};
use innerword_editor_tools::{EditorTools, MenuRow, ToolKind};
use innerword_ui::theme::{self, ThemeMode};

pub fn setup(cx: &mut TestAppContext) {
    cx.update(|cx| {
        theme::init(ThemeMode::Light, cx);
        innerword_ui::init(cx);
        innerword_editor::init(cx);
        innerword_editor_tools::init(cx);
    });
}

pub fn open(
    document: Document,
    cx: &mut TestAppContext,
) -> (Entity<EditorTools>, Entity<Editor>, &mut VisualTestContext) {
    let (tools, cx) = cx.add_window_view(|window, cx| {
        let editor = cx.new(|cx| Editor::new(document, EditorConfig::full(), window, cx));
        editor.read(cx).focus(window);
        EditorTools::new(editor, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let editor = tools.read_with(cx, |tools, _| tools.editor().clone());
    (tools, editor, cx)
}

pub fn paragraphs(lines: &[&str]) -> Document {
    Document::from_blocks(lines.iter().map(|line| Block::paragraph(line)).collect())
}

pub fn select(editor: &Entity<Editor>, range: TextRange, cx: &mut VisualTestContext) {
    editor.update(cx, |editor, cx| {
        editor.edit(
            |state| state.set_selection(Selection::from_range(range)),
            cx,
        )
    });
    cx.run_until_parked();
}

pub fn caret(editor: &Entity<Editor>, block: usize, offset: usize, cx: &mut VisualTestContext) {
    editor.update(cx, |editor, cx| {
        editor.edit(|state| state.set_caret(Position::new(block, offset)), cx)
    });
    cx.run_until_parked();
}

pub fn text(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| editor.document().plain_text())
}

pub fn active(tools: &Entity<EditorTools>, cx: &mut VisualTestContext) -> Option<ToolKind> {
    tools.read_with(cx, |tools, _| tools.active_tool())
}

pub fn rows(tools: &Entity<EditorTools>, cx: &mut VisualTestContext) -> Vec<MenuRow> {
    tools.read_with(cx, |tools, cx| tools.menu_rows(cx))
}

/// Labels of the selectable rows of the open menu.
pub fn labels(tools: &Entity<EditorTools>, cx: &mut VisualTestContext) -> Vec<String> {
    rows(tools, cx)
        .into_iter()
        .filter(|row| !row.header)
        .map(|row| row.label)
        .collect()
}

pub fn selected(tools: &Entity<EditorTools>, cx: &mut VisualTestContext) -> Option<String> {
    tools.read_with(cx, |tools, cx| tools.selected_menu_label(cx))
}

pub fn row(tools: &Entity<EditorTools>, label: &str, cx: &mut VisualTestContext) -> MenuRow {
    rows(tools, cx)
        .into_iter()
        .find(|row| row.label == label)
        .unwrap_or_else(|| panic!("no row {label:?}"))
}

pub fn editor_focused(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> bool {
    let editor = editor.clone();
    cx.update(|window, cx| editor.read(cx).is_focused(window))
}

/// A root view that mounts what the app's root view mounts for menus: the
/// layer that draws the open `innerword_ui::ContextMenu`.
pub struct MenuHost {
    tools: Entity<EditorTools>,
}

impl gpui::Render for MenuHost {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement, Styled};
        gpui::div()
            .size_full()
            .child(self.tools.clone())
            .child(innerword_ui::ContextMenuLayer)
    }
}

/// Like [`open`], in a window that draws context menus.
pub fn open_with_menus(
    document: Document,
    cx: &mut TestAppContext,
) -> (Entity<EditorTools>, Entity<Editor>, &mut VisualTestContext) {
    let (host, cx) = cx.add_window_view(|window, cx| {
        let editor = cx.new(|cx| Editor::new(document, EditorConfig::full(), window, cx));
        editor.read(cx).focus(window);
        let tools = cx.new(|cx| EditorTools::new(editor, window, cx));
        MenuHost { tools }
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let tools = host.read_with(cx, |host, _| host.tools.clone());
    let editor = tools.read_with(cx, |tools, _| tools.editor().clone());
    (tools, editor, cx)
}

/// A table block of the given cells (a cell is a line of text; `\n` in it
/// is a line break inside the cell).
pub fn grid(rows: &[&[&str]], header: bool) -> Block {
    let columns = rows.first().map_or(1, |row| row.len());
    Block::table_with_cells(
        Table::new(columns, header),
        rows.iter()
            .map(|row| row.iter().map(|cell| Block::paragraph(cell)).collect())
            .collect(),
    )
}

/// The bytes of a cell of the table that is block `block` of the document.
pub fn cell_bytes(
    editor: &Entity<Editor>,
    block: usize,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) -> std::ops::Range<usize> {
    editor.read_with(cx, |editor, _| {
        editor.document().blocks()[block]
            .cell_range(Cell::new(row, column))
            .expect("the cell is there")
    })
}

/// The caret at the end of a cell's text.
pub fn caret_in_cell(
    editor: &Entity<Editor>,
    block: usize,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) {
    let end = cell_bytes(editor, block, row, column, cx).end;
    caret(editor, block, end, cx);
}
