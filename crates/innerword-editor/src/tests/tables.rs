//! Tables in the text: laid out in their cells, placed on sheets row by
//! row, the header row drawn again on later sheets, painted and printed
//! (`docs/tables-design.md`, sections 4.1 to 4.4, 4.7, 4.9 and 4.10).
//!
//! Glyphs are 0.6 em wide here (GPUI's test text system). Body text is
//! 17 pt on 27 pt lines; a table's row is its lines and 4 pt above and
//! below them, so a row of one line is 35 pt high and a header row of one
//! line 38 (its double rule takes 3 more). Page view is A4 with one-inch
//! margins: a text area of 451.28 x 697.89.

use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use innerword_core::{
    Alignment, Block, BlockKind, Cell, Document, DocumentSettings, Margins, PageSetup, Position,
    Selection, Table,
    table::{equal_widths, is_separator},
};
use innerword_print::{Item, Page, RectItem, TextRow};
use innerword_ui::theme::{ResolvedFonts, Theme};

use super::slice::{open, setup};
use crate::{
    Editor, EditorConfig,
    layout::{
        Lay,
        pages::PageGeometry,
        style::{TABLE_HEADER_RULE, TABLE_PAD_X, TABLE_PAD_Y},
        table::SHAPED_CELLS,
    },
    print::on_paper,
};

// --- Documents --------------------------------------------------------------

fn with_view(blocks: Vec<Block>, page_view: bool) -> Document {
    Document::from_blocks(blocks).with_settings(DocumentSettings {
        page_view,
        ..DocumentSettings::default()
    })
}

pub(super) fn paged(blocks: Vec<Block>) -> Document {
    with_view(blocks, true)
}

pub(super) fn flowing(blocks: Vec<Block>) -> Document {
    with_view(blocks, false)
}

pub(super) fn p(text: &str) -> Block {
    Block::paragraph(text)
}

pub(super) fn s(text: &str) -> String {
    text.to_string()
}

/// `count` one-line paragraphs.
fn paragraphs(count: usize) -> Vec<Block> {
    (0..count).map(|ix| p(&format!("Paragraph {ix}"))).collect()
}

