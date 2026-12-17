//! Tables in the assembled app (`docs/tables-design.md`, stage 5): a table
//! comes in from the menu bar, the palette and the "/" menu; every command
//! of a table runs from the palette, the menu bar and the text's menu with
//! the pointer; outside a table a command says what it needs; the status
//! bar's item "Table" opens the table's menu and the counts count a
//! rectangle; a table with its widths survives a relaunch, goes out with
//! every export (the PDF against the PDF of Print, the header repeated on
//! each later page), is emptied by Select All and Delete, and reads as its
//! rows in the version history.
//!
//! What the editor does in a table (the caret, the keys, the selection,
//! layout and paper) is held by its own tests; the tools' menus by the
//! tools'; agents' tables by `innerword-agent`'s. Agents writing a table into
//! the open document are in `live.rs`, the assistant's answers in a table
//! in `assistant.rs`, the counts of the list of shortcuts in
//! `keybindings.rs`.

use std::{path::PathBuf, time::Duration};

use gpui::{
    Action, AppContext as _, Bounds, Modifiers, MouseButton, Pixels, Point, TestAppContext, point,
    px,
};
use innerword_app::{
    SaveState,
    automation::{Script, Step, TableStep, describe_state},
    commands,
    export::{ExportChoice, ExportDestination, ExportScope, FileFormat},
    menus, printing,
    settings::keys,
    version_history::{TABLE_CELL_SEPARATOR, VersionHistory, table_preview},
    workspace::{
        A_TABLE_IS_NOT_JUSTIFIED, A_TABLE_IS_NOT_TURNED_INTO, AUTOSAVE_DELAY, MenuKind,
        PUT_THE_CARET_IN_A_TABLE, PdfExporting, is_table_command,
    },
};
use innerword_core::{
    Alignment, Cell, DocumentSettings, PageSetup, Position, Selection, Typography, table::Table,
};
use innerword_editor::actions as editor;
use innerword_editor_tools::ToolKind;
use innerword_export::ExportFormat;
use innerword_library::{Clock, Library};
use innerword_print::PdfFile;
use innerword_ui::ContextMenu;

use super::*;

// ----- documents ------------------------------------------------------------------------------

/// A table of paragraphs, a header row on, equal columns.
fn table_of(rows: &[&[&str]]) -> Block {
    let columns = rows.first().map_or(1, |row| row.len());
    let grid = rows
        .iter()
        .map(|row| row.iter().map(|text| Block::paragraph(text)).collect())
        .collect();
    Block::table_with_cells(Table::new(columns, true), grid)
}

/// Item, Price, Notes: a header and two rows.
fn prices() -> Block {
    table_of(&[
        &["Item", "Price", "Notes"],
        &["Apples", "3", "Fresh"],
        &["Pears", "4", "Ripe"],
    ])
}

/// A heading, a paragraph, the table of prices (block 2), a paragraph.
fn priced() -> Document {
    Document::from_blocks(vec![
        Block::with_text(BlockKind::heading(1), "Prices"),
        Block::paragraph("Before the table."),
        prices(),
        Block::paragraph("After the table."),
    ])
}

/// A workspace over an in-memory library with `document` open and the
/// keyboard in its text.
fn open_with<'a>(
    document: &Document,
    library: &Entity<Library>,
    cx: &'a mut TestAppContext,
) -> (DocumentId, Entity<Workspace>, &'a mut VisualTestContext) {
    let id = add_document(library, None, document, cx);
    let (workspace, vcx) = open_workspace(library, cx);
    workspace.update_in(vcx, |w, window, cx| {
        assert!(w.open_document(id, true, window, cx));
    });
    vcx.run_until_parked();
    assert!(editor_focused(&workspace, vcx));
    (id, workspace, vcx)
}

fn open_priced(
    cx: &mut TestAppContext,
) -> (
    Entity<Library>,
    DocumentId,
    Entity<Workspace>,
    &mut VisualTestContext,
) {
    init(cx);
    let library = library(cx);
    let (id, workspace, vcx) = open_with(&priced(), &library, cx);
    (library, id, workspace, vcx)
}

// ----- what the editor holds ------------------------------------------------------------------

fn document(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Document {
    workspace.read_with(cx, |w, cx| w.editor().read(cx).document().clone())
}

fn kinds(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<&'static str> {
    document(workspace, cx)
        .blocks()
        .iter()
        .map(|block| block.kind().name())
        .collect()
}

/// The index of the first table of the open document.
fn table_index(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<usize> {
    document(workspace, cx)
        .blocks()
        .iter()
        .position(|block| block.is_table())
}

/// The text of cell (`row`, `column`) of the table of block `block`.
fn cell_text(
    workspace: &Entity<Workspace>,
    block: usize,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) -> String {
    let document = document(workspace, cx);
    let block = document.block(block).expect("the block is there");
    let range = block
        .cell_range(Cell::new(row, column))
        .unwrap_or_else(|| panic!("no cell {row}, {column}"));
    block.text()[range].to_string()
}

/// The position at the end of cell (`row`, `column`) of the table of block
/// `block`.
fn cell_end(
    workspace: &Entity<Workspace>,
    block: usize,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) -> Position {
    let document = document(workspace, cx);
    let range = document
        .block(block)
        .and_then(|block| block.cell_range(Cell::new(row, column)))
        .unwrap_or_else(|| panic!("no cell {row}, {column} in block {block}"));
    Position::new(block, range.end)
}

fn select(workspace: &Entity<Workspace>, selection: Selection, cx: &mut VisualTestContext) {
    let editor = workspace.read_with(cx, |w, _| w.editor().clone());
    editor.update(cx, |editor, cx| {
        editor.edit(|state| state.set_selection(selection), cx);
    });
    cx.run_until_parked();
}

fn caret_at(workspace: &Entity<Workspace>, at: Position, cx: &mut VisualTestContext) {
    select(workspace, Selection::caret(at), cx);
}

fn undo_depth(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    workspace.read_with(cx, |w, cx| w.editor().read(cx).state().undo_depth())
}

fn undo(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let editor = workspace.read_with(cx, |w, _| w.editor().clone());
    editor.update(cx, |editor, cx| editor.edit(|state| state.undo(), cx));
    cx.run_until_parked();
}

fn toasts(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |w, cx| {
        w.toast_layer()
            .read(cx)
            .toasts()
            .map(|toast| toast.message.to_string())
            .collect()
    })
}

fn clear_toasts(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let layer = workspace.read_with(cx, |w, _| w.toast_layer().clone());
    layer.update(cx, |layer, cx| layer.clear(cx));
    cx.run_until_parked();
}

fn state_line(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.update_in(cx, |workspace, window, cx| {
        describe_state(workspace, window, cx)
    })
}

// ----- the ways in ----------------------------------------------------------------------------

/// The action of the item `name` of the menu bar's menu `menu` (its
/// submenus searched too).
fn menu_bar_item(menu: &str, name: &str) -> Box<dyn Action> {
    let menu = menus::app_menus()
        .into_iter()
        .find(|candidate| candidate.name.as_ref() == menu)
        .unwrap_or_else(|| panic!("the menu bar has no menu {menu}"));
    menus::menu_actions(&[menu])
        .into_iter()
        .find(|(item, _)| item == name)
        .map(|(_, action)| action)
        .unwrap_or_else(|| panic!("the menu has no item {name}"))
}

fn choose_in_menu_bar(menu: &str, name: &str, cx: &mut VisualTestContext) {
    let action = menu_bar_item(menu, name);
    cx.update(|window, cx| window.dispatch_action(action, cx));
    cx.run_until_parked();
}

/// Runs the palette's command titled `title`, as choosing it there does.
fn run_in_palette(workspace: &Entity<Workspace>, title: &str, cx: &mut VisualTestContext) {
    let command = cx.update(|_, cx| {
        commands::all(cx)
            .into_iter()
            .find(|command| command.title.as_ref() == commands::sentence_case(title))
            .unwrap_or_else(|| panic!("no command {title:?} in the palette"))
    });
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.run_command(&command, window, cx)
    });
    cx.run_until_parked();
}