/// `count` lines (a line break between them): "label 1", "label 2", ...
pub(super) fn lines(label: &str, count: usize) -> String {
    (1..=count)
        .map(|line| format!("{label} {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A table of these rows of cell texts, as wide as its widest row.
pub(super) fn table(header: bool, rows: &[Vec<String>]) -> Block {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(1);
    table_of(Table::new(columns, header), rows)
}

pub(super) fn table_of(table: Table, rows: &[Vec<String>]) -> Block {
    Block::table_with_cells(
        table,
        rows.iter()
            .map(|row| row.iter().map(|text| p(text)).collect())
            .collect(),
    )
}

/// A table with the header row "Name", "Value" and `rows` rows of one line.
pub(super) fn listing(rows: usize) -> Block {
    let mut cells = vec![vec![s("Name"), s("Value")]];
    cells.extend((1..=rows).map(|row| vec![format!("Item {row}"), format!("{row}")]));
    table(true, &cells)
}

// --- Looking at the layout ----------------------------------------------------

const EPS: f32 = 0.02;

pub(super) fn close(a: Pixels, b: Pixels) -> bool {
    (a - b).abs() < px(EPS)
}

/// Lets the layout finish, then looks at it.
pub(super) fn laid_out<R>(
    editor: &Entity<Editor>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Lay) -> R,
) -> R {
    editor.update(cx, |editor, cx| {
        editor.finish_layout(cx);
        editor.with_layout(f).expect("laid out")
    })
}

/// The sheets of page view, in content space.
#[derive(Clone, Copy)]
pub(super) struct Sheets {
    geometry: PageGeometry,
    pad_top: Pixels,
}

impl Sheets {
    pub(super) fn of(lay: &Lay) -> Sheets {
        let env = lay.env();
        Sheets {
            geometry: env.page.expect("page view"),
            pad_top: env.pad_top,
        }
    }

    pub(super) fn top(&self, page: usize) -> Pixels {
        self.geometry.sheet_top(page, self.pad_top)
    }

    pub(super) fn text_top(&self, page: usize) -> Pixels {
        self.top(page) + self.geometry.margin_top
    }

    pub(super) fn text_bottom(&self, page: usize) -> Pixels {
        self.text_top(page) + self.geometry.content_height
    }

    pub(super) fn page_at(&self, y: Pixels) -> usize {
        self.geometry.page_at(y, self.pad_top)
    }
}

/// Every line of block `index` lies in the text area of the sheet it is
/// on, with a cell's padding above and below it.
fn assert_lines_on_their_sheets(lay: &mut Lay, index: usize) {
    let sheets = Sheets::of(lay);
    let placed = lay.placed(index).expect("a block");
    let line_height = placed.layout.line_height;
    for row in 0..placed.layout.rows.len() {
        let top = placed.row_top(row);
        let page = sheets.page_at(top);
        assert!(
            top >= sheets.text_top(page) + px(TABLE_PAD_Y - EPS),
            "block {index} row {row} starts above the text area of sheet {page}"
        );
        assert!(
            top + line_height <= sheets.text_bottom(page) - px(TABLE_PAD_Y - EPS),
            "block {index} row {row} crosses the foot of sheet {page}"
        );
    }
}

/// Scrolls the view so that content-space `y` is at its top.
pub(super) fn scroll_to(editor: &Entity<Editor>, cx: &mut VisualTestContext, y: Pixels) {
    editor.update(cx, |editor, cx| {
        let (now, zoom) = editor
            .with_layout(|lay| (lay.scroll_y(), lay.view().zoom))
            .expect("laid out");
        editor.scroll_by_pixels((y - now) * zoom, cx);
    });
    cx.run_until_parked();
}

// --- Looking at paper ---------------------------------------------------------

/// The margins of A4 in the default page setup.
const MARGIN: f32 = 72.;

fn pages_of(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Vec<Page> {
    cx.update(|window, cx| editor.read(cx).print_pass(window, cx).run_to_end())
}

fn rows_of(page: &Page) -> Vec<&TextRow> {
    page.items
        .iter()
        .filter_map(|item| match item {
            Item::Row(row) => Some(row),
            _ => None,
        })
        .collect()
}

fn rects_of(page: &Page) -> Vec<&RectItem> {
    page.items
        .iter()
        .filter_map(|item| match item {
            Item::Rect(rect) => Some(rect),
            _ => None,
        })
        .collect()
}

/// A row of text on a sheet: the page, its text, its baseline in the
/// sheet's points.
type SheetText = (usize, String, f32);

/// Page view's text: every row of every block on its sheet, and a table's
/// header rows again where a copy of them stands.
fn page_view_text(lay: &mut Lay, document: &Document) -> Vec<SheetText> {
    let sheets = Sheets::of(lay);
    let mut rows: Vec<SheetText> = Vec::new();
    for index in 0..lay.count() {
        let placed = lay.placed(index).unwrap();
        let layout = &placed.layout;
        let text = document.blocks()[index].text();
        let mut push = |top: Pixels, row: usize| {
            let page = sheets.page_at(top);
            let piece = &text[layout.rows[row].range.clone()];
            if !piece.is_empty() {
                rows.push((
                    page,
                    piece.to_string(),
                    f32::from(top - sheets.top(page) + layout.baseline),
                ));
            }
        };
        for row in 0..layout.rows.len() {
            push(placed.row_top(row), row);
        }
        for copy in placed.header_copies() {
            for row in placed.header_rows() {
                push(copy + layout.rows[row].y, row);
            }
        }
    }
    rows
}

/// Paper's text, page by page.
fn paper_text(pages: &[Page]) -> Vec<SheetText> {
    pages
        .iter()
        .enumerate()
        .flat_map(|(number, page)| {
            rows_of(page)
                .into_iter()
                .map(move |row| (number, row.text.clone(), row.baseline))
        })
        .collect()
}

/// Paper has page view's text: the same rows on the same pages at the same
/// baselines.
fn assert_paper_is_page_view(mut paper: Vec<SheetText>, mut page_view: Vec<SheetText>) {
    let order = |a: &SheetText, b: &SheetText| {
        (a.0, (a.2 * 10.).round() as i64, &a.1).cmp(&(b.0, (b.2 * 10.).round() as i64, &b.1))
    };
    page_view.sort_by(order);
    paper.sort_by(order);
    assert_eq!(paper.len(), page_view.len());
    for (on_paper, on_screen) in paper.iter().zip(&page_view) {
        assert_eq!((on_paper.0, &on_paper.1), (on_screen.0, &on_screen.1));
        assert!(
            (on_paper.2 - on_screen.2).abs() < EPS,
            "{on_paper:?} {on_screen:?}"
        );
    }
}

/// FNV-1a over a text: a hash that is the same on every machine and every
/// version of Rust.
fn fnv(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// The documents whose placements are kept: the sample documents of the
/// other tests and the generated book, each in page view and in flow view.
fn documents_without_tables() -> Vec<(&'static str, Document)> {
    use innerword_core::DocumentSettings;
    let view = |document: Document, page_view: bool| {
        let settings = DocumentSettings {
            page_view,
            ..document.settings().clone()
        };
        document.with_settings(settings)
    };
    vec![
        ("manuscript-page", super::zoom::manuscript(true)),
        ("manuscript-flow", super::zoom::manuscript(false)),
        ("sample-page", super::zoom::sample(true)),
        ("sample-flow", super::zoom::sample(false)),
        (
            "mixed-page",
            view(Document::from_blocks(super::print::mixed()), true),
        ),
        (
            "mixed-flow",
            view(Document::from_blocks(super::print::mixed()), false),
        ),
        (
            "blocks-page",
            view(Document::from_blocks(super::pages::mixed_blocks()), true),
        ),
        ("book-page", view(super::layout::book(10_000), true)),
        ("book-flow", view(super::layout::book(10_000), false)),
    ]
}

/// Where the placements of the documents without tables are kept, as they
/// were before tables were laid out.
const PLACEMENTS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/tests/fixtures/placements.txt"
);

#[gpui::test]
fn documents_without_tables_are_placed_exactly_as_before(cx: &mut TestAppContext) {
    setup(cx);
    let mut lines = Vec::new();
    for (name, document) in documents_without_tables() {
        let blocks = document.block_count();
        let (editor, cx) = open(document, EditorConfig::full(), cx);
        let print = editor.update(cx, |editor, cx| {
            editor.finish_layout(cx);
            editor.layout.borrow_mut().placement_print()
        });
        if let Ok(dir) = std::env::var("INNER_WORD_PLACEMENTS_DUMP") {
            std::fs::write(format!("{dir}/{name}.txt"), &print).expect("the dump is written");
        }
        lines.push(format!("{name} {blocks} {:016x}", fnv(&print)));
    }
    let now = lines.join("\n") + "\n";
    if std::env::var("INNER_WORD_WRITE_PLACEMENTS").is_ok() {
        std::fs::write(PLACEMENTS, &now).expect("the fixture is written");
    }
    let kept = std::fs::read_to_string(PLACEMENTS).expect("the fixture of placements");
    assert_eq!(
        now, kept,
        "the placements of documents without tables changed \
         (INNER_WORD_PLACEMENTS_DUMP=<dir> writes them out)"
    );
}

// --- Laid out in its cells ----------------------------------------------------

#[gpui::test]
fn a_table_is_laid_out_in_its_cells(cx: &mut TestAppContext) {
    setup(cx);
    let note = "A long note that wraps in its narrow column more than once, as notes do.";
    let rows = vec![
        vec![s("Name"), s("Kind"), s("Notes")],
        vec![s("Harbour"), s("Place"), s(note)],
        vec![String::new(), s("Line one\nLine two"), s("x")],
    ];
    let document = flowing(vec![p("Before."), table(true, &rows), p("After.")]);
    let (editor, cx) = open(document, EditorConfig::full(), cx);
    let block = editor.read_with(cx, |editor, _| editor.document().blocks()[1].clone());
    let (view, edges) = laid_out(&editor, cx, |lay| {
        let placed = lay.placed(1).unwrap();
        let after = lay.placed(2).unwrap();
        let layout = &placed.layout;
        let table = layout.table.as_ref().expect("a table is laid out as one");
        let line_height = layout.line_height;
        assert_eq!((table.rows.len(), table.cells.len()), (3, 9));
        for ((cell, range), cell_box) in block.cells().zip(&table.cells) {
            assert_eq!(cell_box.range, range);
            assert_eq!(
                (cell_box.row as usize, usize::from(cell_box.column)),
                (cell.row, cell.column)
            );
            // Its rows hold its text and nothing else, in order.
            let rows = &layout.rows[cell_box.rows.clone()];
            assert_eq!(rows[0].range.start, range.start);
            assert_eq!(rows[rows.len() - 1].range.end, range.end);
            assert!(
                rows.windows(2)
                    .all(|pair| pair[0].range.end <= pair[1].range.start)
            );
            let table_row = &table.rows[cell.row];
            for (line, row) in rows.iter().enumerate() {
                // A line lower each, from the top of its table row and
                // the cell's padding.
                assert!(close(
                    row.y,
                    table_row.top + px(TABLE_PAD_Y) + line_height * line as f32
                ));
                // In its column, inside its padding.
                assert!(row.dx >= table.edges[cell.column] + px(TABLE_PAD_X - EPS));
                assert!(row.dx < table.edges[cell.column + 1]);
            }
        }
        // No separator reaches the text system.
        for line in &layout.lines {
            assert!(!line.text.chars().any(is_separator), "{:?}", line.text);
        }
        // The note wraps in its column; a row is as tall as its tallest
        // cell; the rows follow one another, the header with its rule.
        let note_lines = table.cells[5].rows.len();
        assert!(note_lines >= 3, "{note_lines}");
        let bands: Vec<u32> = table
            .rows
            .iter()
            .map(|row| row.bands.end - row.bands.start)
            .collect();
        assert_eq!(bands, vec![1, note_lines as u32, 2]);
        assert!(close(
            table.rows[0].height,
            px(2. * TABLE_PAD_Y + TABLE_HEADER_RULE) + line_height
        ));
        assert!(close(
            table.rows[1].height,
            px(2. * TABLE_PAD_Y) + line_height * note_lines as f32
        ));
        for pair in table.rows.windows(2) {
            assert!(close(pair[0].top + pair[0].height, pair[1].top));
        }
        let last = table.rows.last().unwrap();
        assert!(close(px(layout.measure.height()), last.top + last.height));
        // Cells side by side share their lines: the first lines of a row
        // are level.
        for row in &table.rows {
            let tops: Vec<Pixels> = table.cells[row.cells.clone()]
                .iter()
                .map(|cell| placed.row_top(cell.rows.start))
                .collect();
            assert!(tops.iter().all(|top| close(*top, tops[0])), "{tops:?}");
        }
        // What follows the table starts below it.
        assert!(close(placed.bottom(), placed.top + last.top + last.height));
        assert!(after.top >= placed.bottom());
        (lay.view(), table.edges.clone())
    });
    // On screen a position in a cell is in the cell's column: the start of
    // the note at the left of the third column, its end inside it.
    let note_range = block.cell_range(Cell::new(1, 2)).unwrap();
    editor.read_with(cx, |editor, _| {
        let start = editor
            .position_bounds(Position::new(1, note_range.start))
            .unwrap();
        let end = editor
            .position_bounds(Position::new(1, note_range.end))
            .unwrap();
        assert!(
            close(start.left(), view.x(edges[2] + px(TABLE_PAD_X))),
            "{start:?}"
        );
        assert!(end.left() > view.x(edges[2]) && end.left() <= view.x(edges[3]));
        assert!(end.top() > start.top());
        let harbour = editor
            .position_bounds(Position::new(
                1,
                block.cell_range(Cell::new(1, 0)).unwrap().start,
            ))
            .unwrap();
        assert!(close(harbour.top(), start.top()));
        assert!(close(harbour.left(), view.x(edges[0] + px(TABLE_PAD_X))));
    });
}

#[gpui::test]
fn a_cells_text_is_aligned_as_its_column(cx: &mut TestAppContext) {
    setup(cx);
    let aligned = Table::new(3, false)
        .with_align(1, Alignment::Center)
        .with_align(2, Alignment::Right);
    let words = "one two three four five six seven eight nine ten eleven twelve";
    let rows = vec![vec![s("ab"); 3], vec![s("abcd"); 3], vec![s(words); 3]];
    let (editor, cx) = open(
        flowing(vec![table_of(aligned, &rows)]),
        EditorConfig::full(),
        cx,
    );
    let text = editor.read_with(cx, |editor, _| {
        editor.document().blocks()[0].text().to_string()
    });
    let (view, edges) = laid_out(&editor, cx, |lay| {
        let placed = lay.placed(0).unwrap();
        let layout = &placed.layout;
        let table = layout.table.as_ref().unwrap();
        // Every line of every cell, wrapped ones too: what is left of the
        // cell's width beside its text (without the space it wraps at) is
        // on its right, on both sides or on its left.
        let glyph = layout.font_size * 0.6;
        for cell in &table.cells {
            for row_ix in cell.rows.clone() {
                let row = &layout.rows[row_ix];
                let visible = glyph * text[row.range.clone()].trim_end().chars().count() as f32;
                let slack = cell.width - visible;
                let expected = match cell.column {
                    0 => cell.text_left,
                    1 => cell.text_left + slack / 2.,
                    _ => cell.text_left + slack,
                };
                assert!(close(row.dx, expected), "column {}: {:?}", cell.column, row);
            }
            if cell.row == 2 {
                assert!(cell.rows.len() >= 2, "the words wrap");
            }
        }
        (lay.view(), table.edges.clone())
    });
    // On screen: the start of a line on the left, its middle in the
    // middle, its end on the right of the cell's text box.
    editor.read_with(cx, |editor, _| {
        let block = &editor.document().blocks()[0];
        for (cell, range) in block.cells().filter(|(cell, _)| cell.row < 2) {
            let start = editor
                .position_bounds(Position::new(0, range.start))
                .unwrap()
                .left();
            let end = editor
                .position_bounds(Position::new(0, range.end))
                .unwrap()
                .left();
            let left = view.x(edges[cell.column] + px(TABLE_PAD_X));
            let right = view.x(edges[cell.column + 1] - px(TABLE_PAD_X));
            match cell.column {
                0 => assert!(close(start, left), "{cell:?}: {start:?} {left:?}"),
                1 => assert!(close((start + end) / 2., (left + right) / 2.), "{cell:?}"),
                _ => assert!(close(end, right), "{cell:?}: {end:?} {right:?}"),
            }
        }
    });
}

#[gpui::test]
fn equal_shares_and_set_widths_lay_out_as_their_thousandths(cx: &mut TestAppContext) {
    setup(cx);
    let set: [u16; 4] = [100, 200, 300, 400];
    let blocks = vec![
        Block::table(2, 3, false),
        Block::table(2, 4, true),
        table_of(
            Table::new(4, false).with_widths(Some(&set)),
            &[vec![s("a"), s("b"), s("c"), s("d")]],
        ),
    ];
    let (editor, cx) = open(flowing(blocks), EditorConfig::full(), cx);
    for page_view in [false, true] {
        editor.update(cx, |editor, cx| editor.set_page_view(page_view, cx));
        cx.run_until_parked();
        laid_out(&editor, cx, |lay| {
            let width = lay.env().column_width;
            for (index, widths) in [
                (0, equal_widths(3)),
                (1, equal_widths(4)),
                (2, set.to_vec()),
            ] {
                let placed = lay.placed(index).unwrap();
                let table = placed.layout.table.as_ref().unwrap();
                assert_eq!(table.edges.len(), widths.len() + 1);
                assert_eq!(table.edges[0], px(0.));
                let mut sum = 0u32;
                for (column, share) in widths.iter().enumerate() {
                    sum += u32::from(*share);
                    let edge = table.edges[column + 1];
                    assert!(
                        close(edge, width * (sum as f32 / 1000.)),
                        "page view {page_view}, table {index}, column {column}: {edge:?} of {width:?}"
                    );
                }
                // The columns fill the text column exactly.
                assert_eq!(*table.edges.last().unwrap(), width);
                for cell in &table.cells {
                    let column = usize::from(cell.column);
                    let (left, right) = (table.edges[column], table.edges[column + 1]);
                    assert!(close(cell.text_left, left + px(TABLE_PAD_X)));
                    assert!(close(cell.width, right - left - px(2. * TABLE_PAD_X)));
                }
            }
        });
    }
}

// --- On sheets ----------------------------------------------------------------

#[gpui::test]
fn a_table_row_moves_to_the_next_sheet_whole(cx: &mut TestAppContext) {
    setup(cx);
    let rows: Vec<Vec<String>> = (1..=30)
        .map(|row| vec![format!("Row {row}\nits second line"), format!("{row}")])
        .collect();
    let blocks = vec![p("Before the table."), table(false, &rows), p("After it.")];
    let (editor, cx) = open(paged(blocks), EditorConfig::full(), cx);
    laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let placed = lay.placed(1).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        let line_height = placed.layout.line_height;
        let one_line = line_height + px(2. * TABLE_PAD_Y);
        let mut moved = 0;
        let mut before: Option<(usize, Pixels)> = None;
        for (ix, row) in table.rows.iter().enumerate() {
            let (first, last) = (row.bands.start as usize, row.bands.end as usize - 1);
            assert_eq!(last, first + 1, "two lines each");
            let page = sheets.page_at(placed.band_top(first));
            assert_eq!(
                sheets.page_at(placed.band_top(last)),
                page,
                "row {ix} is broken over two sheets"
            );
            let top = placed.band_top(first) - px(TABLE_PAD_Y);
            let bottom = placed.band_top(last) + line_height + px(TABLE_PAD_Y);
            assert!(top >= sheets.text_top(page) - px(EPS));
            assert!(bottom <= sheets.text_bottom(page) + px(EPS));
            if let Some((page_before, bottom_before)) = before
                && page_before < page
            {
                // It starts the next sheet, at the top of its text area.
                assert!(close(top, sheets.text_top(page)), "row {ix}");
                if bottom_before + one_line <= sheets.text_bottom(page_before) {
                    moved += 1;
                }
            }
            before = Some((page, bottom));
        }
        assert!(
            moved > 0,
            "no row moved to the next sheet where its first line would have fitted"
        );
        assert!(sheets.page_at(placed.bottom()) >= 2);
        assert_lines_on_their_sheets(lay, 1);
    });
}

#[gpui::test]
fn a_row_taller_than_a_sheet_breaks_between_its_lines(cx: &mut TestAppContext) {
    setup(cx);
    let rows = vec![vec![lines("Line", 40), lines("Short", 10)]];
    let blocks = vec![table(false, &rows), p("After the table.")];
    let (editor, cx) = open(paged(blocks), EditorConfig::full(), cx);
    laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let placed = lay.placed(0).unwrap();
        let line_height = placed.layout.line_height;
        assert_eq!(placed.layout.band_count(), 40);
        // As many lines on the first sheet as its text area holds with the
        // cell's padding, the rest on the next.
        let first_sheet = ((sheets.geometry.content_height - px(2. * TABLE_PAD_Y)) / line_height)
            .floor() as usize;
        assert!(first_sheet > 20 && first_sheet < 40, "{first_sheet}");
        for band in 0..40 {
            let expected = usize::from(band >= first_sheet);
            assert_eq!(
                sheets.page_at(placed.band_top(band)),
                expected,
                "line {band}"
            );
        }
        assert!(close(
            placed.band_top(0),
            sheets.text_top(0) + px(TABLE_PAD_Y)
        ));
        let last_on_first = placed.band_top(first_sheet - 1) + line_height;
        assert!(last_on_first + px(TABLE_PAD_Y) <= sheets.text_bottom(0) + px(EPS));
        assert!(last_on_first + line_height + px(TABLE_PAD_Y) > sheets.text_bottom(0));
        // The next sheet goes on at the top of its text area.
        assert!(close(
            placed.band_top(first_sheet),
            sheets.text_top(1) + px(TABLE_PAD_Y)
        ));
        // The short cell's ten lines are beside the first ten.
        let table = placed.layout.table.as_ref().unwrap();
        for (line, row) in table.cells[1].rows.clone().enumerate() {
            assert!(close(placed.row_top(row), placed.band_top(line)));
        }
        assert_lines_on_their_sheets(lay, 0);
        // What follows is below the last line.
        let after = lay.placed(1).unwrap();
        assert!(after.top >= placed.bottom());
        assert!(close(
            placed.bottom(),
            placed.band_top(39) + line_height + px(TABLE_PAD_Y)
        ));
    });
}

#[gpui::test]
fn a_row_broken_over_two_sheets_has_each_line_on_one_sheet(cx: &mut TestAppContext) {
    setup(cx);
    let rows = vec![
        vec![s("A"), s("B"), s("C")],
        vec![lines("A", 30), lines("B", 30), lines("C", 30)],
    ];
    let mut blocks = paragraphs(8);
    blocks.push(table(false, &rows));
    blocks.push(p("After the table."));
    let (editor, cx) = open(paged(blocks), EditorConfig::full(), cx);
    cx.simulate_resize(size(px(1000.), px(700.)));
    cx.run_until_parked();
    let block = editor.read_with(cx, |editor, _| editor.document().blocks()[8].clone());
    // Page view: every line on one sheet, the row on two.
    let (pages_of_lines, boundary) = laid_out(&editor, cx, |lay| {
        assert_lines_on_their_sheets(lay, 8);
        let sheets = Sheets::of(lay);
        let placed = lay.placed(8).unwrap();
        let mut pages = std::collections::HashMap::new();
        for (row_ix, row) in placed.layout.rows.iter().enumerate() {
            let page = sheets.page_at(placed.row_top(row_ix));
            pages.insert(block.text()[row.range.clone()].to_string(), page);
        }
        let table = placed.layout.table.as_ref().unwrap();
        let tall = &table.rows[1];
        let first = sheets.page_at(placed.band_top(tall.bands.start as usize));
        let last = sheets.page_at(placed.band_top(tall.bands.end as usize - 1));
        assert_eq!((first, last), (0, 1), "the tall row is on two sheets");
        (pages, sheets.top(1))
    });
    assert_eq!(pages_of_lines.len(), 93);

    // On screen, at the foot of the first sheet and the head of the next:
    // every line painted inside the text area of a sheet.
    scroll_to(&editor, cx, boundary - px(250.));
    editor.update(cx, |editor, _| {
        let sheets = editor.with_layout(|lay| Sheets::of(lay)).unwrap();
        let zoom = editor.with_layout(|lay| lay.view().zoom).unwrap();
        let line_height = px(27.) * zoom;
        let painted = &editor.painted_sheets;
        assert!(painted.len() >= 2, "{painted:?}");
        let mut on = vec![0; painted.len()];
        for (origin, _) in &editor.painted_rows {
            let sheet = painted
                .iter()
                .position(|sheet| {
                    let top = sheet.top() + sheets.geometry.margin_top * zoom;
                    let bottom = top + sheets.geometry.content_height * zoom;
                    origin.y >= top - px(EPS) && origin.y + line_height <= bottom + px(EPS)
                })
                .unwrap_or_else(|| panic!("a line painted at {origin:?} is on no sheet"));
            on[sheet] += 1;
        }
        assert!(on.iter().filter(|count| **count > 0).count() >= 2, "{on:?}");
    });

    // On paper: every line once, on the page page view has it on, inside
    // the text area.
    let pages = pages_of(&editor, cx);
    let mut seen = 0;
    for (number, page) in pages.iter().enumerate() {
        for row in rows_of(page) {
            assert!(row.baseline > MARGIN && row.baseline < page.height - MARGIN);
            if let Some(expected) = pages_of_lines.get(&row.text) {
                assert_eq!(*expected, number, "{:?} is on page {number}", row.text);
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 93, "every line of the table once");
}

#[gpui::test]
fn the_viewport_paints_every_visible_line_of_a_tall_row(cx: &mut TestAppContext) {
    setup(cx);
    let rows = vec![vec![lines("A", 40), lines("B", 40), lines("C", 40)]];
    let (editor, cx) = open(
        flowing(vec![table(false, &rows), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    cx.simulate_resize(size(px(1000.), px(400.)));
    cx.run_until_parked();
    // The view cuts through the row: its first lines above it, its last
    // ones below.
    let top = laid_out(&editor, cx, |lay| {
        let placed = lay.placed(0).unwrap();
        placed.band_top(15) + px(7.)
    });
    scroll_to(&editor, cx, top);
    editor.update(cx, |editor, _| {
        let expected: Vec<Pixels> = editor
            .with_layout(|lay| {
                let (top, bottom) = (lay.scroll_y(), lay.view_bottom());
                let view = lay.view();
                let placed = lay.placed(0).unwrap();
                let line_height = placed.layout.line_height;
                assert!(placed.band_top(0) < top && placed.bottom() > bottom);
                (0..placed.layout.rows.len())
                    .map(|row| placed.row_top(row))
                    .filter(|y| *y + line_height > top && *y <= bottom)
                    .map(|y| view.y(y))
                    .collect()
            })
            .unwrap();
        // Three cells side by side: every line in view, three times.
        assert!(expected.len() >= 3 * 10, "{}", expected.len());
        let mut painted: Vec<Pixels> = editor
            .painted_rows
            .iter()
            .map(|(origin, _)| origin.y)
            .collect();
        let mut expected = expected;
        painted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        expected.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(painted.len(), expected.len(), "{painted:?}\n{expected:?}");
        for (painted, expected) in painted.iter().zip(&expected) {
            assert!(close(*painted, *expected), "{painted:?} {expected:?}");
        }
        for band in expected.chunks(3) {
            assert!(band.iter().all(|y| close(*y, band[0])), "{band:?}");
        }
        // The range of what is on screen holds every line in view, of
        // every column: from the first column's first line in view to the
        // last column's last.
        let range = editor.visible_range().expect("laid out");
        let in_view = editor
            .with_layout(|lay| {
                let window = lay.rows_in_view(0).unwrap();
                let rows = lay.placed(0).unwrap().layout.rows.clone();
                window
                    .iter()
                    .map(|row| rows[row].range.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(in_view.len(), expected.len());
        for row in &in_view {
            assert!(
                range.start <= Position::new(0, row.start),
                "{range:?} {row:?}"
            );
            assert!(Position::new(0, row.end) <= range.end, "{range:?} {row:?}");
        }
        assert_eq!(range.start, Position::new(0, in_view[0].start));
        assert_eq!(range.end, Position::new(0, in_view[in_view.len() - 1].end));
        let text = editor.document().blocks()[0].text();
        assert!(text[in_view[0].clone()].starts_with("A "));
        assert!(text[in_view[in_view.len() - 1].clone()].starts_with("C "));
    });
}

#[gpui::test]
fn a_tables_bottom_is_its_lowest_band(cx: &mut TestAppContext) {
    setup(cx);
    // The last row of the table's last row is the first line of its last
    // cell: higher than the lowest line, which is in its first cell.
    let rows = vec![vec![s("a"), s("b")], vec![lines("Tall", 5), s("short")]];
    let blocks = vec![table(false, &rows), p("After the table.")];
    let (editor, cx) = open(flowing(blocks), EditorConfig::full(), cx);
    for page_view in [false, true] {
        editor.update(cx, |editor, cx| editor.set_page_view(page_view, cx));
        cx.run_until_parked();
        laid_out(&editor, cx, |lay| {
            let placed = lay.placed(0).unwrap();
            let after = lay.placed(1).unwrap();
            let layout = &placed.layout;
            let last_row = layout.rows.len() - 1;
            let lowest = layout.band_count() - 1;
            assert_eq!(lowest, 5);
            assert_eq!(
                layout.band_of(last_row),
                1,
                "the last row is in the first line"
            );
            let bottom = placed.band_top(lowest) + layout.line_height + px(TABLE_PAD_Y);
            assert!(close(placed.bottom(), bottom), "{page_view}");
            assert!(placed.bottom() > placed.row_top(last_row) + layout.line_height * 4.);
            assert!(close(
                placed.bottom(),
                placed.top + px(layout.measure.height())
            ));
            // What follows starts below the lowest line, as far below it
            // as a paragraph below a paragraph.
            assert!(after.top >= bottom, "{page_view}");
        });
    }
}

#[gpui::test]
fn a_selection_that_runs_on_past_a_table_goes_on_down_from_its_lowest_band(
    cx: &mut TestAppContext,
) {
    setup(cx);
    // The lowest line is the third of the first cell of the last row; the
    // last row in reading order is the one line of the cell beside it.
    let blocks = vec![
        p("Before."),
        table(
            false,
            &[vec![s("a"), s("b")], vec![lines("Lowest", 3), s("z")]],
        ),
        p("After the table."),
    ];
    let (editor, cx) = open(flowing(blocks), EditorConfig::full(), cx);
    let cell = editor.read_with(cx, |editor, _| {
        editor.document().blocks()[1]
            .cell_range(Cell::new(1, 0))
            .unwrap()
    });
    // From the start of that cell into the paragraph below.
    editor.update(cx, |editor, cx| {
        editor.edit(
            |state| {
                state.set_selection(Selection::new(
                    Position::new(1, cell.start),
                    Position::new(2, 5),
                ))
            },
            cx,
        )
    });
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        let lowest = editor.position_bounds(Position::new(1, cell.end)).unwrap();
        let beside = editor
            .position_bounds(Position::new(1, cell.end + 1))
            .unwrap();
        let after = editor.position_bounds(Position::new(2, 0)).unwrap();
        assert!(
            beside.top() < lowest.top(),
            "z stands beside the first line"
        );
        assert!(after.top() > lowest.bottom() + px(2.));
        // The rows it covers are drawn as their cells' boxes (both cells
        // of the last row, `docs/tables-design.md`, 4.4), and the selection
        // is one shape: the box goes on down to the paragraph below, over
        // the table's padding and the space between the two.
        let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(1.);
        assert!(
            editor.painted_selection.iter().any(|rect| {
                rect.top() < lowest.top()
                    && rect.top() < beside.top()
                    && near(rect.bottom(), after.top())
                    && rect.left() <= lowest.left()
                    && rect.right() > beside.right()
            }),
            "nothing reaches from {lowest:?} down to {after:?}: {:?}",
            editor.painted_selection
        );
    });
}

// --- The header row on later sheets ---------------------------------------------

/// The y of every painted row of text (window coordinates) and how many
/// rows are painted there.
fn painted_at(editor: &Editor, y: Pixels) -> usize {
    editor
        .painted_rows
        .iter()
        .filter(|(origin, _)| close(origin.y, y))
        .count()
}

#[gpui::test]
fn the_header_row_is_drawn_again_at_the_top_of_each_later_sheet(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(
        paged(vec![listing(60), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    cx.simulate_resize(size(px(1000.), px(800.)));
    cx.run_until_parked();
    let (copies, header_height, header_ys) = laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let placed = lay.placed(0).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        let last_page = sheets.page_at(placed.bottom());
        assert!(last_page >= 3, "{last_page}");
        // One copy on every sheet after the first, at the top of its text
        // area.
        let copies = placed.header_copies();
        assert_eq!(copies.len(), last_page);
        for (ix, copy) in copies.iter().enumerate() {
            assert!(close(*copy, sheets.text_top(ix + 1)), "{copy:?}");
        }
        let header_ys: Vec<Pixels> = placed
            .header_rows()
            .map(|row| placed.layout.rows[row].y)
            .collect();
        assert_eq!(header_ys.len(), 2);
        (copies, table.header_height(), header_ys)
    });
    // On screen: at the head of each later sheet the header's two cells,
    // and below it the rows.
    for copy in &copies {
        scroll_to(&editor, cx, *copy - px(100.));
        editor.update(cx, |editor, _| {
            let view = editor.with_layout(|lay| lay.view()).unwrap();
            assert_eq!(painted_at(editor, view.y(*copy + header_ys[0])), 2);
            assert_eq!(
                painted_at(editor, view.y(*copy + header_height + px(TABLE_PAD_Y))),
                2,
                "the first row below the copy"
            );
        });
    }
    // On paper: every page of the table starts with the header row, where
    // the first page has it, on its tint.
    let tint = on_paper(
        Theme::paper(ResolvedFonts::unresolved())
            .colors
            .table_header,
    );
    let pages = pages_of(&editor, cx);
    assert_eq!(pages.len(), copies.len() + 1);
    let first = rows_of(&pages[0]);
    let header_baseline = first[0].baseline;
    for (number, page) in pages.iter().enumerate() {
        let rows = rows_of(page);
        let texts: Vec<&str> = rows.iter().take(2).map(|row| row.text.as_str()).collect();
        assert_eq!(texts, ["Name", "Value"], "page {number}");
        assert!(
            (rows[0].baseline - header_baseline).abs() < EPS,
            "page {number}"
        );
        assert!(rows[1].baseline == rows[0].baseline);
        let tinted = rects_of(page)
            .into_iter()
            .filter(|rect| rect.fill == Some(tint))
            .collect::<Vec<_>>();
        assert_eq!(tinted.len(), 1, "page {number}: {tinted:?}");
        assert!(
            (tinted[0].y - MARGIN).abs() <= 0.5,
            "page {number}: {:?}",
            tinted[0]
        );
        assert!(
            (tinted[0].height - f32::from(header_height)).abs() <= 1.,
            "page {number}: {:?}",
            tinted[0]
        );
        // The header's text, once per page.
        assert_eq!(rows.iter().filter(|row| row.text == "Name").count(), 1);
    }
}

#[gpui::test]
fn the_rows_after_a_repeated_header_start_below_it(cx: &mut TestAppContext) {
    setup(cx);
    let (editor, cx) = open(paged(vec![listing(60)]), EditorConfig::full(), cx);
    let header_height = laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let placed = lay.placed(0).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        let header_height = table.header_height();
        let segments = placed.segments();
        assert!(segments.len() >= 3);
        let starts = placed.segment_starts();
        for (ix, segment) in segments.iter().enumerate().skip(1) {
            let page = sheets.page_at(segment.top);
            let copy = segment.header.expect("a copy of the header");
            assert!(close(copy, sheets.text_top(page)));
            // The rows start right below the copy.
            assert!(close(segment.top, copy + header_height), "sheet {page}");
            assert!(close(
                placed.band_top(starts[ix]),
                sheets.text_top(page) + header_height + px(TABLE_PAD_Y)
            ));
            // And a row that moved there whole stays below it whole.
            assert!(segment.bottom <= sheets.text_bottom(page) + px(EPS));
        }
        // No line of the table is under the copy on its sheet.
        for row in placed.header_rows().end..placed.layout.rows.len() {
            let top = placed.row_top(row);
            let page = sheets.page_at(top);
            if page > 0 {
                assert!(top >= sheets.text_top(page) + header_height, "row {row}");
            }
        }
        assert_lines_on_their_sheets(lay, 0);
        header_height
    });
    // On paper, the rows of a later page are below its header.
    let pages = pages_of(&editor, cx);
    for page in &pages[1..] {
        for row in rows_of(page).iter().skip(2) {
            assert!(
                row.baseline > MARGIN + f32::from(header_height),
                "{:?}",
                row.text
            );
        }
    }
}

#[gpui::test]
fn a_header_taller_than_a_third_of_a_sheet_is_not_repeated(cx: &mut TestAppContext) {
    setup(cx);
    // Eight lines of header (227 pt) is under a third of the text area
    // (232.6 pt); nine (254 pt) is over it.
    let body = |rows: usize| -> Vec<Vec<String>> {
        (1..=rows)
            .map(|row| vec![format!("Item {row}"), format!("{row}")])
            .collect()
    };
    let with_header = |lines_of_header: usize| {
        let mut rows = vec![vec![lines("Head", lines_of_header), s("Value")]];
        rows.extend(body(40));
        table(true, &rows)
    };
    let blocks = vec![
        with_header(8),
        Block::new(BlockKind::PageBreak),
        with_header(9),
    ];
    let (editor, cx) = open(paged(blocks), EditorConfig::full(), cx);
    let (repeated_page, single_pages) = laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let third = sheets.geometry.content_height / 3.;
        let short = lay.placed(0).unwrap();
        let tall = lay.placed(2).unwrap();
        let short_header = short.layout.table.as_ref().unwrap().header_height();
        let tall_header = tall.layout.table.as_ref().unwrap().header_height();
        assert!(
            short_header <= third && tall_header > third,
            "{short_header:?} {tall_header:?}"
        );
        assert!(!short.header_copies().is_empty());
        // The taller one: no copy, and a later sheet starts with its rows.
        assert!(tall.header_copies().is_empty());
        let segments = tall.segments();
        assert!(segments.len() >= 2);
        let starts = tall.segment_starts();
        for (ix, segment) in segments.iter().enumerate().skip(1) {
            assert!(segment.header.is_none());
            let page = sheets.page_at(segment.top);
            assert!(close(segment.top, sheets.text_top(page)));
            assert!(close(
                tall.band_top(starts[ix]),
                sheets.text_top(page) + px(TABLE_PAD_Y)
            ));
        }
        assert_lines_on_their_sheets(lay, 2);
        let first = sheets.page_at(tall.top);
        let last = sheets.page_at(tall.bottom());
        (sheets.page_at(short.bottom()), first..=last)
    });
    // On paper: the short header on the later pages of its table, the tall
    // one on its first page only.
    let pages = pages_of(&editor, cx);
    let heads = |page: &Page| {
        rows_of(page)
            .iter()
            .filter(|row| row.text == "Head 1")
            .count()
    };
    assert_eq!(heads(&pages[repeated_page]), 1);
    let mut single_pages = single_pages;
    let first = *single_pages.start();
    assert_eq!(heads(&pages[first]), 1);
    single_pages.next();
    for page in single_pages {
        assert_eq!(heads(&pages[page]), 0, "page {page}");
    }
}

#[gpui::test]
fn a_header_row_keeps_with_the_row_after_it(cx: &mut TestAppContext) {
    setup(cx);
    // Sixteen paragraphs leave room for the header row (38 pt) under them,
    // and not for the header and the two lines of the row after it.
    let mut blocks = paragraphs(16);
    blocks.push(table(
        true,
        &[
            vec![s("Name"), s("Value")],
            vec![s("First\nits second line"), s("1")],
            vec![s("Second"), s("2")],
        ],
    ));
    let (editor, cx) = open(paged(blocks), EditorConfig::full(), cx);
    laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let above = lay.placed(14).unwrap();
        let before = lay.placed(15).unwrap();
        let placed = lay.placed(16).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        let page_before = sheets.page_at(before.top);
        // The header alone would have fitted under the paragraph.
        let gap = before.top - above.bottom();
        assert!(
            before.bottom() + gap + table.header_height() <= sheets.text_bottom(page_before),
            "the document does not test the rule"
        );
        assert!(
            before.bottom() + gap + table.rows[0].height + table.rows[1].height
                > sheets.text_bottom(page_before),
            "the document does not test the rule"
        );
        // It went to the next sheet with the row after it.
        let header_page = sheets.page_at(placed.band_top(0));
        assert_eq!(header_page, page_before + 1);
        for band in table.rows[1].bands.clone() {
            assert_eq!(sheets.page_at(placed.band_top(band as usize)), header_page);
        }
        assert!(close(placed.top, sheets.text_top(header_page)));
        // Nothing is repeated on the sheet the table starts on.
        assert!(placed.header_copies().is_empty());
    });
}

/// The document `blocks` in page view on A4 with a text area that ends
/// `text_height` points below its top.
fn with_text_height(blocks: Vec<Block>, text_height: f32) -> Document {
    let page = PageSetup::default();
    let (_, sheet_height) = page.page_size();
    let page = PageSetup {
        margins: Margins {
            bottom: sheet_height - page.margins.top - text_height,
            ..page.margins
        },
        ..page
    };
    Document::from_blocks(blocks).with_settings(DocumentSettings {
        page,
        page_view: true,
        ..DocumentSettings::default()
    })
}

#[gpui::test]
fn a_heading_above_a_table_goes_to_the_sheet_the_table_starts_on(cx: &mut TestAppContext) {
    setup(cx);
    // A heading, then a table whose row after the header row has two lines.
    let mut blocks = paragraphs(8);
    blocks.push(Block::with_text(BlockKind::heading(2), "Results"));
    blocks.push(table(
        true,
        &[
            vec![s("Name"), s("Value")],
            vec![s("First\nits second line"), s("1")],
            vec![s("Second"), s("2")],
        ],
    ));
    blocks.push(p("After the table."));
    let (editor, cx) = open(paged(blocks.clone()), EditorConfig::full(), cx);
    // Where the heading ends on its sheet, the space between it and the
    // table, and what the table keeps together where it starts: the header
    // row and the row after it, and at the least the header and that row's
    // first line.
    let (heading_bottom, gap, whole, least) = laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let heading = lay.placed(8).unwrap();
        let placed = lay.placed(9).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        assert_eq!(sheets.page_at(placed.top), 0);
        let one_line = placed.layout.line_height + px(2. * TABLE_PAD_Y);
        (
            f32::from(heading.bottom() - sheets.text_top(0)),
            f32::from(placed.top - heading.bottom()),
            f32::from(table.rows[0].height + table.rows[1].height),
            f32::from(table.rows[0].height + one_line),
        )
    });
    // The text area ends under the heading with room for the header and the
    // first line of the row after it, and not for that whole row: the
    // heading goes to the next sheet with the table, where the row is
    // whole.
    let room = (least + whole) / 2.;
    let document = with_text_height(blocks, heading_bottom + gap + room);
    editor.update(cx, |editor, cx| editor.set_document(document, cx));
    cx.run_until_parked();
    laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let heading = lay.placed(8).unwrap();
        let placed = lay.placed(9).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        let page = sheets.page_at(placed.band_top(0));
        assert_eq!(page, 1, "the table starts on the next sheet");
        assert_eq!(
            sheets.page_at(heading.top),
            page,
            "the heading is left alone at the foot of the sheet before"
        );
        assert!(close(heading.top, sheets.text_top(page)));
        for band in 0..table.rows[1].bands.end as usize {
            assert_eq!(sheets.page_at(placed.band_top(band)), page, "band {band}");
        }
        // The paragraph before it stays where it was.
        assert_eq!(sheets.page_at(lay.placed(7).unwrap().top), 0);
    });
}