/// A point inside the character at `position` of the text.
fn in_text(
    workspace: &Entity<Workspace>,
    position: Position,
    cx: &mut VisualTestContext,
) -> Point<Pixels> {
    let bounds = workspace.read_with(cx, |w, cx| {
        w.editor()
            .read(cx)
            .position_bounds(position)
            .unwrap_or_else(|| panic!("{position:?} is not on screen"))
    });
    point(bounds.left() + px(1.), bounds.center().y)
}

fn right_click_at(at: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
}

fn bounds_of(selector: &'static str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

/// The labels of the open context menu ("-" for a separator).
fn menu(cx: &mut VisualTestContext) -> Option<Vec<String>> {
    cx.update(|window, cx| ContextMenu::current(window, cx).map(|menu| menu.read(cx).labels()))
}

/// The labels of the submenu `label` of the open menu.
fn submenu(label: &str, cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        let menu = ContextMenu::current(window, cx).expect("a menu is open");
        menu.read(cx)
            .items()
            .iter()
            .find(|item| item.title().as_ref() == label)
            .and_then(|item| item.submenu_items())
            .unwrap_or_else(|| panic!("{label:?} is no submenu"))
            .iter()
            .map(|item| {
                if item.is_separator() {
                    "-".to_string()
                } else {
                    item.title().to_string()
                }
            })
            .collect()
    })
}

/// Clicks the row `label` of the open menu, where the menu drew it.
fn click_item(label: &str, cx: &mut VisualTestContext) {
    let at = cx.update(|window, cx| {
        let menu = ContextMenu::current(window, cx).expect("a menu is open");
        let menu = menu.read(cx);
        let ix = menu
            .labels()
            .iter()
            .position(|item| item == label)
            .unwrap_or_else(|| panic!("no item {label:?} in {:?}", menu.labels()));
        menu.item_bounds(ix).expect("the menu was drawn").center()
    });
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

/// Opens the submenu `parent` of the open menu with a click on its row,
/// and clicks the row of its item `label`.
fn click_in_submenu(parent: &str, label: &str, cx: &mut VisualTestContext) {
    click_item(parent, cx);
    let ix = submenu(parent, cx)
        .iter()
        .position(|item| item == label)
        .unwrap_or_else(|| panic!("{parent} has no {label:?}"));
    let at = cx.update(|window, cx| {
        let menu = ContextMenu::current(window, cx).expect("the menu is still open");
        let menu = menu.read(cx);
        assert!(menu.open_submenu().is_some(), "{parent} opened");
        menu.submenu_item_bounds(ix)
            .expect("the submenu was drawn")
            .center()
    });
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

// ----- a table comes in -----------------------------------------------------------------------

/// Insert Table from the menu bar (Insert > Table), the palette and the
/// "/" menu: a table of three columns and three rows, a header row on, the
/// caret in its first cell; after a block of text it goes below that
/// block, in an empty paragraph it takes the paragraph's place.
#[gpui::test]
fn insert_table_from_the_menu_bar_the_palette_and_the_insert_menu(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let (_, workspace, cx) = open_with(&simple_document("Tables", "A line."), &library, cx);
    cx.simulate_keystrokes("cmd-down");

    // The menu bar: after the line, and a paragraph after the table (it
    // would otherwise be the last block).
    choose_in_menu_bar("Insert", "Table", cx);
    assert_eq!(
        kinds(&workspace, cx),
        ["heading", "paragraph", "table", "paragraph"]
    );
    let shape = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |w, cx| {
            w.editor().read(cx).table_at_caret().map(|table| {
                (
                    table.block,
                    table.cell,
                    table.rows,
                    table.columns,
                    table.header,
                )
            })
        })
    };
    assert_eq!(shape(cx), Some((2, Cell::new(0, 0), 3, 3, true)));
    assert!(editor_focused(&workspace, cx));

    // The palette, in the paragraph below: an empty paragraph becomes the
    // table.
    caret_at(&workspace, Position::new(3, 0), cx);
    run_in_palette(&workspace, "Insert Table", cx);
    assert_eq!(
        kinds(&workspace, cx),
        ["heading", "paragraph", "table", "table", "paragraph"]
    );
    assert_eq!(shape(cx), Some((3, Cell::new(0, 0), 3, 3, true)));

    // The "/" menu in the empty paragraph after them: its row "Table".
    caret_at(&workspace, Position::new(4, 0), cx);
    cx.simulate_input("/");
    assert_eq!(
        workspace.read_with(cx, |w, cx| w.tools().read(cx).active_tool()),
        Some(ToolKind::Insert)
    );
    cx.simulate_input("table");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        kinds(&workspace, cx),
        [
            "heading",
            "paragraph",
            "table",
            "table",
            "table",
            "paragraph"
        ]
    );
    assert_eq!(shape(cx), Some((4, Cell::new(0, 0), 3, 3, true)));
    // Typing goes into the first cell.
    cx.simulate_input("Name");
    assert_eq!(cell_text(&workspace, 4, 0, 0, cx), "Name");
    // Each insertion is one step of undo.
    undo(&workspace, cx);
    undo(&workspace, cx);
    assert_eq!(
        kinds(&workspace, cx),
        ["heading", "paragraph", "table", "table", "paragraph"]
    );
    document(&workspace, cx)
        .check_invariants()
        .expect("the document is whole");
}

/// Insert Table with the keyboard in the field a comment is written in
/// (an editor that takes no table): the command goes to the text, which
/// takes the keyboard and gets the table, as it does from the library.
#[gpui::test]
fn insert_table_from_the_comment_composer_goes_to_the_text(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let (_, workspace, cx) = open_with(&simple_document("Tables", "A line."), &library, cx);
    // A comment on the word "line".
    caret_at(&workspace, Position::new(1, 4), cx);
    cx.simulate_keystrokes("cmd-alt-m");
    cx.run_until_parked();
    assert!(workspace.read_with(cx, |w, cx| w.comments().read(cx).is_composing()));
    assert!(!editor_focused(&workspace, cx));

    choose_in_menu_bar("Insert", "Table", cx);
    assert_eq!(
        kinds(&workspace, cx),
        ["heading", "paragraph", "table", "paragraph"]
    );
    assert!(editor_focused(&workspace, cx));
    assert!(
        workspace
            .read_with(cx, |w, cx| w.editor().read(cx).table_at_caret())
            .is_some()
    );
}