#[gpui::test]
fn a_header_taller_than_a_sheet_starts_where_it_falls_and_is_not_repeated(cx: &mut TestAppContext) {
    setup(cx);
    let mut blocks = paragraphs(8);
    let mut rows = vec![vec![lines("Head", 30), s("Value")]];
    rows.extend((1..=3).map(|row| vec![format!("Item {row}"), format!("{row}")]));
    blocks.push(table(true, &rows));
    blocks.push(p("After the table."));
    let (editor, cx) = open(paged(blocks), EditorConfig::full(), cx);
    laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let before = lay.placed(7).unwrap();
        let placed = lay.placed(8).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        assert!(table.header_height() > sheets.geometry.content_height);
        // It starts on the sheet of the paragraph before it, right under it.
        let page = sheets.page_at(before.top);
        assert_eq!(sheets.page_at(placed.band_top(0)), page);
        assert!(placed.top < before.bottom() + px(30.));
        // Its header breaks between its lines like any tall row, and is
        // drawn nowhere again.
        assert!(placed.segments().len() >= 2);
        assert!(placed.header_copies().is_empty());
        assert!(
            placed
                .segments()
                .iter()
                .all(|segment| segment.header.is_none())
        );
        assert_lines_on_their_sheets(lay, 8);
    });
    let pages = pages_of(&editor, cx);
    let heads: Vec<usize> = pages
        .iter()
        .map(|page| {
            rows_of(page)
                .iter()
                .filter(|row| row.text == "Head 1")
                .count()
        })
        .collect();
    assert_eq!(heads.iter().sum::<usize>(), 1, "{heads:?}");
}

#[gpui::test]
fn a_header_taller_than_a_sheet_near_the_foot_of_one_is_on_paper_where_page_view_has_it(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let mut rows = vec![vec![lines("Head", 30), s("Value")]];
    rows.extend((1..=3).map(|row| vec![format!("Item {row}"), format!("{row}")]));
    let mut blocks = paragraphs(8);
    blocks.push(table(true, &rows));
    blocks.push(p("After the table."));
    let (editor, cx) = open(paged(blocks.clone()), EditorConfig::full(), cx);
    // Where the table comes on its sheet, and what the first line of its
    // header takes there: its paddings and the room of the rule.
    let (start, first_line) = laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let placed = lay.placed(8).unwrap();
        assert_eq!(sheets.page_at(placed.top), 0);
        (
            f32::from(placed.top - sheets.text_top(0)),
            f32::from(placed.layout.line_height) + 2. * TABLE_PAD_Y + TABLE_HEADER_RULE,
        )
    });
    // The text area ends there with a point and a half too little for that
    // line (the table starts on the next sheet), with room for it and no
    // more (one line of the header on the first sheet), and with room for
    // two.
    let line_height = first_line - 2. * TABLE_PAD_Y - TABLE_HEADER_RULE;
    for (room, first_page, lines_there) in [
        (first_line - 1.5, 1, None),
        (first_line + 0.5, 0, Some(1)),
        (first_line + line_height + 0.5, 0, Some(2)),
    ] {
        let document = with_text_height(blocks.clone(), start + room);
        let bottom_margin = document.settings().page.margins.bottom;
        editor.update(cx, |editor, cx| editor.set_document(document, cx));
        cx.run_until_parked();
        let document = editor.read_with(cx, |editor, _| editor.document().clone());
        let page_view = laid_out(&editor, cx, |lay| {
            let sheets = Sheets::of(lay);
            let placed = lay.placed(8).unwrap();
            // Its first line is on the sheet its box starts on.
            assert_eq!(sheets.page_at(placed.top), first_page, "room {room}");
            assert_eq!(
                sheets.page_at(placed.band_top(0)),
                first_page,
                "room {room}"
            );
            assert_eq!(placed.row_page(0), first_page, "room {room}");
            if let Some(count) = lines_there {
                let on_first = (0..placed.layout.band_count())
                    .take_while(|band| sheets.page_at(placed.band_top(*band)) == first_page)
                    .count();
                assert_eq!(on_first, count, "room {room}");
            } else {
                assert!(
                    close(placed.top, sheets.text_top(first_page)),
                    "room {room}"
                );
            }
            assert_lines_on_their_sheets(lay, 8);
            page_view_text(lay, &document)
        });
        // On paper, every line where page view has it, inside the text
        // area.
        let pages = pages_of(&editor, cx);
        let paper = paper_text(&pages);
        for (number, text, baseline) in &paper {
            let height = pages[*number].height;
            assert!(
                *baseline > MARGIN && *baseline < height - bottom_margin,
                "room {room}: {text:?} at {baseline} on page {number}"
            );
        }
        assert!(
            paper
                .iter()
                .any(|(number, text, _)| *number == first_page && text == "Head 1"),
            "room {room}"
        );
        assert_paper_is_page_view(paper, page_view);
    }
}