/// What a command of a table did, as the test reads it after it ran.
#[derive(Clone, Debug, PartialEq)]
struct Shape {
    blocks: usize,
    table: Option<usize>,
    rows: usize,
    columns: usize,
    header: bool,
    widths: Option<Vec<u16>>,
    covered: Option<(usize, usize)>,
    caret_block: usize,
}

fn shape(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Shape {
    workspace.read_with(cx, |w, cx| {
        let editor = w.editor().read(cx);
        let document = editor.document();
        let table = document.blocks().iter().position(|block| block.is_table());
        let block = table.and_then(|index| document.block(index));
        let at = editor.table_at_caret();
        Shape {
            blocks: document.block_count(),
            table,
            rows: block.map_or(0, |block| block.row_count()),
            columns: block.map_or(0, |block| block.column_count()),
            header: block
                .and_then(|block| block.as_table())
                .is_some_and(|table| table.header()),
            widths: block
                .and_then(|block| block.as_table())
                .filter(|table| table.widths_set())
                .map(|table| table.widths().into_owned()),
            covered: at
                .and_then(|at| at.covered)
                .map(|rect| (rect.rows.len(), rect.columns.len())),
            caret_block: editor.selection().head.block,
        }
    })
}

/// The fifteen commands: how the palette, the menu bar and the text's menu
/// name each, and what each does to the table of prices with the caret in
/// its middle cell (row 1, column 1).
type Check = fn(&Shape, &Shape) -> bool;
const COMMANDS: [(&str, &str, Option<&str>, Check); 15] = [
    ("Insert Table", "Table", None, |before, after| {
        after.blocks == before.blocks + 1 && after.caret_block == 3
    }),
    (
        "Insert Row Above",
        "Insert Row Above",
        Some("Insert Row Above"),
        |before, after| after.rows == before.rows + 1,
    ),
    (
        "Insert Row Below",
        "Insert Row Below",
        Some("Insert Row Below"),
        |before, after| after.rows == before.rows + 1,
    ),
    (
        "Insert Column Left",
        "Insert Column Left",
        Some("Insert Column Left"),
        |before, after| after.columns == before.columns + 1,
    ),
    (
        "Insert Column Right",
        "Insert Column Right",
        Some("Insert Column Right"),
        |before, after| after.columns == before.columns + 1,
    ),
    (
        "Delete Row",
        "Delete Row",
        Some("Delete Row"),
        |before, after| after.rows + 1 == before.rows,
    ),
    (
        "Delete Column",
        "Delete Column",
        Some("Delete Column"),
        |before, after| after.columns + 1 == before.columns,
    ),
    (
        "Delete Table",
        "Delete Table",
        Some("Delete Table"),
        |_, after| after.table.is_none(),
    ),
    (
        "Header Row",
        "Header Row",
        Some("Header Row"),
        |before, after| after.header != before.header,
    ),
    (
        "Wider Column",
        "Wider Column",
        Some("Wider Column"),
        |_, after| {
            after
                .widths
                .as_ref()
                .is_some_and(|w| w[1] > w[0] && w[1] > w[2])
        },
    ),
    (
        "Narrower Column",
        "Narrower Column",
        Some("Narrower Column"),
        |_, after| {
            after
                .widths
                .as_ref()
                .is_some_and(|w| w[1] < w[0] && w[1] < w[2])
        },
    ),
    (
        "Equal Column Widths",
        "Equal Column Widths",
        Some("Equal Column Widths"),
        |before, after| before.widths.is_some() && after.widths.is_none(),
    ),
    (
        "Select Table",
        "Select Table",
        Some("Select Table"),
        |_, after| after.covered == Some((3, 3)),
    ),
    (
        "Paragraph Above Table",
        "Paragraph Above Table",
        Some("Paragraph Above Table"),
        |before, after| after.blocks == before.blocks + 1 && after.caret_block == 2,
    ),
    (
        "Paragraph Below Table",
        "Paragraph Below Table",
        Some("Paragraph Below Table"),
        |before, after| after.blocks == before.blocks + 1 && after.caret_block == 3,
    ),
];

/// Every command of a table runs from the palette, from the menu bar
/// (Format > Table, Insert > Table) and from the text's menu opened with a
/// right-click in a cell (its Table submenu, clicked with the pointer),
/// does the same from each, and is one step of undo.
#[gpui::test]
fn every_table_command_from_the_palette_the_menu_bar_and_the_context_menu(cx: &mut TestAppContext) {
    let (_library, _id, workspace, cx) = open_priced(cx);
    let original = document(&workspace, cx);
    let middle = |cx: &mut VisualTestContext| cell_end(&workspace, 2, 1, 1, cx);
    // Equal Column Widths needs widths that were set.
    let set_widths = |cx: &mut VisualTestContext| {
        let editor = workspace.read_with(cx, |w, _| w.editor().clone());
        editor.update(cx, |editor, cx| {
            editor.edit(
                |state| state.set_column_widths(2, Some(&[200, 300, 500])),
                cx,
            );
        });
        cx.run_until_parked();
    };

    for way in ["palette", "menu bar", "context menu"] {
        for (title, menu_label, context_label, check) in COMMANDS {
            if way == "context menu" && context_label.is_none() {
                continue;
            }
            let equal = title == "Equal Column Widths";
            if equal {
                set_widths(cx);
            }
            let at = middle(cx);
            caret_at(&workspace, at, cx);
            let before = shape(&workspace, cx);
            let depth = undo_depth(&workspace, cx);
            match way {
                "palette" => run_in_palette(&workspace, title, cx),
                "menu bar" => {
                    let menu = if title == "Insert Table" {
                        "Insert"
                    } else {
                        "Format"
                    };
                    choose_in_menu_bar(menu, menu_label, cx);
                }
                _ => {
                    // The pointer alone: a right-click in the cell puts the
                    // caret there and opens the text's menu.
                    let point = in_text(&workspace, Position::new(2, at.offset - 1), cx);
                    right_click_at(point, cx);
                    let labels = menu(cx).expect("a right-click in a cell opens the text's menu");
                    assert!(labels.contains(&"Table".to_string()), "{labels:?}");
                    assert!(!labels.contains(&"Turn Into".to_string()), "{labels:?}");
                    click_in_submenu("Table", context_label.unwrap(), cx);
                }
            }
            let after = shape(&workspace, cx);
            assert!(
                check(&before, &after),
                "{title} from the {way}: {before:?} -> {after:?}"
            );
            assert!(
                toasts(&workspace, cx).is_empty(),
                "{title}: {:?}",
                toasts(&workspace, cx)
            );
            if title == "Select Table" {
                assert_eq!(undo_depth(&workspace, cx), depth, "a selection is no edit");
            } else {
                assert_eq!(
                    undo_depth(&workspace, cx),
                    depth + 1,
                    "{title} from the {way} is one step"
                );
                undo(&workspace, cx);
            }
            if equal {
                undo(&workspace, cx);
            }
            assert_eq!(
                document(&workspace, cx).plain_text(),
                original.plain_text(),
                "{title} from the {way} is undone"
            );
            assert_eq!(shape(&workspace, cx).columns, 3);
        }
    }
    // The text's menu also aligns the caret's column: "Align Column".
    let at = middle(cx);
    let point = in_text(&workspace, Position::new(2, at.offset - 1), cx);
    right_click_at(point, cx);
    let table = submenu("Table", cx);
    for wanted in ["Align Column", "Left", "Centre", "Right"] {
        assert!(table.contains(&wanted.to_string()), "{table:?}");
    }
    click_in_submenu("Table", "Right", cx);
    let align = workspace.read_with(cx, |w, cx| {
        w.editor()
            .read(cx)
            .table_at_caret()
            .map(|table| table.align)
    });
    assert_eq!(align, Some(innerword_core::Alignment::Right));
}

/// Outside a table the fourteen commands that need one change nothing and
/// say so, from the palette and the menu bar, and also while the keyboard
/// is in the library; Turn Into with the caret in a table says that a
/// table is not turned into another kind of block. A table's limits say
/// theirs.
#[gpui::test]
fn a_table_command_outside_a_table_says_what_it_needs(cx: &mut TestAppContext) {
    let (_library, _id, workspace, cx) = open_priced(cx);
    let before = document(&workspace, cx);
    caret_at(&workspace, Position::new(1, 3), cx);
    let needs_a_table: Vec<&str> = COMMANDS
        .iter()
        .map(|(title, ..)| *title)
        .filter(|title| *title != "Insert Table")
        .collect();
    assert_eq!(needs_a_table.len(), 14);
    for title in &needs_a_table {
        run_in_palette(&workspace, title, cx);
        assert_eq!(
            toasts(&workspace, cx),
            [PUT_THE_CARET_IN_A_TABLE],
            "{title} from the palette"
        );
        clear_toasts(&workspace, cx);
        choose_in_menu_bar("Format", title, cx);
        assert_eq!(
            toasts(&workspace, cx),
            [PUT_THE_CARET_IN_A_TABLE],
            "{title} from the menu bar"
        );
        clear_toasts(&workspace, cx);
        assert!(is_table_command(menu_bar_item("Format", title).as_ref()));
    }
    assert_eq!(document(&workspace, cx).plain_text(), before.plain_text());
    assert_eq!(
        kinds(&workspace, cx),
        ["heading", "paragraph", "table", "paragraph"]
    );
    assert!(!is_table_command(&editor::InsertTable));

    // With the keyboard in the library the command goes to the text, which
    // then says what it needs, and takes the keyboard.
    cx.simulate_keystrokes("cmd-0");
    cx.run_until_parked();
    assert!(!editor_focused(&workspace, cx));
    choose_in_menu_bar("Format", "Delete Row", cx);
    assert_eq!(toasts(&workspace, cx), [PUT_THE_CARET_IN_A_TABLE]);
    assert!(editor_focused(&workspace, cx));
    clear_toasts(&workspace, cx);
    // The same command with the caret in a table, from the library: done.
    let at = cell_end(&workspace, 2, 2, 0, cx);
    caret_at(&workspace, at, cx);
    cx.simulate_keystrokes("cmd-0");
    cx.run_until_parked();
    choose_in_menu_bar("Format", "Delete Row", cx);
    assert!(toasts(&workspace, cx).is_empty());
    assert_eq!(shape(&workspace, cx).rows, 2);
    undo(&workspace, cx);

    // Turn Into in a table: nothing changes, and why.
    let at = cell_end(&workspace, 2, 1, 0, cx);
    caret_at(&workspace, at, cx);
    for (menu, item) in [
        ("Format", "Heading 1"),
        ("Format", "Bullet List"),
        ("Format", "Code Block"),
    ] {
        choose_in_menu_bar(menu, item, cx);
        assert_eq!(
            toasts(&workspace, cx),
            [A_TABLE_IS_NOT_TURNED_INTO],
            "{item}"
        );
        clear_toasts(&workspace, cx);
    }
    cx.simulate_keystrokes("cmd-alt-1");
    cx.run_until_parked();
    assert_eq!(toasts(&workspace, cx), [A_TABLE_IS_NOT_TURNED_INTO]);
    clear_toasts(&workspace, cx);
    // From a cell to the start of the paragraph below (shift-down from the
    // last row), which the command does not touch: the same sentence.
    select(&workspace, Selection::new(at, Position::new(3, 0)), cx);
    choose_in_menu_bar("Format", "Heading 1", cx);
    assert_eq!(toasts(&workspace, cx), [A_TABLE_IS_NOT_TURNED_INTO]);
    clear_toasts(&workspace, cx);
    caret_at(&workspace, at, cx);
    assert_eq!(
        kinds(&workspace, cx),
        ["heading", "paragraph", "table", "paragraph"]
    );
    // Outside a table Turn Into does what it always did, and says nothing.
    caret_at(&workspace, Position::new(1, 0), cx);
    choose_in_menu_bar("Format", "Heading 2", cx);
    assert!(toasts(&workspace, cx).is_empty());
    assert_eq!(
        kinds(&workspace, cx),
        ["heading", "heading", "table", "paragraph"]
    );
    undo(&workspace, cx);

    // A limit says its sentence: the narrowest column cannot be narrower.
    let at = cell_end(&workspace, 2, 0, 0, cx);
    caret_at(&workspace, at, cx);
    for _ in 0..40 {
        choose_in_menu_bar("Format", "Narrower Column", cx);
        if !toasts(&workspace, cx).is_empty() {
            break;
        }
    }
    assert_eq!(
        toasts(&workspace, cx),
        [innerword_editor::TableNotice::CannotNarrow.sentence()]
    );
}

// ----- the status bar -------------------------------------------------------------------------

/// While the caret is in a table the status bar has an item "Table, row 2
/// of 3"; a click or a right-click on it opens the table's menu, whose
/// items are the commands; out of the table the item goes.
#[gpui::test]
fn the_status_bar_item_opens_the_table_menu(cx: &mut TestAppContext) {
    let (_library, _id, workspace, cx) = open_priced(cx);
    caret_at(&workspace, Position::new(1, 0), cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(
        workspace.read_with(cx, |w, cx| w.table_status_label(cx)),
        None
    );
    assert!(
        cx.debug_bounds(MenuKind::Table.selector()).is_none(),
        "{}",
        state_line(&workspace, cx)
    );
    assert!(
        workspace
            .update(cx, |w, cx| w.menu_items(MenuKind::Table, cx))
            .is_empty()
    );

    let at = cell_end(&workspace, 2, 1, 2, cx);
    caret_at(&workspace, at, cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let item = bounds_of(MenuKind::Table.selector(), cx);
    let shown = workspace.read_with(cx, |w, cx| w.table_status_label(cx));
    assert_eq!(shown.as_deref(), Some("Table, row 2 of 3"));

    // A plain click.
    cx.simulate_mouse_move(item.center(), None, Modifiers::default());
    cx.simulate_click(item.center(), Modifiers::default());
    cx.run_until_parked();
    let labels = menu(cx).expect("a click opens the table's menu");
    assert_eq!(
        labels,
        [
            "Insert Row Above",
            "Insert Row Below",
            "Insert Column Left",
            "Insert Column Right",
            "-",
            "Delete Row",
            "Delete Column",
            "Delete Table",
            "-",
            "Header Row",
            "Align Column",
            "Left",
            "Centre",
            "Right",
            "-",
            "Wider Column",
            "Narrower Column",
            "Equal Column Widths",
            "-",
            "Select Table",
            "Paragraph Above Table",
            "Paragraph Below Table"
        ]
    );
    // Header Row is checked while it is on, and so are the column's
    // alignment and the equal widths.
    let checked = |label: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let menu = ContextMenu::current(window, cx).expect("a menu is open");
            menu.read(cx)
                .items()
                .iter()
                .find(|item| item.title().as_ref() == label)
                .and_then(|item| item.is_checked())
        })
    };
    assert_eq!(checked("Header Row", cx), Some(true));
    assert_eq!(checked("Left", cx), Some(true));
    assert_eq!(checked("Right", cx), Some(false));
    assert_eq!(checked("Equal Column Widths", cx), Some(true));
    click_item("Insert Row Below", cx);
    assert_eq!(shape(&workspace, cx).rows, 4);
    assert!(
        editor_focused(&workspace, cx),
        "the keyboard stays in the text"
    );

    // A right-click opens the same menu where the pointer is.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let item = bounds_of(MenuKind::Table.selector(), cx);
    right_click_at(item.center(), cx);
    assert_eq!(menu(cx).map(|labels| labels.len()), Some(22));
    click_item("Header Row", cx);
    assert!(!shape(&workspace, cx).header);

    // A scripted run opens it by name.
    assert_eq!(MenuKind::parse("table"), Some(MenuKind::Table));
    assert!(workspace.update_in(cx, |w, window, cx| w.open_menu(
        MenuKind::Table,
        None,
        window,
        cx
    )));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // Out of the table the item goes.
    caret_at(&workspace, Position::new(3, 0), cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(
        workspace.read_with(cx, |w, cx| w.table_status_label(cx)),
        None,
        "{:?}",
        kinds(&workspace, cx)
    );
    // (GPUI's frames never forget a debug selector once drawn, so the
    // item's absence is read from what the status bar is built from.)
    assert!(state_line(&workspace, cx).contains(" table=[none] "));
    assert!(
        workspace
            .update(cx, |w, cx| w.menu_items(MenuKind::Table, cx))
            .is_empty()
    );
}

/// A rectangle of cells is counted as the cells it covers, never the cells
/// between its ends that it leaves out; the item says how many cells.
#[gpui::test]
fn the_status_bar_counts_a_rectangle(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let document = Document::from_blocks(vec![
        Block::with_text(BlockKind::heading(1), "Counts"),
        table_of(&[
            &["one two", "three", "four five six"],
            &["seven", "eight nine", "ten"],
        ]),
        Block::paragraph(""),
    ]);
    let (_, workspace, cx) = open_with(&document, &library, cx);
    // From the start of (0, 0) to the end of (1, 1): four cells, six words
    // ("four five six" and "ten" are outside the rectangle).
    let anchor = Position::new(1, 0);
    let head = cell_end(&workspace, 1, 1, 1, cx);
    select(&workspace, Selection::new(anchor, head), cx);
    let status = workspace.update(cx, |w, cx| w.status_line(cx));
    assert_eq!(status.words, "6 of 11 words", "{status:?}");
    assert!(
        status.characters.ends_with(" characters selected"),
        "{status:?}"
    );
    let shown = workspace.read_with(cx, |w, cx| w.table_status_label(cx));
    assert_eq!(shown.as_deref(), Some("Table, 2 \u{00D7} 2 cells"));
    assert!(
        state_line(&workspace, cx)
            .contains("table=[row=2/2 column=2/3 covered=2x2 header=on widths=equal]")
    );
}

// ----- kept, exported, emptied, versions ------------------------------------------------------

/// A library file in a temporary directory, opened by one launch after
/// another.
fn launch<'a>(
    path: &std::path::Path,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Library>,
    Entity<Workspace>,
    &'a mut VisualTestContext,
) {
    let library = cx.new(|_| Library::open(path).expect("the library opens"));
    library.update(cx, |library, cx| {
        library
            .set_setting(keys::WELCOME_CREATED, &true, cx)
            .unwrap();
    });
    let (workspace, vcx) = open_workspace(&library, cx);
    (library, workspace, vcx)
}