#[gpui::test]
fn a_first_row_taller_than_a_sheet_does_not_leave_a_sheet_empty(cx: &mut TestAppContext) {
    setup(cx);
    let mut blocks = paragraphs(8);
    let mut rows = vec![vec![lines("Line", 40), s("x")]];
    rows.extend((1..=2).map(|row| vec![format!("Item {row}"), format!("{row}")]));
    blocks.push(table(false, &rows));
    let (editor, cx) = open(paged(blocks), EditorConfig::full(), cx);
    laid_out(&editor, cx, |lay| {
        let sheets = Sheets::of(lay);
        let before = lay.placed(7).unwrap();
        let placed = lay.placed(8).unwrap();
        let line_height = placed.layout.line_height;
        // The table starts under the paragraphs, on their sheet, and fills
        // it to its foot.
        let page = sheets.page_at(before.top);
        assert_eq!(page, 0);
        assert_eq!(sheets.page_at(placed.band_top(0)), 0);
        assert!(placed.top < before.bottom() + px(30.));
        let on_first = (0..placed.layout.band_count())
            .take_while(|band| sheets.page_at(placed.band_top(*band)) == 0)
            .count();
        assert!(on_first > 5, "{on_first}");
        let foot = placed.band_top(on_first - 1) + line_height + px(TABLE_PAD_Y);
        assert!(foot <= sheets.text_bottom(0) + px(EPS));
        assert!(foot + line_height > sheets.text_bottom(0));
        assert_lines_on_their_sheets(lay, 8);
    });
    // No sheet without text.
    let pages = pages_of(&editor, cx);
    for (number, page) in pages.iter().enumerate() {
        assert!(!rows_of(page).is_empty(), "page {number} is empty");
    }
}

// --- Writing, previews, shaping -----------------------------------------------

#[gpui::test]
fn writing_in_the_lowest_line_of_a_table_that_ends_the_document_keeps_room_under_it(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let mut blocks: Vec<Block> = super::layout::book(200).blocks().to_vec();
    // The lowest line is the third of the first cell of the last row; the
    // last row of the block is the one line of the cell beside it.
    blocks.push(table(
        false,
        &[vec![s("a"), s("b")], vec![lines("Lowest", 3), s("z")]],
    ));
    let (editor, cx) = open(flowing(blocks), EditorConfig::full(), cx);
    let (index, end) = editor.read_with(cx, |editor, _| {
        let index = editor.document().block_count() - 1;
        let cell = editor.document().blocks()[index]
            .cell_range(Cell::new(1, 0))
            .unwrap();
        (index, cell.end)
    });
    let room = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            let viewport = editor.viewport_bounds().unwrap();
            let caret = editor.caret_bounds().unwrap();
            (viewport.bottom() - caret.bottom()) / viewport.size.height
        })
    };
    editor.update(cx, |editor, cx| {
        editor.edit(|state| state.set_caret(Position::new(index, end)), cx)
    });
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        let layout = editor
            .with_layout(|lay| lay.placed(index).unwrap().layout)
            .unwrap();
        let row = layout.row_for_caret(end, false);
        assert_eq!(
            layout.band_of(row) + 1,
            layout.band_count(),
            "the lowest line"
        );
        assert!(row + 1 < layout.rows.len(), "not the block's last row");
    });
    // Typing there lifts the line, as on the last line of any document.
    cx.simulate_input("More ");
    let after_typing = room(cx);
    assert!((0.29..0.36).contains(&after_typing), "{after_typing}");
    cx.simulate_input("words");
    let still = room(cx);
    assert!((0.29..0.36).contains(&still), "{still}");
}

#[gpui::test]
fn the_table_preview_moves_the_text_and_touches_nothing(cx: &mut TestAppContext) {
    setup(cx);
    let long =
        "A sentence long enough to wrap in half of the column, and again, and again once more.";
    let rows = vec![vec![s(long), s("b")], vec![s("c"), s("d")]];
    let document = flowing(vec![p("Before."), table(false, &rows), p("After.")]);
    let (editor, cx) = open(document, EditorConfig::full(), cx);
    let id = editor.read_with(cx, |editor, _| editor.document().blocks()[1].id());
    // What the table and the text after it are now.
    let look = |editor: &Entity<Editor>, cx: &mut VisualTestContext| {
        laid_out(editor, cx, |lay| {
            let width = lay.env().column_width;
            let placed = lay.placed(1).unwrap();
            let table = placed.layout.table.as_ref().unwrap();
            let first = table.edges[1] / width;
            (lay.placed(2).unwrap().top, table.rows[0].bands.end, first)
        })
    };
    let untouched = |editor: &Entity<Editor>, cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            let state = editor.state();
            let blocks = editor.document().blocks();
            (
                state.revision(),
                state.can_undo(),
                blocks
                    .iter()
                    .map(|block| block.revision())
                    .collect::<Vec<_>>(),
                blocks[1].text().to_string(),
                blocks[1].as_table().cloned(),
            )
        })
    };
    let before = look(&editor, cx);
    let state = untouched(&editor, cx);
    assert!((before.2 - 0.5).abs() < 0.001);
    let preview = |widths: Option<Vec<u16>>, cx: &mut VisualTestContext| {
        editor.update(cx, |editor, cx| {
            let document = editor.document().clone();
            editor
                .layout
                .borrow_mut()
                .set_table_preview(widths.map(|widths| (id, widths.into())), &document);
            cx.notify();
        });
        cx.run_until_parked();
    };
    // A wide first column: the long text takes fewer lines, and what is
    // below the table comes up.
    preview(Some(vec![850, 150]), cx);
    let wide = look(&editor, cx);
    assert!((wide.2 - 0.85).abs() < 0.001, "{wide:?}");
    assert!(
        wide.1 < before.1 && wide.0 < before.0,
        "{wide:?} {before:?}"
    );
    // A narrow one: more lines, and it goes down.
    preview(Some(vec![200, 800]), cx);
    let narrow = look(&editor, cx);
    assert!((narrow.2 - 0.2).abs() < 0.001, "{narrow:?}");
    assert!(
        narrow.1 > before.1 && narrow.0 > before.0,
        "{narrow:?} {before:?}"
    );
    // The document knows nothing of it: no edit, no undo step, no widths.
    assert_eq!(untouched(&editor, cx), state);
    assert!(!editor.read_with(cx, |editor, _| {
        editor.document().blocks()[1]
            .as_table()
            .unwrap()
            .widths_set()
    }));
    // Ended, it is as it was.
    preview(None, cx);
    assert_eq!(look(&editor, cx), before);
    assert_eq!(untouched(&editor, cx), state);
}