/// A table with its cells, its header, its alignment and the widths the
/// writer set is the same table after a quit and a relaunch.
#[gpui::test]
fn a_document_with_a_table_survives_a_relaunch(cx: &mut TestAppContext) {
    init(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let id = {
        let (library, workspace, vcx) = launch(&path, cx);
        let id = add_document(&library, None, &priced(), vcx);
        workspace.update_in(vcx, |w, window, cx| {
            assert!(w.open_document(id, true, window, cx));
        });
        vcx.run_until_parked();
        // The writer types in a cell, sets the widths as a drag does, and
        // aligns the last column right.
        let at = cell_end(&workspace, 2, 2, 2, vcx);
        caret_at(&workspace, at, vcx);
        vcx.simulate_input(" and sweet");
        workspace.update(vcx, |w, cx| {
            w.table_step(&TableStep::Widths(Some(vec![250, 250, 500])), cx)
                .expect("the widths are set")
        });
        vcx.simulate_keystrokes("cmd-shift-r");
        vcx.run_until_parked();
        vcx.executor().advance_clock(AUTOSAVE_DELAY * 2);
        vcx.run_until_parked();
        workspace.update(vcx, |w, cx| assert!(w.flush(cx), "the last save works"));
        assert_eq!(
            workspace.read_with(vcx, |w, _| w.save_state()),
            Some(SaveState::Saved)
        );
        vcx.update(|window, _| window.remove_window());
        vcx.run_until_parked();
        id
    };

    let (_library, workspace, vcx) = launch(&path, cx);
    if workspace.read_with(vcx, |w, _| w.open_document_id()) != Some(id) {
        workspace.update_in(vcx, |w, window, cx| {
            assert!(w.open_document(id, true, window, cx));
        });
        vcx.run_until_parked();
    }
    let reopened = document(&workspace, vcx);
    let table = reopened.block(2).expect("the table is there");
    assert!(table.is_table());
    assert_eq!((table.row_count(), table.column_count()), (3, 3));
    assert_eq!(cell_text(&workspace, 2, 2, 2, vcx), "Ripe and sweet");
    assert_eq!(cell_text(&workspace, 2, 0, 1, vcx), "Price");
    let kept = table.as_table().unwrap();
    assert!(kept.header());
    assert!(kept.widths_set());
    assert_eq!(kept.widths().as_ref(), [250, 250, 500]);
    assert_eq!(kept.align(2), innerword_core::Alignment::Right);
    assert_eq!(kept.align(0), innerword_core::Alignment::Left);
}

/// `rows` rows of two cells under a header "Name", "Amount".
fn long_table(rows: usize) -> Block {
    let body: Vec<[String; 2]> = (1..=rows)
        .map(|row| [format!("Row {row}"), format!("Value {row}")])
        .collect();
    let mut grid: Vec<Vec<Block>> =
        vec![vec![Block::paragraph("Name"), Block::paragraph("Amount")]];
    grid.extend(
        body.iter()
            .map(|[a, b]| vec![Block::paragraph(a), Block::paragraph(b)]),
    );
    Block::table_with_cells(Table::new(2, true).with_widths(Some(&[300, 700])), grid)
}

fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn exporting(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<PdfExporting> {
    workspace.read_with(cx, |w, _| w.pdf_exporting())
}

/// Exports the open document as `format` into `path`, through the save
/// panel of the test platform.
fn export_to(
    workspace: &Entity<Workspace>,
    format: FileFormat,
    path: PathBuf,
    cx: &mut VisualTestContext,
) {
    workspace.update_in(cx, |w, window, cx| {
        w.export(
            ExportChoice::new(ExportScope::Document, format, ExportDestination::File),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "the save panel is asked");
    cx.simulate_new_path_selection(move |_| Some(path));
    for _ in 0..20_000 {
        cx.run_until_parked();
        if exporting(workspace, cx).is_none() {
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(1));
    }
    panic!("the export never ended");
}

/// The Markdown, DOCX, plain-text and PDF exports of a document with a
/// table: a GitHub table, a Word table with its widths and its repeated
/// header row, tab-separated rows, and the PDF "Print…" makes, with the
/// header drawn again at the top of every later page the table runs onto.
/// No separator of the block's text reaches any of them.
#[gpui::test]
fn the_exports_of_a_document_with_a_table(cx: &mut TestAppContext) {
    init(cx);
    cx.update(printing::record);
    let library = library(cx);
    let document = Document::from_blocks(vec![
        Block::with_text(BlockKind::heading(1), "Ledger"),
        Block::paragraph("Before the table."),
        long_table(120),
        Block::paragraph("After the table."),
    ])
    .with_settings(DocumentSettings {
        page_view: true,
        page: PageSetup::default(),
        typography: Typography {
            body_font: "Courier New".to_string(),
            ..Typography::default()
        },
        ..DocumentSettings::default()
    });
    let (_, workspace, cx) = open_with(&document, &library, cx);
    let out = tempfile::tempdir().unwrap();
    let no_separator = |text: &str, what: &str| {
        assert!(
            !text.contains('\u{1e}') && !text.contains('\u{1f}'),
            "a separator in the {what}"
        );
    };

    // Markdown: a GitHub table.
    export_to(
        &workspace,
        ExportFormat::Markdown.into(),
        out.path().join("ledger.md"),
        cx,
    );
    let markdown = std::fs::read_to_string(out.path().join("ledger.md")).unwrap();
    no_separator(&markdown, "Markdown");
    assert!(markdown.contains("| Name"), "{markdown}");
    assert!(markdown.contains("| Row 120"), "{markdown}");
    assert!(markdown.contains("| ---"), "{markdown}");

    // Plain text: tab-separated rows.
    export_to(
        &workspace,
        ExportFormat::PlainText.into(),
        out.path().join("ledger.txt"),
        cx,
    );
    let text = std::fs::read_to_string(out.path().join("ledger.txt")).unwrap();
    no_separator(&text, "plain text");
    assert!(text.contains("Name\tAmount\nRow 1\tValue 1\n"), "{text}");

    // DOCX: a Word table, its columns at 30 % and 70 % of the column of
    // text, its header row repeated on every page.
    export_to(
        &workspace,
        ExportFormat::Docx.into(),
        out.path().join("ledger.docx"),
        cx,
    );
    let unzipped = std::process::Command::new("/usr/bin/unzip")
        .arg("-p")
        .arg(out.path().join("ledger.docx"))
        .arg("word/document.xml")
        .output()
        .expect("unzip runs");
    let xml = String::from_utf8(unzipped.stdout).unwrap();
    no_separator(&xml, "DOCX");
    assert!(xml.contains("<w:tbl>"), "a Word table");
    assert!(xml.contains("<w:tblHeader/>"), "its header row repeats");
    let columns: Vec<f64> = xml
        .split("<w:gridCol w:w=\"")
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap().parse().unwrap())
        .collect();
    assert_eq!(columns.len(), 2, "{columns:?}");
    let share = columns[0] / (columns[0] + columns[1]);
    assert!((share - 0.3).abs() < 0.01, "{columns:?}");

    // The PDF: the paper of Print, page for page and pixel for pixel.
    export_to(
        &workspace,
        FileFormat::Pdf,
        out.path().join("ledger.pdf"),
        cx,
    );
    let exported = std::fs::read(out.path().join("ledger.pdf")).unwrap();
    let printed = workspace
        .update_in(cx, |w, window, cx| w.print_job(window, cx))
        .expect("a document is open");
    assert_eq!(printed.pdf.report.rows_off, 0, "{:?}", printed.pdf.report);
    let exported = PdfFile::open(&exported).expect("the export is a PDF");
    let paper = PdfFile::open(printed.pdf.bytes()).expect("the print is a PDF");
    assert!(paper.page_count() >= 3, "the table runs over several pages");
    assert_eq!(exported.page_count(), paper.page_count());
    for page in 0..paper.page_count() {
        assert_eq!(exported.page_size(page), paper.page_size(page));
        assert_eq!(
            exported.page_text(page),
            paper.page_text(page),
            "page {page}"
        );
        assert!(
            exported.page_pixels(page, 1.).unwrap() == paper.page_pixels(page, 1.).unwrap(),
            "the pixels of page {page}"
        );
    }
    // The header at the top of every page the table runs onto: once where
    // the table starts, and again on each later page that holds its rows.
    let texts: Vec<String> = (0..paper.page_count())
        .map(|page| squeezed(&paper.page_text(page)))
        .collect();
    let last = texts
        .iter()
        .position(|text| text.contains("Row120"))
        .expect("the last row is printed");
    assert!(last >= 2, "{texts:?}");
    // (PDFKit reads a page column by column: "Name", the first column's
    // rows, "Amount", the second's.)
    let first = texts
        .iter()
        .position(|text| text.contains("Row1"))
        .expect("the first row is printed");
    for (page, text) in texts.iter().enumerate().take(last + 1).skip(first) {
        for header in ["Name", "Amount"] {
            assert_eq!(
                text.matches(header).count(),
                1,
                "page {page} has the header cell {header} once: {text}"
            );
        }
        let header = text.find("Name").unwrap();
        let first_row = text.find("Row").unwrap();
        assert!(
            header < first_row,
            "page {page} starts with the header: {text}"
        );
        no_separator(text, "PDF");
    }
}

/// Select All and Delete empty a document that begins with a table (and
/// ends after it): nothing of the table is left, one step of undo brings
/// it back.
#[gpui::test]
fn select_all_and_delete_in_the_app_empties_a_document_that_begins_with_a_table(
    cx: &mut TestAppContext,
) {
    init(cx);
    let library = library(cx);
    let document = Document::from_blocks(vec![prices(), Block::paragraph("After the table.")]);
    let (_, workspace, cx) = open_with(&document, &library, cx);
    caret_at(&workspace, Position::new(1, 3), cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_keystrokes("backspace");
    cx.run_until_parked();
    assert_eq!(kinds(&workspace, cx), ["paragraph"]);
    assert_eq!(editor_text(&workspace, cx), "");
    assert_eq!(table_index(&workspace, cx), None);
    // The same from the menu bar's Edit menu and the Delete key, after an
    // undo brought it back.
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert_eq!(kinds(&workspace, cx), ["table", "paragraph"]);
    assert_eq!(cell_text(&workspace, 0, 1, 0, cx), "Apples");
    choose_in_menu_bar("Edit", "Select All", cx);
    cx.simulate_keystrokes("delete");
    cx.run_until_parked();
    assert_eq!(kinds(&workspace, cx), ["paragraph"]);
    assert_eq!(editor_text(&workspace, cx), "");
}

/// The version history shows a table as its rows, one line each, the
/// cells separated by " | ", never a separator of the block's text.
#[gpui::test]
fn the_version_history_shows_a_table_as_its_rows(cx: &mut TestAppContext) {
    init(cx);
    let clock = Clock::manual(1_800_000_000_000);
    let library = cx.new(|_| Library::in_memory_with_clock(clock.clone()).unwrap());
    library.update(cx, |library, cx| {
        library
            .set_setting(keys::WELCOME_CREATED, &true, cx)
            .unwrap();
    });
    let mut first = priced();
    // A line break in a cell reads as a space.
    first = Document::from_blocks({
        let mut blocks = first.blocks().to_vec();
        blocks[2] = table_of(&[
            &["Item", "Price", "Notes"],
            &["Apples", "3", "Fresh\nfrom the hill"],
            &["Pears", "4", "Ripe"],
        ]);
        blocks
    });
    let id = add_document(&library, None, &first, cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    workspace.update_in(vcx, |w, window, cx| {
        assert!(w.open_document(id, true, window, cx));
    });
    vcx.run_until_parked();
    type_text(&workspace, "Draft. ", vcx);
    vcx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    vcx.run_until_parked();
    clock.advance_ms(20 * 60_000);
    type_text(&workspace, "Later. ", vcx);
    vcx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    vcx.run_until_parked();

    vcx.simulate_keystrokes("cmd-shift-p");
    vcx.simulate_input("version history");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    let view = workspace
        .read_with(vcx, |w, cx| {
            w.modal_layer().read(cx).active::<VersionHistory>()
        })
        .expect("the version history is open");
    let preview = view.read_with(vcx, |view, _| view.preview_text());
    assert!(
        preview
            .contains("Item | Price | Notes\nApples | 3 | Fresh from the hill\nPears | 4 | Ripe"),
        "{preview:?}"
    );
    assert!(!preview.contains('\u{1e}') && !preview.contains('\u{1f}'));
    assert_eq!(TABLE_CELL_SEPARATOR, " | ");
    assert_eq!(
        table_preview(&prices()),
        "Item | Price | Notes\nApples | 3 | Fresh\nPears | 4 | Ripe"
    );
}

// ----- scripted runs --------------------------------------------------------------------------

/// The scripted steps of tables parse, and the state line says where the
/// caret is in a table.
#[gpui::test]
fn the_table_steps_of_a_script_and_the_state_line(cx: &mut TestAppContext) {
    let script = Script::parse(
        "table:1000x5; table:cell:2,3; table:widths:300,700; table:widths:equal; menu:table",
    )
    .expect("the steps parse");
    assert_eq!(
        script.steps,
        [
            Step::Table(TableStep::Insert {
                rows: 1000,
                columns: 5
            }),
            Step::Table(TableStep::Cell(2, 3)),
            Step::Table(TableStep::Widths(Some(vec![300, 700]))),
            Step::Table(TableStep::Widths(None)),
            Step::Menu(MenuKind::Table),
        ]
    );
    assert!(Script::parse("table:0x5").is_err());
    assert!(Script::parse("table:cell:0,1").is_err());
    assert!(Script::parse("table:widths:a,b").is_err());

    init(cx);
    let library = library(cx);
    let (_, workspace, cx) = open_with(&simple_document("Steps", "A line."), &library, cx);
    assert!(state_line(&workspace, cx).contains(" table=[none] "));
    cx.simulate_keystrokes("cmd-down");
    let said = workspace
        .update(cx, |w, cx| {
            w.table_step(
                &TableStep::Insert {
                    rows: 40,
                    columns: 3,
                },
                cx,
            )
        })
        .expect("the table is inserted");
    assert!(said.starts_with("inserted 40x3 at block 2 in "), "{said}");
    assert!(said.ends_with("caret in row 21, column 2"), "{said}");
    assert_eq!(cell_text(&workspace, 2, 0, 1, cx), "Column 2");
    assert_eq!(cell_text(&workspace, 2, 20, 1, cx), "Row 20, column 2");
    assert!(
        state_line(&workspace, cx)
            .contains(" table=[row=21/40 column=2/3 covered=none header=on widths=equal] ")
    );
    // One undo step took it in.
    undo(&workspace, cx);
    assert_eq!(table_index(&workspace, cx), None);
    let editor = workspace.read_with(cx, |w, _| w.editor().clone());
    editor.update(cx, |editor, cx| editor.edit(|state| state.redo(), cx));
    cx.run_until_parked();
    let at = cell_end(&workspace, 2, 20, 1, cx);
    caret_at(&workspace, at, cx);

    let moved = workspace.update(cx, |w, cx| w.table_step(&TableStep::Cell(2, 3), cx));
    assert_eq!(moved.as_deref(), Ok("caret in row 2, column 3 of block 2"));
    let depth = undo_depth(&workspace, cx);
    let set = workspace
        .update(cx, |w, cx| {
            w.table_step(&TableStep::Widths(Some(vec![200, 300, 500])), cx)
        })
        .unwrap();
    assert!(set.contains("widths=200,300,500"), "{set}");
    assert_eq!(
        undo_depth(&workspace, cx),
        depth + 1,
        "one undo step, as a drag"
    );
    assert!(
        workspace
            .update(cx, |w, cx| w
                .table_step(&TableStep::Widths(Some(vec![500, 500])), cx))
            .is_err(),
        "one width per column"
    );
    assert!(
        workspace
            .update(cx, |w, cx| w
                .table_step(&TableStep::Widths(Some(vec![500, 500, 500])), cx))
            .is_err(),
        "they add up to 1000"
    );
    let equal = workspace
        .update(cx, |w, cx| w.table_step(&TableStep::Widths(None), cx))
        .unwrap();
    assert!(equal.contains("widths=equal"), "{equal}");
}

// ----- review R2: Align Column from elsewhere, its marks, Justify -------------------------------

/// The alignment of each column of the table at block `block`.
fn column_aligns(
    workspace: &Entity<Workspace>,
    block: usize,
    cx: &mut VisualTestContext,
) -> Vec<Alignment> {
    document(workspace, cx)
        .block(block)
        .and_then(|block| block.as_table())
        .map(|table| table.aligns().to_vec())
        .expect("a table")
}

/// The check mark of the row `label` of the status bar's table menu.
fn table_menu_check(
    workspace: &Entity<Workspace>,
    label: &str,
    cx: &mut VisualTestContext,
) -> Option<bool> {
    workspace
        .update(cx, |w, cx| w.menu_items(MenuKind::Table, cx))
        .iter()
        .find(|item| item.title().as_ref() == label)
        .unwrap_or_else(|| panic!("no row {label:?}"))
        .is_checked()
}

/// Align Left, Centre and Right with the keyboard in the find bar or in
/// the field a comment is written in act on the caret's table, as the
/// other items of the table's menu do (the keyboard moves to the text);
/// outside a table they do what they did.
#[gpui::test]
fn align_column_chosen_with_the_keyboard_elsewhere_acts_on_the_table(cx: &mut TestAppContext) {
    let (_library, _id, workspace, cx) = open_priced(cx);
    let at = cell_end(&workspace, 2, 1, 1, cx);
    caret_at(&workspace, at, cx);

    // The find bar has the keyboard: Format > Align > Right.
    cx.simulate_keystrokes("cmd-f");
    cx.run_until_parked();
    assert!(!editor_focused(&workspace, cx));
    choose_in_menu_bar("Format", "Right", cx);
    assert_eq!(
        column_aligns(&workspace, 2, cx),
        [Alignment::Left, Alignment::Right, Alignment::Left]
    );
    assert!(toasts(&workspace, cx).is_empty());
    assert!(
        editor_focused(&workspace, cx),
        "the keyboard moves to the text"
    );

    // The status bar's menu, with the keyboard in the find bar again.
    cx.simulate_keystrokes("cmd-f");
    cx.run_until_parked();
    assert!(!editor_focused(&workspace, cx));
    assert!(workspace.update_in(cx, |w, window, cx| w.open_menu(
        MenuKind::Table,
        None,
        window,
        cx
    )));
    click_item("Centre", cx);
    assert_eq!(
        column_aligns(&workspace, 2, cx),
        [Alignment::Left, Alignment::Center, Alignment::Left]
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // The field a comment is written in: a comment on the word at the caret.
    let at = cell_end(&workspace, 2, 2, 2, cx);
    caret_at(&workspace, at, cx);
    cx.simulate_keystrokes("cmd-alt-m");
    cx.run_until_parked();
    assert!(workspace.read_with(cx, |w, cx| w.comments().read(cx).is_composing()));
    assert!(!editor_focused(&workspace, cx));
    choose_in_menu_bar("Format", "Left", cx);
    assert!(toasts(&workspace, cx).is_empty());
    choose_in_menu_bar("Format", "Right", cx);
    assert_eq!(
        column_aligns(&workspace, 2, cx),
        [Alignment::Left, Alignment::Center, Alignment::Right]
    );
    assert!(editor_focused(&workspace, cx));

    // Outside a table, with the keyboard in the find bar: as before,
    // nothing changes and nothing is said.
    caret_at(&workspace, Position::new(1, 3), cx);
    cx.simulate_keystrokes("cmd-f");
    cx.run_until_parked();
    assert!(!editor_focused(&workspace, cx));
    let before = document(&workspace, cx);
    choose_in_menu_bar("Format", "Right", cx);
    assert_eq!(
        document(&workspace, cx).blocks()[1].alignment(),
        before.blocks()[1].alignment()
    );
    assert!(toasts(&workspace, cx).is_empty());
}

/// The status bar's menu checks an alignment only when every column the
/// selection covers has it, as the text's menu does; Equal Column Widths
/// is checked while no widths are set.
#[gpui::test]
fn the_status_bar_menu_checks_an_alignment_only_when_the_covered_columns_agree(
    cx: &mut TestAppContext,
) {
    init(cx);
    let library = library(cx);
    let table = Block::table_with_cells(
        Table::new(3, true)
            .with_align(1, Alignment::Center)
            .with_align(2, Alignment::Right),
        vec![
            vec![
                Block::paragraph("A"),
                Block::paragraph("B"),
                Block::paragraph("C"),
            ],
            vec![
                Block::paragraph("a"),
                Block::paragraph("b"),
                Block::paragraph("c"),
            ],
        ],
    );
    let document = Document::from_blocks(vec![Block::paragraph("Before."), table]);
    let (_, workspace, cx) = open_with(&document, &library, cx);

    // A caret: the caret column's alignment.
    let at = cell_end(&workspace, 1, 0, 1, cx);
    caret_at(&workspace, at, cx);
    assert_eq!(table_menu_check(&workspace, "Left", cx), Some(false));
    assert_eq!(table_menu_check(&workspace, "Centre", cx), Some(true));
    assert_eq!(table_menu_check(&workspace, "Right", cx), Some(false));

    // A rectangle over columns that differ: nothing is checked.
    let anchor = cell_end(&workspace, 1, 0, 0, cx);
    let head = cell_end(&workspace, 1, 1, 2, cx);
    select(&workspace, Selection::new(anchor, head), cx);
    for label in ["Left", "Centre", "Right"] {
        assert_eq!(
            table_menu_check(&workspace, label, cx),
            Some(false),
            "{label}"
        );
    }
    // A rectangle over columns that agree: that alignment.
    let head = cell_end(&workspace, 1, 1, 1, cx);
    let anchor = cell_end(&workspace, 1, 0, 1, cx);
    select(&workspace, Selection::new(anchor, head), cx);
    assert_eq!(table_menu_check(&workspace, "Centre", cx), Some(true));
    assert_eq!(table_menu_check(&workspace, "Left", cx), Some(false));
    assert_eq!(
        table_menu_check(&workspace, "Equal Column Widths", cx),
        Some(true)
    );
}

/// Justify in a table changes nothing and says why, as Turn Into does; a
/// selection with a paragraph in it still justifies the paragraph, and
/// outside a table nothing is said.
#[gpui::test]
fn justify_in_a_table_says_why(cx: &mut TestAppContext) {
    let (_library, _id, workspace, cx) = open_priced(cx);
    let at = cell_end(&workspace, 2, 1, 1, cx);
    caret_at(&workspace, at, cx);
    let before = document(&workspace, cx);

    choose_in_menu_bar("Format", "Justify", cx);
    assert_eq!(toasts(&workspace, cx), [A_TABLE_IS_NOT_JUSTIFIED]);
    clear_toasts(&workspace, cx);
    cx.simulate_keystrokes("cmd-shift-j");
    cx.run_until_parked();
    assert_eq!(toasts(&workspace, cx), [A_TABLE_IS_NOT_JUSTIFIED]);
    clear_toasts(&workspace, cx);
    assert_eq!(
        column_aligns(&workspace, 2, cx),
        [Alignment::Left, Alignment::Left, Alignment::Left]
    );
    assert_eq!(document(&workspace, cx).plain_text(), before.plain_text());

    // The other alignments of a column say nothing.
    choose_in_menu_bar("Format", "Right", cx);
    assert!(toasts(&workspace, cx).is_empty());

    // A paragraph and a table: the paragraph is justified, nothing is said.
    select(&workspace, Selection::new(Position::new(1, 2), at), cx);
    choose_in_menu_bar("Format", "Justify", cx);
    assert!(toasts(&workspace, cx).is_empty());
    assert_eq!(
        document(&workspace, cx).blocks()[1].alignment(),
        Alignment::Justify
    );

    // Outside a table: the text's, nothing is said.
    caret_at(&workspace, Position::new(3, 2), cx);
    choose_in_menu_bar("Format", "Justify", cx);
    assert!(toasts(&workspace, cx).is_empty());
    assert_eq!(
        document(&workspace, cx).blocks()[3].alignment(),
        Alignment::Justify
    );
}

/// The Turn Into commands and the commands of a table are told apart.
#[test]
fn the_commands_that_need_a_table_are_the_fourteen() {
    let named: Vec<&str> = COMMANDS
        .iter()
        .filter(|(title, ..)| *title != "Insert Table")
        .map(|(title, ..)| *title)
        .collect();
    assert_eq!(named.len(), 14);
    assert!(innerword_app::workspace::is_turn_into(&editor::SetHeading1));
    assert!(!innerword_app::workspace::is_turn_into(&editor::DeleteRow));
    assert!(is_table_command(&editor::ParagraphBelowTable));
    assert!(!is_table_command(&editor::Indent));
}