#[gpui::test]
fn typing_in_a_cell_shapes_only_that_cell(cx: &mut TestAppContext) {
    setup(cx);
    let rows: Vec<Vec<String>> = (0..3)
        .map(|row| {
            (0..3)
                .map(|column| format!("Cell {row} {column}"))
                .collect()
        })
        .collect();
    let blocks = vec![p("Before."), table(true, &rows), p("After.")];
    let (editor, cx) = open(flowing(blocks), EditorConfig::full(), cx);
    let end = editor.read_with(cx, |editor, _| {
        editor.document().blocks()[1]
            .cell_range(Cell::new(1, 1))
            .unwrap()
            .end
    });
    editor.update(cx, |editor, cx| {
        editor.finish_layout(cx);
        editor.edit(|state| state.set_caret(Position::new(1, end)), cx);
    });
    cx.run_until_parked();
    let shaped = || SHAPED_CELLS.with(|count| count.get());
    let start = shaped();
    cx.simulate_input("x");
    cx.run_until_parked();
    editor.update(cx, |editor, cx| editor.finish_layout(cx));
    assert_eq!(shaped() - start, 1, "one cell shaped for one letter");
    // Words enough to wrap the cell onto more lines make its row taller:
    // still that cell alone, once a key (the test types a key a letter).
    let start = shaped();
    let words = " and many more words in the middle cell";
    cx.simulate_input(words);
    cx.run_until_parked();
    editor.update(cx, |editor, cx| editor.finish_layout(cx));
    assert_eq!(shaped() - start, words.chars().count());
    laid_out(&editor, cx, |lay| {
        let placed = lay.placed(1).unwrap();
        let table = placed.layout.table.as_ref().unwrap();
        assert!(table.cells[4].rows.len() >= 2);
        assert!(table.rows[1].bands.end - table.rows[1].bands.start >= 2);
    });
    assert!(editor.read_with(cx, |editor, _| {
        editor.document().blocks()[1]
            .cell_content(Cell::new(1, 1))
            .unwrap()
            .text()
            .ends_with("middle cell")
    }));
}

#[gpui::test]
fn twenty_columns_in_a_narrow_window_still_wrap(cx: &mut TestAppContext) {
    setup(cx);
    let rows: Vec<Vec<String>> = (0..2)
        .map(|row| {
            (0..20)
                .map(|column| format!("Word{row}{column} more"))
                .collect()
        })
        .collect();
    let (editor, cx) = open(
        flowing(vec![table(true, &rows), p("After.")]),
        EditorConfig::full(),
        cx,
    );
    cx.simulate_resize(size(px(320.), px(600.)));
    cx.run_until_parked();
    let block = editor.read_with(cx, |editor, _| editor.document().blocks()[0].clone());
    laid_out(&editor, cx, |lay| {
        let width = lay.env().column_width;
        assert!(width < px(320.), "{width:?}");
        let placed = lay.placed(0).unwrap();
        let layout = &placed.layout;
        let table = layout.table.as_ref().unwrap();
        assert_eq!(table.edges.len(), 21);
        assert!(table.edges.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(*table.edges.last().unwrap(), width);
        for ((_, range), cell) in block.cells().zip(&table.cells) {
            let column = usize::from(cell.column);
            assert!(cell.width >= px(1.));
            let rows = &layout.rows[cell.rows.clone()];
            // Every cell wraps, a glyph a line where its column is
            // narrower than a glyph, and each line holds some of its text.
            assert!(rows.len() >= 2, "{cell:?}");
            assert_eq!(rows[0].range.start, range.start);
            assert_eq!(rows[rows.len() - 1].range.end, range.end);
            for pair in rows.windows(2) {
                assert_eq!(pair[0].range.end, pair[1].range.start);
                assert!(pair[0].y < pair[1].y);
            }
            assert!(rows.iter().all(|row| !row.range.is_empty()));
            for row in rows {
                assert!(row.dx >= table.edges[column] && row.dx < table.edges[column + 1]);
            }
        }
        // And the text after it is below it.
        assert!(lay.placed(1).unwrap().top >= placed.bottom());
    });
}

// --- Paper ----------------------------------------------------------------------

/// One rectangle of a sheet: (sheet, x, y, width, height) in the sheet's
/// points.
type SheetRect = (usize, f32, f32, f32, f32);

fn same_rect(a: &SheetRect, b: &SheetRect) -> bool {
    a.0 == b.0
        && (a.1 - b.1).abs() <= 1.
        && (a.2 - b.2).abs() <= 1.
        && (a.3 - b.3).abs() <= 1.
        && (a.4 - b.4).abs() <= 1.
}

#[gpui::test]
fn a_printed_table_is_page_views_table(cx: &mut TestAppContext) {
    setup(cx);
    // A header that repeats, rows of several lines, a row broken over two
    // sheets, columns of every alignment.
    let mut rows = vec![vec![s("Name"), s("Kind"), s("Amount")]];
    for row in 1..=40 {
        let lines_of_note = 1 + row % 3;
        rows.push(vec![
            format!("Item {row}"),
            lines(&format!("Note {row}"), lines_of_note),
            format!("{}", row * 7),
        ]);
    }
    rows.push(vec![s("Tall"), lines("Long", 30), s("0")]);
    let aligned = Table::new(3, true)
        .with_align(1, Alignment::Center)
        .with_align(2, Alignment::Right)
        .with_widths(Some(&[300, 450, 250]));
    let mut blocks = paragraphs(5);
    blocks.push(table_of(aligned, &rows));
    blocks.extend(paragraphs(3));
    let (editor, cx) = open(paged(blocks), EditorConfig::full(), cx);
    cx.simulate_resize(size(px(1200.), px(1000.)));
    cx.run_until_parked();

    // Page view's text: every row of every block on its sheet, and the
    // header's rows again where a copy stands, against paper's.
    let document = editor.read_with(cx, |editor, _| editor.document().clone());
    let (page_view, sheets, table_top) = laid_out(&editor, cx, |lay| {
        let rows = page_view_text(lay, &document);
        let table = lay.placed(5).unwrap();
        assert!(table.header_copies().len() >= 2);
        (rows, Sheets::of(lay), table.top)
    });
    let pages = pages_of(&editor, cx);
    assert_paper_is_page_view(paper_text(&pages), page_view);
    // Every page of the table after its first starts with the header.
    let first_page = sheets.page_at(table_top);
    for (number, page) in pages.iter().enumerate().skip(first_page + 1) {
        let texts: Vec<&str> = rows_of(page)
            .iter()
            .take(3)
            .map(|row| row.text.as_str())
            .collect();
        if texts.contains(&"Paragraph 0") {
            break;
        }
        assert_eq!(texts, ["Name", "Kind", "Amount"], "page {number}");
    }

    // The grid: what page view paints behind the text, sheet by sheet,
    // against what paper has.
    scroll_to(&editor, cx, table_top - px(50.));
    let screen: Vec<SheetRect> = editor.update(cx, |editor, _| {
        let view = editor.with_layout(|lay| lay.view()).unwrap();
        editor
            .painted_back
            .iter()
            .map(|bounds: &Bounds<Pixels>| {
                let x = view.layout_x(bounds.left()) + sheets.geometry.margin_left;
                let y = view.layout_y(bounds.top());
                let (width, height) = (
                    bounds.size.width / view.zoom,
                    bounds.size.height / view.zoom,
                );
                let page = sheets.page_at(y + height / 2.);
                (
                    page,
                    f32::from(x),
                    f32::from(y - sheets.top(page)),
                    f32::from(width),
                    f32::from(height),
                )
            })
            .collect()
    });
    let paper: Vec<SheetRect> = pages
        .iter()
        .enumerate()
        .flat_map(|(number, page)| {
            rects_of(page)
                .into_iter()
                .map(move |rect| (number, rect.x, rect.y, rect.width, rect.height))
        })
        .collect();
    assert!(paper.len() > 100, "{}", paper.len());
    let mut unmatched = screen.clone();
    for rect in &paper {
        let at = unmatched
            .iter()
            .position(|other| same_rect(rect, other))
            .unwrap_or_else(|| panic!("{rect:?} on paper is not in page view"));
        unmatched.remove(at);
    }
    assert!(unmatched.is_empty(), "page view has more: {unmatched:?}");
    // The copies have their tint on paper.
    let tint = on_paper(
        Theme::paper(ResolvedFonts::unresolved())
            .colors
            .table_header,
    );
    let tinted = pages
        .iter()
        .filter(|page| rects_of(page).iter().any(|rect| rect.fill == Some(tint)))
        .count();
    assert!(tinted >= 3, "{tinted}");
}
