# Tables in the text: design

A writer asked for tables: "I want to add the possibility to have tables in the text,
currently I can't." Today the nearest thing is what the Markdown importer makes of a GitHub
table: a code block holding the table as aligned text, with a warning
(`crates/innerword-export/src/import/markdown.rs:53`, `:988`, `:1730`;
`ImportWarningKind::Table`, `crates/innerword-export/src/import/mod.rs:132`).

With this feature a document holds **tables**: a grid of cells in the column of text, each
cell holding a line or a few lines of formatted text, an optional header row (drawn again
at the top of every later sheet the table runs onto), an alignment per column and column
widths the writer sets by dragging a column border or with a command. A table is made from
the insert menu, the palette, the menu bar, by pasting cells copied from a spreadsheet, by
an agent's Markdown and by an answer of the assistant; it is written to Markdown as a
GitHub table, to DOCX as a Word table, to plain text as tab-separated rows, and to paper as
page view shows it.

This is the design as revised after a review against the code and the user's answers to
the questions of its first version (section 10).

What does not change: the product rules of CLAUDE.md (keyboard and mouse are equals, few
menus in the window, one source of truth for shortcuts, never lose text); a document is an
ordered list of blocks; the store reads no document; agents and the assistant read and
write Markdown.

The scope is GitHub's table (GFM): cells hold inline text only. That is what Markdown can
carry, which is how agents and the assistant see a document, so everything a table can
hold survives the round trip through them. Lists, headings, images, code blocks and tables
inside a cell are not in this version (section 7).

This is a design for several builders working in sequence and in parallel (section 8).

## Decisions at a glance

| # | Question | Decision |
|---|---|---|
| 1 | How a table is represented | **One block per table**: `BlockKind::Table(Table)`. The block's text holds every cell in reading order, cells of a row separated by U+001F (unit separator), rows by U+001E (record separator); the formatting and comment anchors of the cells are the block's runs. Every invariant of a table is an invariant of one block (section 1). |
| 2 | What `Table` holds | Each column's alignment (left, centre or right), the column widths when the writer set them (thousandths of the table's width, summing to 1000; none set means equal shares) and whether the first row is a header row. The number of rows is in the text. |
| 3 | Stored form | Document format **version 3**, written only when a table is present (as version 2 is only when an image is). On disk a table is structured JSON, `"rows": [[{"text", "runs"}, ...], ...]`: the separators are an in-memory detail and never reach a file. |
| 4 | Older versions | A library takes **schema 6** lazily, in the transaction of the first content that holds a table (as whiteboards take 5), so 0.12 refuses a library with a table instead of showing its JSON as text. The live channel goes to **protocol 5**. |
| 5 | Width | Always the full width of the text column. A table starts with equal columns and no widths stored. **Dragging a column border** (a resize cursor over the border, a preview while it moves, one undo step on release, `escape` to give up) or "Wider Column" / "Narrower Column" from the keyboard stores widths; "Equal Column Widths" goes back. DOCX writes them; Markdown has no place for them (dropped when written, equal when read); agents see them only in the stored JSON and cannot set them (4.11). |
| 6 | Header row | On by default. Drawn with a tint and a heavier rule under it; its text is not drawn bold (bold is an attribute the writer sets, and the exports would disagree with the screen). |
| 7 | Keys | **No new default key.** In a table `tab` / `shift-tab` go to the next / previous cell (`tab` in the last cell adds a row), `alt-up` / `alt-down` move rows, `cmd-enter` makes a paragraph below the table, and the alignment keys align columns: the commands that have those keys do the table's thing in a table, as `cmd-shift-.` is "Larger text or image" today. Their titles say both. |
| 8 | Enter | A line break inside the cell (Word, Pages and Google Docs do the same). `shift-enter` too. |
| 9 | Deleting | **Text deletion never changes the shape of a table.** Backspace at a cell's start and Delete at its end do nothing; a selection with an end inside the table clears the cells it covers. A table is removed only by "Delete table" or by a selection that covers it from outside (both ends outside it; an end at the table's very start counts as before it and one at its very end as after it, so Select All and Delete empty a document that begins or ends with a table, 3.4). |
| 10 | Selection across cells | Both ends in one table, in different cells: the rectangle of cells between them, each cell whole. One end outside: the whole rows from the inside end's row to the table's edge. Formatting, comments, copy and clearing work cell by cell. |
| 11 | Clipboard | Copy of cells is a table fragment (with the cells as tab-separated rows as its text for other apps). Pasting a table fragment or tab-separated text into a cell fills the grid from that cell and grows rows and columns as needed: nothing pasted is dropped. |
| 12 | Commands | 15 new commands, all without a default key, in a palette category "Table", the menu bar (Insert > Table, Format > Table), the text's context menu (a Table submenu), the format menu (`cmd-.`) and a status bar item "Table" with the same menu. Outside a table those that need one say "Put the caret in a table first." |
| 13 | Page view and paper | A table row moves to the next sheet whole when it fits on one; a row taller than a sheet breaks between its lines. **The header row is drawn again at the top of every later sheet** the table runs onto, in page view, in print and in the PDF export: a picture of the header, never a place for the caret (a click on it goes to the row below it); not repeated when it is taller than a third of the sheet's text area (4.10). Paper is what page view shows. |
| 14 | Agents | Markdown in and out as GFM tables. `edit` works inside a cell and refuses a text that touches a table and is not inside one cell (across cells, into a table, out of one), except a whole table given as Markdown. No new tool. |
| 15 | Flat text | A table read as one string is the same everywhere (the library's search, agents' matching, the plain text agents read, the plain-text export, the clipboard's text): a tab between cells, a line break between rows, a space for a line break inside a cell, as many bytes as the block's text (1.3). |
| 16 | Not wanted | The input rule that would make a table of a typed line of pipes and Enter (the user's answer, section 10). |
| 17 | Stages | 1: the model (core). Then in parallel: 2a the editing engine (core), 2b export and import, 2c the store, 2d layout, painting and paper (editor). Then 3a interaction (editor) beside 3b agents. Then 4a tools, 4b spelling, 4c Vim, 4d comments in parallel. 5: the app and CLAUDE.md (section 8). |

## 1. The representation

### 1.1 What was weighed

Three forms were considered.

1. **One block per table**, the cells in the block's text. Chosen.
2. **One block per cell**, with a table id and a cell address on each. Rejected: placement
   stacks block boxes one under the other (`place_flow` and `place_paged`,
   `crates/innerword-editor/src/layout/pages.rs:202` and `:219`, each block starting where
   `Previous` ended); cells side by side would need a second axis in every consumer of
   `Placed` (`layout/mod.rs:1435`). "The block above" would mean the cell to the left, and
   every block command (move, convert, indent, delete, duplicate, drag) would have to learn
   grids.
3. **One block per table row**, the cells of the row in its text. Considered seriously:
   pagination by row and a layout cached per row would come free. Rejected because the
   invariants of a table would span blocks: that every row has the table's number of
   columns, that two tables next to each other stay two, that the column widths and the
   header flag are the same on each row. `EditorState::debug_check_local`
   (`crates/innerword-core/src/editor/mod.rs:598`) checks only the blocks around a splice,
   and `Block::check` (`crates/innerword-core/src/block.rs:1028`) sees one block. Every
   block command (move up past a table, paste between two rows, merge with the next block,
   convert, delete a range that ends inside a table) and every reader of blocks (the three
   exporters, the agents' rewrite, the assistant's apply, the importer, the version preview)
   would have to group runs of row blocks into tables. What form 3 gives (rows paged
   separately, unchanged rows not shaped again) is had inside form 1 (sections 4.2, 4.3).

### 1.2 One block per table

A table is a block of kind `BlockKind::Table(Table)` (`block.rs:330`). Its text holds the
cells in reading order, row by row; between two cells of a row stands U+001F, between two
rows U+001E. A table of two rows and two columns holding "Item", "Price", "Ink", "12" has
the text `Item\u{1F}Price\u{1E}Ink\u{1F}12`. Its runs (`Block::runs`) carry the formatting,
links and comment anchors of the cells' text as they do for a paragraph; a separator byte
carries no formatting and no comment.

What that gives, with the code it rests on:

- **Every invariant is a block's own.** `Block::check` and `Block::repair`
  (`block.rs:1028`, `:993`) see the whole table; `debug_check_local` checks it after every
  edit that touches it.
- **Undo is unchanged.** An edit is a splice of whole blocks (`Op::Splice`,
  `crates/innerword-core/src/history.rs`; `EditorState::update_block`,
  `editor/mod.rs:695`). Consecutive edits of one block keep one old copy per transaction
  (`push_op`, `history.rs:121`).
- **Block commands treat the table as one thing**: move, duplicate, delete, drag between
  blocks (`move_block_to`, `editor/blocks.rs:662`), Vim's linewise operations over a
  range that runs past the table on both sides (inside a table Vim's lines are the cells'
  lines, 3.10). Readers that walk blocks (the exporters, the agents' `rewrite_blocks`,
  `crates/innerword-agent/src/rewrite.rs:190`, the assistant's `insert_fragment`,
  `crates/innerword-app/src/assistant/apply.rs:235`, the version preview) meet one item.
- **Positions, runs, comments, find and spelling keep their per-block meaning.** A
  position in a cell is `Position { block, offset }` (`position.rs`); a comment over two
  cells is two ranges in one block, which `Document::all_comment_ranges`
  (`document.rs:599`) already reports.
- **Nothing outside a table can make a separator.** `text::normalize_input`
  (`crates/innerword-core/src/text.rs:232`) removes every control character but `\n` and
  `\t` from typed text, pasted text, the clipboard, the importer's text and agents' text
  (`normalize_char`, `text.rs:264`). So the only code that writes a separator is the
  table's own; `Block::repair` (which rebuilds text through `normalize_char` and would
  drop them) and `Block::check` (which holds text to `is_normalized`, `text.rs:274`) learn
  the one exception.
- **The caret crosses a cell edge as it crosses a block edge.** A control character is a
  grapheme cluster of its own (UAX #29, rules GB4 and GB5), so
  `text::prev_grapheme_boundary` (`text.rs:56`) steps over a separator in one step: Left
  at a cell's start goes to the end of the cell before, in one press.
- **Words never span cells.** Word segmentation breaks on both sides of a control character
  (UAX #29, WB999), so counts (`Stats::of_text`, `stats.rs:33`), spelling and word
  movement see the cells apart.
- **Find never matches across a cell edge**: the query is normalised (`search.rs`) and so
  holds no separator.

What it costs: a large table is one large block. Every keystroke in a cell clones the
block into the undo history (once per transaction) and lays the block out again (cells
whose text did not change are not shaped again, section 4.2). The limits of section 2.5
bound it, and stage 5 measures it (section 9, risk 4).

### 1.3 What a table is to code that reads text

Several readers take a block's text as text. **A table read as one string has one form
everywhere**, its *flat text*: U+001F reads as a tab, U+001E as a line break, and a soft
break inside a cell as a space. Each is one byte for one byte, so the flat text of a table
is exactly as long as the block's text and every offset maps one to one. A table's text
holds no tab (2.2), so a tab in the flat text is always a cell edge, and a line break
always a row edge: the flat text is tab-separated rows that a spreadsheet reads as cells.

| Reader | What a table is there |
|---|---|
| `Document::plain_text` (`document.rs:426`: the library's search index, agents' matching `Flat`, `crates/innerword-agent/src/matching.rs:27`) and `Document::text_in` (`document.rs:351`) | The flat text, so `flat_offset` (`document.rs:404`) and agents' `Flat::position` stay exact. |
| `Fragment::to_plain_text` (`fragment.rs:72`: the clipboard's text for other apps), the plain-text export (`crates/innerword-export/src/plain.rs`) and through it **the plain text agents read** (`innerword get --format text`, `read_document` as text: `render`, `crates/innerword-agent/src/write_text.rs:46`, runs the plain-text exporter) | The flat text, character for character. CLAUDE.md's rule "the plain text an agent reads is the text that is matched" holds for tables because the exporter and `Document::plain_text` write a table the same way, not by a second rule (a test of stage 3b holds the two equal, 6.6). The one place a line break inside a cell is written as a line break is where a format has one of its own: `<br>` in Markdown, `w:br` in a DOCX, `\n` in the stored JSON. |
| `Stats::of_text` (`stats.rs:33`) | Separators are not characters. The change is in `of_text` itself: no other text holds a separator, so its other callers count as before. A table counts as one paragraph, as a code block of many lines does. |
| `Document::title` (`document.rs:449`) | A table never gives the title: a document whose first text is a table takes its title from the first heading or line after it. |
| `text::line_start` / `line_end` (`text.rs:218`, `:224`) and `Block::line_range` (`block.rs:753`) | A separator is a line edge as `\n` is: Home and End, `ctrl-a` / `ctrl-e`, the inline input rules (which look back to the line's start), the line deletes and Vim's `0` / `$` stay inside the cell. |
| `text::char_class` (`text.rs:287`) | A separator is `Space`: smart quotes open after a cell edge, undo groups break there. (`char::is_whitespace` is false for U+001E and U+001F; they are not White_Space.) |
| The spell checker's `checkable_text` (`crates/innerword-spell/src/text.rs:17`) | Each separator becomes `\n`, which keeps the offsets and keeps the cells apart for the system checker and for `piece_end`. |

## 2. The model and its stored form

### 2.1 Types (`innerword-core`, a new `src/table.rs`, re-exported)

```rust
/// Between two cells of a row in a table's text.
pub const CELL_END: char = '\u{1F}';
/// Between two rows in a table's text.
pub const ROW_END: char = '\u{1E}';

pub const MAX_COLUMNS: usize = 20;
pub const MAX_ROWS: usize = 1_000;
/// The narrowest a column can be, in thousandths of the table's width.
pub const MIN_COLUMN_WIDTH: u16 = 25;
/// What "Wider column" and "Narrower column" move, in thousandths.
pub const COLUMN_WIDTH_STEP: u16 = 50;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Table {
    /// Each column's alignment: Left, Center or Right; never Justify (as an
    /// image's). Its length is the number of columns.
    aligns: Vec<Alignment>,
    /// The widths the writer set, one per column, in thousandths of the
    /// table's width, summing to 1000. `None`: no width set, every column an
    /// equal share; what every new table has.
    widths: Option<Box<[u16]>>,
    header: bool,
}

impl Table {
    /// The widths in force: the ones set, or equal shares (1000 / n each,
    /// the remainder to the last column). The one answer the layout, the
    /// DOCX writer and the shape commands use.
    pub fn widths(&self) -> Cow<'_, [u16]>;
    /// Whether the writer set the widths.
    pub fn widths_set(&self) -> bool;
}

/// A cell's place: row and column from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Cell { pub row: usize, pub column: usize }

/// A rectangle of cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellRect { pub rows: Range<usize>, pub columns: Range<usize> }
```

On `BlockKind` (`block.rs:330`): the variant `Table(Table)`, `is_table()`, `table()`,
`name()` "table" (`block.rs:441`), `same_type` (`:429`) true for two tables, `is_void()`
false. A new `BlockKind::stands_apart()` is true for void blocks and tables: the blocks
that are never merged with a neighbour, never split and never sliced by bytes. Every place
of the engine that merges, splits or slices a block asks it; section 2.7 lists each one
and what it does with a table.

On `Block`: `Block::table(rows, columns, header)` (empty cells, no widths set),
`as_table()`, `row_count()`, `cell_at(offset) -> Option<(Cell, Range<usize>)>`,
`cell_range(Cell)`, `cells()`, `cell_pieces(range) -> Vec<Range<usize>>` (the part of each
cell a byte range covers, in reading order, never a separator), and the shape changes,
each of which rebuilds text and runs together so they cannot disagree: `insert_rows`,
`remove_rows`, `insert_columns`, `remove_columns`, `move_rows`, `set_column_widths`
(`Some(widths)` or `None` for equal shares), `set_column_align`, `set_header`,
`fill_cells` (a grid of fragments from a cell on, growing the table). The cell ranges are
computed from the text on demand (a scan of the block's bytes); a cache inside `Block` is
added only if stage 5's measurements ask for it.

These names are a proposal; the builder of stage 1 settles them and commits them first,
because stages 2a, 2b and 2d build on them.

### 2.2 Invariants, and where each is held

| Invariant | Held by |
|---|---|
| The text has `rows - 1` row separators and, in each row, one cell separator fewer than the table has columns; at least one row; 1 to `MAX_COLUMNS` columns. | `Block::check` (debug, after every edit); `Block::repair` (on reading); the shape methods of 2.1, the only writers of separators. |
| A separator carries default attributes: no formatting, no link, no comment. | `Block::check`; `Block::apply_attrs` (`block.rs:945`) leaves separator bytes alone on a table, so formatting a range across cells formats the cells and never the edges; `Block::insert` gives an inserted separator nothing (it never inserts one: 2.1). |
| A table's text holds no `\t`. A tab in text inserted into a cell becomes a space. | `Block::check`; `Block::insert` and `insert_content` (`block.rs:813`, `:833`) on a table. (So the tab of 1.3 always means a cell edge.) |
| Removing text never removes a separator. `Block::remove` (`block.rs:856`) on a table removes the text of the cells the range covers and keeps every separator in it. | `Block::remove` itself: it is the chokepoint every deletion goes through, so no path of the engine can merge two cells by mistake. |
| **Replacing text never moves text between cells.** `Block::replace_text` (`block.rs:872`) on a table, for a range that crosses a cell edge, replaces cell by cell when the new text lines up with the old character for character (a separator of the old text faces a character of the new one that is dropped: the tab or line break of the flat text, 1.3), each cell's characters keeping their attributes as today; otherwise it changes nothing. Today it would `remove` the range (which keeps the separators) and then `insert` the whole replacement at the start, piling every cell's text into the first cell (the review's B1). | `replace_text` itself, and `EditorState::replace_range` (`editor/search_cmds.rs:25`, which normalises the replacement at `:29`, dropping any separator) returns `false` when nothing changed; what each caller does with that `false`, and why no writer meets it, is 3.10's table "When `replace_range` says no". Callers that change text across cells with another length (Vim's case changes, where `ß` becomes `SS`) go cell by cell (`cell_pieces`, 2.1; 3.10). |
| A table's kind never changes and no other block becomes one: `set_kind` (`block.rs:779`) to or from a table does nothing. A table is never split, merged or sliced by bytes. | `set_kind` (refuses); `debug_assert!` in `split_off` (`:902`) of a table, `append` (`:921`) to or of a table and `insert_content` (`:833`) of a table into any block (a paragraph's content into a cell is what a paste does, 3.6); `slice` (`:928`) of a table gives a paragraph when the range lies in one cell and is never asked for more; every caller asks `stands_apart` first (2.7). |
| Widths, when set, are one per column, each at least `MIN_COLUMN_WIDTH`, summing to 1000. A shape change keeps the state: a table without widths stays without; with widths, a new column takes an equal share (1000 / n) and the others give way in proportion, a removed column's share goes to the others in proportion. Each column's alignment is Left, Center or Right. | `Block::check`; `set_column_widths` (rescales and rounds, the remainder to the last column); the shape methods; `repair`. |
| The block's own alignment is Left and its indent 0; its text size (`Block::text_size`) is the size of every cell. | `Block::check`; a `hold_table_invariants` beside `hold_image_invariants` (`block.rs:766`), called by `set_alignment`, `set_indent` and `set_text_size`. |
| **A table is never an empty block and never a blank line.** `Block::is_empty()` (`block.rs:689`) is false for a table, even a 1 x 1 table with an empty cell (whose text is `""`); a table whose cells are all empty is asked about with a new `Block::has_text()`. | `is_empty` itself, against the engine: without it Backspace below an empty 1 x 1 table would remove it as "an empty block above text" (`backspace_at_block_start`, `text_cmds.rs:563`), and the assistant's apply would replace it as an empty block (`apply.rs`, `replaces_empty`). And the exporters' own test, `is_blank_text` (`crates/innerword-export/src/common.rs:111`: not void, not code, `text().trim().is_empty()`), which would take an empty 1 x 1 table for a blank line: the Markdown and plain-text exports would leave it out, and an agent that writes back what it read would delete it. `is_blank_text` is false for a table (stage 2b). The agents' rewrite needs nothing: its `is_blank` (`rewrite.rs:140`) asks for `BlockKind::Paragraph` first. |

There is no invariant across blocks. In particular a table may be the last block of a
document: inserting one keeps a paragraph after it (3.9), `cmd-enter` in a table makes one
(3.2), and the image, which may also be last, is the precedent.

### 2.3 JSON: version 3

```json
{ "id": 9, "type": "table", "header": true,
  "columns": [{ "width": 600 }, { "width": 400, "align": "right" }],
  "rows": [
    [{ "text": "Item" }, { "text": "Price" }],
    [{ "text": "Ink", "runs": [{ "len": 3, "bold": true }] }, { "text": "12" }]
  ] }
```

- `rows` is an array of rows, each an array of cells; a cell has `text` and `runs` as a
  block has them (`serial.rs:1-35`), both omitted when empty (an empty cell is `{}`). A
  soft break in a cell is `\n` in its `text`. `size` is the table's text size, as on any
  block. `header` is omitted when false, `align` when left. `width` is written on every
  column when the widths are set and on none when they are not (`"columns": [{}, {"align":
  "right"}]`: equal shares). A table block has no `text`, `runs`, `align` or `indent` of
  its own.
- **Why not the in-memory text with the separators in it**: the file stays free of control
  characters (they would be `\u001f` escapes in every stored document and version, in the
  clipboard's metadata and in `innerword get --format json`), and the separators remain an
  implementation detail of `innerword-core` that a later version can change without a
  format change. A later cell property (a shading, a span) has a place to go.
- A document or fragment is written as version 3 only when it holds a table
  (`version_for`, `serial.rs:103`: 3 with a table, else 2 with an image, else 1). A build
  without tables refuses version 3 as "newer than this app supports", which is the point:
  it would read an unknown `type` as a paragraph (`parse_kind`) and `Block::repair` would
  drop the separators, running every cell into one line, and that would be saved.
- The token `"type":"table"` stands in the compact form exactly so, as the image's
  `"image":"<id>"` does (`serial.rs:49-52`): the store looks for it (2.6). A text that
  contains those characters is escaped (`\"type\":\"table\"`) and cannot be taken for it.
  The module documentation says the key and the value keep their spelling.
- The format names `"the-writer-document"` and `"the-writer-fragment"` stay as they are
  (CLAUDE.md, "Saved names keep their old spelling").

### 2.4 Reading leniently

Reading never fails because of a table and never drops a cell's text (product rule 4):

- `rows` missing or not an array: one row of empty cells.
- `columns` missing: as many columns as the longest row, no widths set. A `width` on no
  column: none set. On some columns only: the others get an equal share and all are
  rescaled. Widths that are not numbers, below the minimum or not summing to 1000:
  rescaled (`set_column_widths`).
- A row shorter than the others: padded with empty cells. A row longer than the columns:
  its extra cells' text is joined to its last cell with a space between. More than
  `MAX_COLUMNS` columns: the same, at column 20.
- A cell that is a string: its text. A cell's runs repaired as a block's are.
- A separator character inside a cell's text in the file (`\u001f` written by hand):
  dropped by `normalize_char` as any control character is.
- More than `MAX_ROWS` rows read: kept. The limit is on what the app and agents make
  (2.5), never on what is read.

### 2.5 Limits

20 columns and 1,000 rows. Word allows 63 columns; at 20 a column on A4 is 22 points wide,
which is already a column of single words. A table of 1,000 rows and 5 columns is 5,000
cells in one block; stage 5 measures typing in one (section 9, risk 4). "Insert row" past
1,000 rows, "Insert column" past 20 and `tab` in the last cell of a full table do nothing
and say why in a toast; a paste that would grow a table past a limit joins what does not
fit into the last row or column (2.4's rule) and says so; the Markdown importer keeps a
table past the limits as today's code block, with its warning.

### 2.6 Older and newer versions

| Who | Meets | What happens |
|---|---|---|
| This version | a library without a table | opens it as it is: schema 5 (or 4) stays until a table is written. |
| This version | the first document content that holds a table, written by `create_document` or `save_document` | the library takes schema 6 in the same transaction. |
| 0.12 (app or tool) | a library at schema 6 | refuses it ("This library was made by a newer version", `StoreError::SchemaTooNew`). |
| 0.12 app | a fragment of version 3 on the clipboard | reads the clipboard's text: the cells as tab-separated rows. |
| 0.12 app | a shortcuts file with the new commands | keeps the entries it does not know and writes them back (CLAUDE.md, "Storage"). |
| This tool | a 0.12 app open on the library | refused with exit code 5, "the app is a different version" (`Refusal::Protocol`). |
| 0.12 tool | this app open | the same, the other way. |

**Schema 6, lazily** (`crates/innerword-store/src/schema.rs`). A step `V6`, `SELECT 1;` like
`V3` and `V5` (`schema.rs:129-166`), that exists so that a version that does not know
tables refuses the library instead of opening a document as text (`load_document`,
`crates/innerword-app/src/document_io.rs`, shows content it cannot read as plain text and
keeps a version before saving over it: the writer would see JSON). It is taken in the
transaction of the first write of document content that holds the token
`"type":"table"`. Only two functions of the store write content they are handed:
`create_document` (`crates/innerword-store/src/documents.rs:374`, with an `INSERT` of its
own at `:388`; the app's new documents, the importer's and agents' alike; `insert_item`,
`:329`, is the `INSERT` of `create_page` and `create_board`, at `:652` and `:819`, so the
check sits in `create_document` itself, never in `insert_item`) and `save_document`
(`:443`, its two `UPDATE`s at `:481` and `:494`; every save of the app's autosave, its
flush, an agent's change and a restored version's content alike). Both write rows of kind
`text` only (`DocumentKind::Text`, stored as `'text'`, `documents.rs:45`; `save_document`
refuses another kind with `WrongKind`), so one helper called by those two looks for the
token, and **the content of a page or a whiteboard is never looked at**: a page's
manifest or a whiteboard's scene can hold the characters `"type":"table"` (a page's text,
a label) and must not move the schema; `create_page`, `save_page`, `create_board` and
`save_board` (`:639`, `:678`, `:804`, `:864`) do not call it. Every other write of content
copies content the store already holds, which held a table only if the library took the
step when it was first written: a version is always a copy of the document's stored row
(`insert_snapshot`, `crates/innerword-store/src/snapshots.rs:152`, `INSERT INTO snapshots
… SELECT … content FROM documents`; `create_snapshot` and `create_labeled_snapshot`,
`:197`, `:212`, take no content), and so are `duplicate_document` (`documents.rs:595`) and
a duplicated folder's documents (`crates/innerword-store/src/folders.rs:314`). None of them
looks. `take_steps_above_open` (`schema.rs:241`) becomes `take_steps_up_to(tx, target)`:
a whiteboard takes the library to 5 and no further, a table to 6. Without that, making a
whiteboard in this version would take a library to 6 and lock 0.12 out of a library with
no table in it. Why not an eager step at open, as images had (schema 3): a library nobody
made a table in stays readable by 0.12, which is what whiteboards chose for the same reason.

**Protocol 5** (`crates/innerword-agent/src/live/mod.rs:139`). A request carries Markdown,
and Markdown with a GitHub table means a table to this version and a code block with a
warning to 0.12. An app of 0.12 would take this tool's `append` with a table, keep a code
block and answer "done": the same reason version 2 was taken for pictures ("an app of
version 1 would have taken a request with a picture, kept the image as a link and
answered done"). With the number changed the two refuse each other whole. The cost is
small: the tool and the app ship together in one bundle.

### 2.7 Every merge, split and slice of the engine, and what it does with a table

`Block::append`, `split_off`, `insert_content` and `slice` are where two blocks become one
or one becomes two. The review found two callers the first version missed (the inline
paste and Turn Into over a selection), so this is the whole list, taken from the code
(`grep` for `.append(`, `.split_off(`, `insert_content(` and `.slice(` in
`crates/innerword-core/src`, tests left out). Stage 1 adds the `stands_apart` checks
(nothing can then merge into a table even before stage 2a) with the test
`no_merge_split_or_slice_reaches_into_a_table`, one case for each row below; stage 2a adds
the table's own paths.

| Caller | What it does today | With a table |
|---|---|---|
| `join` (`editor/clipboard.rs:16`, its `append` at `:33`), used by the multi-block paste | merges two neighbouring blocks unless one is void | asks `stands_apart` where it asks `is_void`: a table is never merged; an empty paragraph beside it gives way to it, as beside an image. |
| `paste_impl`'s inline path (`clipboard.rs:105-110`): one block that is not void goes into the caret's block with `insert_content` | would put a copied table (a fragment of one table block, 3.6) into a paragraph: its separators in a paragraph's text, which `Block::check` rejects in a debug build and `repair` drops in a release one, running the cells together (B2) | the path is taken only when the one block does not stand apart. A fragment of one table goes down the multi-block path; with the caret in a table, 3.6's grid paste comes first and this code is never reached. |
| `paste_impl`'s split of the caret's block (`clipboard.rs:113`, `left.split_off(pos.offset)`) | splits the block the paste goes into | never reached with the caret in a table (3.6 comes first). |
| `paste_impl`'s last block (`clipboard.rs:127-138`, `m.append(&right)` at `:137`) | appends the tail of the caret's block to the fragment's last block unless that is void or empty | a last block that stands apart is placed as a void one is: the table, then the tail of the caret's block as its own block, the caret at the tail's start. |
| `Fragment::is_inline` (`crates/innerword-core/src/fragment.rs:84`), read by the assistant's apply (`crates/innerword-app/src/assistant/apply.rs:242`) and the quick chat's (`crates/innerword-assistant-quick/src/apply.rs:109`) | one block that is not void counts as running text | one block that does not stand apart: a table is never running text, so an answer that is one table goes in as a block. |
| `convert_blocks` (`editor/blocks.rs:145`), Turn Into over a selection; to a code block it merges each run of neighbouring blocks into one (`:158-166`, `last.append(&nl); last.append(b)`) | a void block ends the run and stays as it is | a table does the same: it ends the run, stays a table and is not counted as changed. Without that a table inside the run was appended into the code block, and a table opening the run (`set_kind` refusing to make it code) took the next blocks appended into it (B3). The format menu does not offer Turn Into in a table, but the palette and the menu bar run it over any selection (3.8). |
| `split_pieces` (`editor/text_cmds.rs:63`, `split_off` at `:87`), behind `insert_paragraph_break` | Enter splits the block | never called for a table: Enter in a table is a line break in the cell, and at the start of a table that opens the document a paragraph is inserted above (3.2), before this function. |
| `delete_range_impl` (`text_cmds.rs:423`): the merge of the first and last block of a range (`slice` at `:468`, `append` at `:469`) | trims both and merges them | 3.4's rule decides first: a table at an end of the range is either covered from outside (removed whole) or has its covered rows emptied, and is never merged; the merge is left to two blocks that do not stand apart. |
| `merge_with_next` (`text_cmds.rs:497`, `append` at `:500`), behind Backspace at a block's start and Delete at its end | merges the next block into this one | never reached with a table on either side: 3.2's rows (into the last cell, into the first cell, nothing at a cell edge) come first. |
| `delete_forward`'s removal of an empty block above text (`text_cmds.rs:649`) | Delete at the end of an empty block removes that block when the next one has text | in a table Delete at a cell's end does nothing (3.2), so an empty 1 x 1 table with text below is not removed as "an empty block above text"; above a table, the empty block goes and the caret goes into the first cell (3.2). |
| `Block::replace_text`'s same-length branch (`block.rs:892`, `insert_content`) | keeps each character's attributes | per cell on a table (2.2). |
| `Fragment` from a range (`fragment.rs:131-139`, `slice` of the first, middle and last block) | slices the blocks a copy covers | a table at either end is copied through the cells the selection covers (3.6): a range inside one cell slices to a paragraph, a rectangle or a run of rows becomes a table block of those cells; a table in the middle is cloned whole. |
| `convert_blocks`' split of a code block into lines (`blocks.rs:187`, `slice`) | slices a code block | only ever a code block. |

Code outside the engine builds documents from blocks it makes itself (the importer, the
agents' rewrite, the assistant's apply) and calls none of these on a table; stage 3b's and
stage 5's tests hold their outputs to `Block::check`. **One merge sits outside core and
outside the grep above**: Vim's register append (`RegisterContent::append`,
`crates/innerword-vim/src/register.rs:85-105`, `"Ayw` and the like), which joins the last
block of a characterwise register and the first of the appended part with `with_span`
unless either is void. A yanked table at either end would get the other part's text in its
last cell, or its separators would go into a paragraph. It asks `stands_apart` where it
asks `is_void`, so a table is never joined and stays its own block (stage 4c, 3.10's
registers). The other callers of `.with_span(` outside tests (the importer, the agents'
rewrite of one block, the two assistants' formatting of running text, which a table never
is, the welcome document) build one block from spans they hold and join no two blocks.

## 3. Editing

### 3.1 The caret in a table

The caret is in a cell when it is in a table block: its offset lies in one cell's range
(`Block::cell_at`). The end of a cell (just before its separator) and the start of the next
(just after it) are two positions, as the end of a block and the start of the next are.
An empty cell has one position. Typing at a cell's start takes the formatting of that
cell's first character, never of the cell before: `inherited_attrs`
(`editor/mod.rs:781`) looks at the character before and after the caret, and is bounded
by the cell (a separator is neither).

### 3.2 Keys

| Key | Outside a table (today) | In a table |
|---|---|---|
| `tab` | Indent (`actions.rs:322`) | Next cell, the caret at the end of its text. In the last cell: a new row, the caret in its first cell (one undo step). In a full table (2.5) nothing, and a toast. |
| `shift-tab` | Outdent | Previous cell, the caret at the end of its text. In the first cell: nothing. |
| `cmd-]` / `cmd-[` | Indent / Outdent | The same as `tab` / `shift-tab` (they are the same commands). |
| `enter` | New paragraph | A line break in the cell. At the start of the first cell of a table that is the document's first block: an empty paragraph above the table (Word's rule; the only way to the line above such a table besides "Paragraph above table"). |
| `shift-enter` | Soft line break | A line break in the cell. |
| `cmd-enter` | Page break (`actions.rs:280`) | An empty paragraph below the table, the caret in it. A page break cannot stand in a table; a second `cmd-enter`, now in that empty paragraph, turns it into a page break straight below the table (3.8). |
| `alt-up` / `alt-down` | Move block up / down (`actions.rs:325`) | Move the rows the selection covers one row up / down. With every row covered (after "Select table") the table moves as a block. |
| `up` / `down`, `ctrl-p` / `ctrl-n` | The row above / below at the goal x | The line above / below in the cell; from its first / last line the cell above / below at the goal x; from the first / last row of the table the block above / below. |
| `left` / `right` | One grapheme | One grapheme, crossing a cell edge in one press (1.2). |
| `alt-left` / `alt-right` | Word left / right, crossing blocks where no word is left | The same with the cell in place of the block. |
| `home` / `end`, `cmd-left` / `cmd-right` | Visual row start / end | Of the visual row in the cell. |
| `ctrl-a` / `ctrl-e` | Paragraph start / end | Cell start / end (a cell is the paragraph). |
| `pageup` / `pagedown` | By the window's height less a line (`Editor::rows_in_a_page`, `movement.rs:378`) | The same, the table's rows counted by height (4.6). |
| `backspace` | Deletes back; at a block's start merges or changes kind | Deletes back inside the cell. At a cell's start: nothing (a cell edge is a wall, as in Word and Pages). |
| `delete` | Deletes forward; at a block's end merges | Inside the cell; at a cell's end nothing, the end of the last cell included: an empty 1 x 1 table above text is not removed as "an empty block above text" (`delete_forward`, `text_cmds.rs:649`; 2.7). |
| `alt-backspace`, `cmd-backspace`, `ctrl-k` and the other word and line deletes | Delete to a word or line edge | The same, never past the cell's edge; at the edge nothing. |
| `backspace` at the start of the paragraph below a table | (merges with the block above) | The caret goes to the end of the table's last cell; an empty paragraph it was in goes in the same step (as with an image above, `select_image_beside`, `text_cmds.rs:551`). Nothing is merged. |
| `delete` at the end of the block above a table | (merges the next block in) | The caret goes to the start of the first cell; an empty block it was in goes in the same step. |
| `cmd-shift-l` / `e` / `r` | Align the blocks | Align the columns the selection covers. |
| `cmd-shift-j` | Justify | Nothing in a table (a column is never justified; the format menu leaves it out there). |
| `cmd-shift-.` / `cmd-shift-,` | Larger / smaller text (or image) | The table's text size, all its cells. |
| `cmd-a` | Select all (`EditorState::select_all`, `editor/mod.rs:316`: the document's start to its end) | Unchanged. Its ends lie at a table's very start or very end when the document begins or ends with one, and those count as before and after the table (3.4), so the selection covers every table from outside: Delete, Cut or typing leave an empty document, not an empty table. In a document that is one table and nothing else, both ends are in that table, and Select All is Select Table (its cells are emptied, 3.4). An empty 1 x 1 table at the document's start or end is not covered (3.4) and stays. |
| `/` | Insert menu at a block's start or after a space | Typed. Every row of the insert menu but two makes a block, which a cell cannot hold. |

So the table needs no key of its own and no new key context: tab, shift-tab, the arrows,
`alt-up`, `alt-down` and `cmd-enter` are the commands they are today, and those commands
do the table's thing when the caret is in one (section 5.2 says why). Vim mode takes the
keys of Normal and Visual mode first as it does today (CLAUDE.md, "Vim mode sees the keys
of the text first"); in Insert mode `tab` reaches Indent and goes to the next cell.

### 3.3 Typing, input methods, input rules

- **Typing** goes into the cell. Inserted text with `\n` (a paste, an agent's text) makes
  line breaks in the cell, as in a code block (`insert_text_impl`, `text_cmds.rs:149`,
  splits blocks at `\n` except in a code block; a table joins that exception). A `\t`
  becomes a space (2.2), except in a paste (3.6).
- **Typing over a selection of cells** clears the cells it covers and types into the first
  of them (the top left cell of a rectangle).
- **Input methods.** The input handler's "document" is one block today (`input_block`,
  `crates/innerword-editor/src/input.rs:92`, `MarkedText` `:85`): macOS reads and replaces
  text by UTF-16 ranges in it. In a table it is **the cell**: the ranges are counted from the
  cell's start, `text_for_range` and the marked text never reach past the cell's edges, and
  `replace_text_in_range` can never be handed a separator. A composition is never broken by
  a cell edge because it cannot reach one. Checked by a person (section 7).
- **A composition that starts over covered cells.** When the input method begins marked
  text with no range and nothing marked, `replace_and_mark_text_in_range`
  (`input.rs:279`, the range chosen at `:291-295`, replaced at `:303-304`) replaces `selection_in_block`
  (`input.rs:141-154`), which for a rectangle is the byte range between anchor and head,
  across separators: 2.2 refuses that replacement, yet the handler sets `marked` to
  `range.start..range.start + len` (`input.rs:323-327`) over text that was never replaced,
  and the next update of the composition overwrites the cell's text or is refused again.
  So: a composition over covered cells (a rectangle, or a selection with one end outside
  the table) **first deletes the selection as typing does** (3.4: every covered cell
  emptied, text outside deleted, nothing merged), inside the composition's undo group, so
  one `cmd-z` gives back the cells and takes the composition out; the caret goes where
  typed text would go (the first covered cell, the top left, when the selection starts in
  the table; where it starts otherwise, 3.6), the input method is told an empty selection
  there and composes there. And
  `marked` is set **only when `replace_range` answered `true`**: a refused replacement
  ends the composition (`marked` none, the undo group closed, `unmark_text`'s path,
  `input.rs:207`) and leaves the text as it was. Stage 3a, with
  `a_composition_over_covered_cells_clears_them_and_composes_in_the_first` and
  `a_refused_replacement_marks_nothing`.
- **Inline rules and smart punctuation** (`editor/rules.rs:1-30`) work in a cell: they look
  back to the line's start, which a cell edge is (1.3), and a quote at a cell's start opens.
- **Block rules** never run in a table: they run only in a paragraph
  (`try_block_rule`, `rules.rs:136`).
- **No rule makes a table.** A typed line of pipes and Enter stays a line of text and a new
  paragraph (the user's answer, section 10): `insert_paragraph_break`
  (`text_cmds.rs:267`) and `rules.rs` do not change for tables.

### 3.4 Deleting: one rule

**Text deletion never changes the shape of a table.** Rows and columns come and go only by
the shape commands (3.7) and the paste (3.6); a whole table goes only by "Delete table" or
by a selection that covers it from outside.

- Backspace, Delete and the word and line deletes stay inside a cell (3.2).
- A selection inside one cell deletes as text does.
- A rectangle of cells (3.5), by Backspace, Delete, Cut or typing: the cells it covers are
  emptied; the caret goes to the first of them. Even a rectangle of every cell ("Select
  table") empties the cells and keeps the table: emptying cells is undone with `cmd-z`, and
  a writer who wants the table gone has "Delete table" in every menu of the table.
- A selection with one end inside a table and one outside: the rows it covers in the table
  are emptied, the text outside is deleted as today, and the two are not merged.
- A selection with both ends outside a table, the table among the blocks between them: the
  table is removed as any block in the middle of a range is (`delete_range_impl`,
  `text_cmds.rs:423`).

**What "inside" is.** A position in a table block is in a cell, and a caret there types
into that cell, the table's very first position (offset 0, the start of the first cell)
and its very last (the end of the last cell) included. For a *range* whose other end lies
outside the table those two count as outside: an end at offset 0 is **before the table**,
an end at the block's length is **after it**. So a range from offset 0 of a table to text
below covers the table from outside and removes it, and so does a range from text above to
a table's end; a range from text above to offset 0 of a table stops before it and leaves
it alone, and one from a table's end to text below starts after it. With both ends in the
same table the rule does not apply (the rectangle of 3.5, "Select Table" among them). This
is what makes Select All, whose ends are the document's start and end
(`editor/mod.rs:316`), cover a table that opens or closes the document (3.2's `cmd-a`). It
also agrees with `delete_range_impl`'s whole-blocks path (`text_cmds.rs:446`: `s.offset ==
0 && e.offset == 0` removes the blocks before the last and keeps the last whole): a range
from offset 0 of a table to the start of the paragraph after it removes the table and keeps
the paragraph; one from the start of a paragraph to offset 0 of a table removes the
paragraph and keeps the table. Stage 2a puts the classification of each end (before,
inside, after) at the top of `delete_range_impl` and of `covered_cells`, so a deletion and
the drawing of the selection (4.4) always agree.

**An empty 1 x 1 table** has one position: offset 0 is also its length, so the rule above
would make it both before and after the table. There the end's role decides: **a range's
start there counts as after the table, its end as before it**, so a range that only
touches an empty table at one of its ends never covers it and never removes it. The cost
is one case of Select All: a document that begins or ends with an empty 1 x 1 table keeps
that table after Select All and Delete (it holds nothing; "Delete Table" removes it). A
table with any text in it, and an empty table of more than one cell, has two different
positions at its edges and follows the rule above.

The chokepoint is `Block::remove` (2.2): whatever the engine hands it, a table keeps its
separators. The engine decides where a deletion goes; the block makes sure no deletion
merges cells.

Why not Word's rule (Backspace on a whole selected table removes it, Delete empties it):
two keys that mean "delete" would do different things to a table, and the difference
between "every cell selected" and "the table selected" is invisible. One rule is easier
to say and safer: nothing is lost that `cmd-z` does not bring back, and the shape is never
lost by a key that means "delete some text".

### 3.5 Selection across cells

The selection stays an anchor and a head (`Selection`, `position.rs`). What it covers in a
table is read from them:

- **Both ends in one cell**: the text between them, as today.
- **Both ends in one table, in different cells**: the rectangle of cells from the anchor's
  cell to the head's (rows and columns between them, each cell whole). `shift-right` at a
  cell's end takes the next cell whole; `shift-down` the cell below. A drag with the pointer
  does the same.
- **One end outside the table**: the whole rows from the inside end's row to the table's
  edge on the side of the outside end (Word, Google Docs). The rows are drawn selected. An
  end at the table's very start or very end with the other end outside is outside (3.4).
- **Both ends outside**: the whole table, as a block in the middle of a selection.

`EditorState::selected_ranges` (`editor/mod.rs:748`), the chokepoint of formatting,
returns the text range of each covered cell (empty cells left out), so bold, colours, links,
clear formatting and every inline command apply cell by cell and never to a separator. A
comment added over a rectangle anchors in each cell's text: one thread, several ranges
(1.2). `EditorState::covered_cells() -> Option<(usize, CellRect)>` tells the editor what to
draw (4.4) and the commands what they act on.

**Readers of the selection's text.** Every reader that takes the text between anchor and
head as "what is selected" is wrong for a rectangle: the byte range from the anchor's cell
to the head's runs through every cell between them in reading order, including the cells
of other columns that the rectangle leaves out. The review named five; each reads the
covered pieces instead (`EditorState::selected_ranges`, the cells' parts in reading order):

| Reader | Today | With cells covered |
|---|---|---|
| `EditorState::selected_text` (`editor/mod.rs:506`, `text_in(selection.range())`) | the text between anchor and head | the covered cells' text as tab-separated rows (the flat text of those cells, 1.3); stage 2a. |
| `EditorState::selection_stats` (`editor/mod.rs:511`; the status bar's count of a selection) | counts the text between anchor and head | counts the pieces only; stage 2a. |
| The find bar's query seeded from the selection (`crates/innerword-editor-tools/src/find.rs:316`) | `selected_text()` when it is one line and short | no seed when cells are covered (a query never spans cells, 1.2); a selection inside one cell seeds as today; stage 4a. |
| The link popover's text (`crates/innerword-editor-tools/src/link.rs:323`) | `selected_text()` when the range is in one block and short | in one cell as today; over several cells no text is prefilled and the address is applied to each covered cell's text through `selected_ranges`, as it is to a selection over several blocks; stage 4a. |
| The comment composer's quote and its "is there any text" test (`crates/innerword-comments/src/panel/compose.rs:70`, `document.text_in(range)` and `quote(document, &[range])`) | the selection's one range | the covered pieces (`quote` already takes a list of ranges); stage 4d. |
| The comments' tracked range and its text (`crates/innerword-comments/src/track.rs:138`, `self.text = document.text_in(self.range)`) | one range, mapped through edits | the list of pieces, each mapped through edits, its text the pieces' text as the quote shows it; stage 4d. |

The quick chat's capture (`innerword-assistant-quick`, `capture.rs`) reads the same pieces
(stage 5, 6.7). `innerword-comments` had no stage in the first version of this design; it
has stage 4d now, and nobody else works in it.

### 3.6 The clipboard

- **Copy** of a selection inside one cell is text, as today. Copy of a rectangle of cells
  is a fragment holding one table block made of those cells (their columns' widths
  rescaled to 1000 when the table has widths set, none set when it has none, their
  alignment, the header flag when the first row is among them),
  with the tab-separated rows as its text for other apps (1.3). A selection that runs out
  of a table copies the text around it and the covered rows as a table block.
- **Cut** is copy and then 3.4's deletion: cells are emptied, never removed.
- **A paste over covered cells** (a rectangle of 3.5, or a selection with one end in a
  table and the other outside) first deletes what is selected as 3.4 says, as typing does
  (3.3): the covered cells are emptied, text outside is deleted, nothing is merged. The
  paste then goes in where typing would: at the first covered cell (the top left of a
  rectangle) when the selection starts in the table, at the place in the text where it
  starts otherwise, and by the rules of that place below. So a table or tab-separated text
  fills the grid from the top left cell, and cells of the rectangle past what it fills stay
  empty; any other fragment or text goes into the top left cell as running text and every
  other covered cell stays empty. The side chat's Replace Selection and the quick chat's
  take this path (6.7). Stage 2a (`paste_impl` with covered cells), with
  `a_paste_of_text_over_a_rectangle_empties_it_and_fills_the_first_cell` and
  `a_paste_of_a_smaller_table_over_a_rectangle_leaves_the_rest_empty`.
- **Paste into a cell**, by what is on the clipboard:
  - A fragment that is one table: its cells fill the grid from the caret's cell (or the top
    left cell of a covered rectangle) to the right and down, replacing what those cells
    hold; the table grows by rows and columns to take it all (a new column takes an equal
    share and the others give way in proportion). Nothing pasted is dropped (2.5 for the
    limits). Formatting and links come with it.
  - Text with a tab in it (cells copied from Numbers, Excel or Google Sheets, or from
    another table here as text): read as tab-separated rows and filled in the same way.
  - Any other fragment or text: goes into the cell as running text. Several blocks are
    joined by line breaks (their inline formatting kept, their kinds lost: a heading's
    words come in as plain words), a table among them as its rows of tab-free text with
    the cells separated by spaces.
  - A picture: goes below the table, as a picture with the caret on any block that is not
    an empty paragraph does (`insert_image`, `editor/blocks.rs:493`, after the touched
    blocks).
- **Paste outside a table** of a fragment that holds a table, cells copied here among
  them (a fragment of one table block): the table comes in as a block. Today's
  `paste_impl` (`clipboard.rs:87`) would send a fragment of one block that is not void
  down its inline path into the caret's paragraph, separators and all, and the multi-block
  path would append the text after the caret to a table that ends the fragment; 2.7 says
  how each of the three places changes. With the caret in the middle of a paragraph the
  paragraph is split around the table; at its start or end, or in an empty paragraph, the
  table goes before, after or in place of it, as a pasted image does. The caret goes to
  the start of the text after the table.
- **Paste as plain text** into a cell: the text alone, a tab still making cells.
- Compact editors (a comment being written) take plain text only (`images/insert.rs:444`):
  a table pasted there is its tab-separated text, as from any other app.
- GPUI's clipboard carries text and the app's metadata only (`docs/gpui-notes.md`,
  "Platform", clipboard), so Pages, Word and Numbers receive tab-separated text, not a
  table (section 7).

### 3.7 The shape commands

Each is one undo step (one `EditorState::edit`), acts on what the selection covers, and
keeps the caret in a sensible cell:

| Command | What it does |
|---|---|
| Insert table | A table of 3 columns and 3 rows (a header row and two), equal widths, header on, where an insertion goes (3.9). |
| Insert row above / below | As many rows as the selection covers rows (one for a caret), above or below them; the caret into the first new row, same column. |
| Insert column left / right | As many columns as the selection covers; each new column takes an equal share of the width and the others give way in proportion. |
| Delete row / column | The rows / columns covered. Deleting every row or every column deletes the table (the same step). |
| Delete table | Removes the block. The caret goes to the start of the block after it, or the end of the block before it; a document left empty gets an empty paragraph. |
| Header row | Turns the header flag on or off (checked in menus while on). |
| Wider column / Narrower column | The caret's column, or the covered columns, by `COLUMN_WIDTH_STEP` (5 % of the table), taken from or given to the other columns in proportion to what they have above the minimum. A table without widths set starts from its equal shares and has them set afterwards. At the limit nothing, and a toast says why. (A drag of a border trades between the two columns beside it only, 4.11: a border is between two columns, a command names one.) |
| Equal column widths | Removes the widths that were set: every column an equal share again, as a new table has. The way back from a drag. |
| Align column left / centre / right | The align commands, in a table (3.2). |
| Move rows up / down | The move block commands, in a table (3.2). |
| Select table | The rectangle of every cell. |
| Paragraph above table / below table | An empty paragraph above / below the table, the caret in it. |

### 3.8 Block commands on a table

- **Turn Into** (`set_block_kind`, `convert_blocks`, `editor/blocks.rs:105`, `:145`) leaves
  a table as it is; in a selection of several blocks the others change, and Turn Into >
  Code block over a selection with a table in it makes the code block of the blocks before
  the table and another of those after it, never one through it (2.7). The format menu
  and the format bar do not offer it in a table; from the palette and the menu bar it
  changes nothing and the app says "A table cannot be turned into another kind of block."
  (section 5.5).
- **Indent / outdent** never indent a table (they are next and previous cell there).
- **Duplicate** and **Delete block** (`duplicate_blocks`, `delete_blocks`,
  `blocks.rs:403`, `:435`) take the table whole.
- **Insert a divider or an image** with the caret in a table: below the table
  (`insert_void`, `blocks.rs:467`, puts it after the caret's block; `insert_image` after the
  touched blocks). An image dropped on a table lands at the block boundary nearest the
  pointer, which is above or below the table (`Editor::drop_files`,
  `crates/innerword-editor/src/images/insert.rs:181`).
- **A page break** is different: its command, `InsertPageBreak`, is "Paragraph Below
  Table" in a table, whichever way it is run (`cmd-enter`, Insert > Page Break,
  `menus.rs:349`, which runs that action, and the palette's "Page Break or Paragraph Below
  Table"; 3.2, 5.1). So a page break straight below a table takes two presses: the first
  makes the empty paragraph below the table, the second, run in that empty paragraph, turns
  it into the page break (`insert_void` makes an empty paragraph the void block itself) and
  the caret goes to the paragraph after it. The insert menu's "Page break" row, typed in
  that empty paragraph, does the same.
- **Insert table** with the caret in a table: below it (no nesting).
- **Toggle to-do checked** in a table: nothing.

### 3.9 Making a table

- **Insert table** (3.7) goes where `insert_void` puts a divider (`blocks.rs:467`): an
  empty paragraph becomes the table (keeping nothing of it but its place), otherwise the
  table goes after the caret's block. The caret goes into the first cell, the header's,
  which is where a writer starts. When the table is then the last block, an empty
  paragraph is added after it in the same step, so the writer can always click or arrow
  below it.
- **A paste** of a table fragment or of tab-separated text into a cell (3.6). Tab-separated
  text pasted outside a table stays text (as today); making it a table is not in this
  version.
- **Markdown**: an agent's text, an answer of the assistant, an imported file (6.2).

### 3.10 Everything else that handles text

- **Undo** is unchanged (1.2).
- **Find and replace** (`search.rs`; the find bar) finds in cells and replaces there;
  matches never cross a cell edge (1.2). The marks are drawn through `Placed::rects`, which
  the table's rows answer (4.4).
- **Spelling** checks each cell; a word never runs across cells (1.3); an edit in a cell
  checks that cell again, not the whole table (stage 4b).
- **Comments** anchor in cells (3.5); the panel's quote of a thread is `text_in` of its
  ranges (1.3).
- **Counts and the character limit** count the cells' text, not the separators (1.3).
- **The title** never comes from a table (1.3).
- **The version history** shows a table as its rows, one line each, the cells separated by
  `" | "` (`crates/innerword-app/src/version_history.rs:554` builds the preview's lines).
- **Vim** (stage 4c, with the core half in stage 2a). Today Vim's line unit is a whole
  block for every block but a code block (`unit_at`, `crates/innerword-vim/src/buf.rs:298`;
  `lines_between`, `:413`, answers `Lines::Blocks(a.block..b.block + 1)` at `:424`). On a
  table that is wrong twice over (the review's B1): `dd` takes `Lines::Blocks` to
  `delete_blocks` (`crates/innerword-vim/src/engine/operators.rs:91-97`, `select_blocks`
  and `delete_blocks`), which reaches `EditorState::delete_blocks`
  (`crates/innerword-core/src/editor/blocks.rs:435`, a `splice`) and removes the whole
  table without `Block::remove` ever seeing it, and `:d` does the same
  (`engine/cmdline.rs:605-618`); and `gUU`, `g~~` and `~` replace the whole unit with
  `replace_range`, whose text crosses every cell edge (2.2's replacement row). So:
  - **A table's line units are the hard lines of its cells**, as a code block's are its
    hard lines: `unit_at` of a position in a table is the line of its cell between
    `text::line_start` and `line_end` (which stop at separators, 1.3); `unit_next` and
    `unit_prev` step through them in reading order. `lines_between` gets three answers for
    a table: `Lines::Cell { block, start, end }` for lines of one cell (as `Lines::Code`);
    `Lines::Cells { block, rect }` for ends in two cells of one table (3.5's rectangle,
    each cell whole); and `Lines::Mixed { blocks, table, rows }` for a linewise range with
    one end in a table and the other outside (`2dd` on a table's last row with a paragraph
    below, `dj` from a paragraph into a table, Visual Line across the edge): `blocks` are
    the whole blocks outside the table the range covers, `rows` the table's rows from the
    inside end to the table's edge. It never answers `Lines::Blocks` over such a table. A
    delete removes `blocks` and empties `rows` (3.4: one undo step, never a merge); a yank
    makes a register of whole blocks, the outside blocks and a table block of those rows
    (as a copy of a selection that runs out of a table does, 3.6); a case change goes cell
    by cell over `rows`. Only a range whose both ends are outside the table (a count of
    `dd` that starts above it and ends below it) takes the table whole, as `Lines::Blocks`,
    as 3.4's covered-from-outside rule does.
  - **Linewise delete in a table empties lines, never the table**: `dd` on one line of a
    cell of several removes that line with one line break, as in a code block; on a cell's
    only line it empties the cell; over `Lines::Cells` it empties the cells. Every one goes
    through `Block::remove`, so a separator never goes. `:d` the same. `:m` and `:t` move
    or copy whole blocks: with a range in a table they change nothing and Vim's command
    line says "Not in a table" (a range from outside to outside moves the table as a
    block).
  - **Registers: three kinds, each put one way** (`crates/innerword-vim/src/register.rs`,
    `put` in `engine/operators.rs:877`). Today every linewise yank outside a code block is
    whole blocks (`block_fragment`, `crates/innerword-core/src/fragment.rs:104-115`), so a
    rule that put "a linewise register" in a cell as lines would put every `yy` made
    outside a table into a cell. The code block is the precedent, and it tells the kinds
    apart by what the register holds (`puts_code_lines`, `operators.rs:868`: a linewise
    register of one code block, put in a code block, goes in as lines; whole blocks put in
    a code block go below it). A table's lines need a mark of their own, because a cell's
    lines and a yanked paragraph would both be one paragraph: `RegisterContent` gets a
    field `cell_lines: bool`.
    - **Lines of a cell** (`yy`, `dd`, `cc`'s register and Visual Line over `Lines::Cell`):
      linewise, `cell_lines` set, the fragment one paragraph holding the lines with their
      inline formatting, joined by `\n` (as `code_fragment`, `operators.rs:65`, does for a
      code block). `p` / `P` in a cell puts them as lines of the cell below / above the
      current line, as `puts_code_lines` does. Outside a table they are whole blocks, one
      paragraph per line, below / above the current block.
    - **Whole blocks** (`yy` outside a table, `block_fragment`; a `Lines::Mixed` or a
      `Lines::Blocks` that takes a table whole; a register from the system clipboard that
      ends with a line break, `from_plain_text`): `p` in a cell puts them below the table,
      `P` above it, the caret on the first of them, as such a register put in a code block
      goes below it today. Never into a cell.
    - **Characterwise** (`yw`, `y$`, Visual mode within a cell or over a rectangle):
      `p` is a paste (`EditorState::paste`), so in a cell it goes by 3.6 (text into the
      cell, a rectangle's table block filling the grid from the caret's cell), and outside
      a table a table block comes in as a block.
    - **Appending** (`"Ayy`, `RegisterContent::append`, `register.rs:85-105`): two parts
      that are both lines of a cell stay lines of a cell, their lines joined by `\n` into
      the one paragraph; a linewise part of any other kind makes the result whole blocks
      (`cell_lines` cleared); two characterwise parts are joined inline only where neither
      block at the join stands apart (`stands_apart` in place of `is_void`, 2.7), so a
      yanked table's cells never run together and no separator reaches a paragraph.
    - Stage 4c, with `p_of_a_cell_line_in_a_cell` (lines in the cell, below the current
      line), `p_of_a_cell_line_outside_a_table_makes_paragraphs`,
      `p_of_whole_blocks_in_a_cell_goes_below_the_table`,
      `appending_to_a_register_never_merges_a_table`,
      `appending_cell_lines_keeps_them_cell_lines` and
      `a_linewise_range_from_a_cell_to_text_below` (`2dd` on a table's last row: the row
      emptied, the paragraph below removed, the table's shape the same; `yy` of the same
      range then `p` elsewhere brings a table of that row and the paragraph).
  - **Case changes and `r` go cell by cell**: `gU`, `gu`, `g~`, `~` and `r` over a range
    that crosses a cell edge call `replace_range` once per piece (`Block::cell_pieces`,
    2.1), so a case change that changes the length (`ß` to `SS`) stays in its own cell.
    Core refuses a replacement across cells that does not line up (2.2), so nothing Vim
    forgets can pile cells together.
  - **`:s` with `\r` in the replacement breaks the line in the cell.** Today
    (`engine/cmdline.rs:762-785`) every `\r` calls `insert_paragraph_break` and writes the
    rest at `Position::new(at.block + 1, 0)`, assuming a new block, then counts the block
    in `splits` and skips it (`added += splits`). In a table `insert_paragraph_break` is a
    line break in the cell (3.2), so the rest would go to the block after the table and
    the loop would skip a block that was never made. So in a table block: each `\r` is a
    line break (`\n`) written into the replacement itself, the whole replacement goes in
    with one `replace_range` in the match's cell (a match never crosses a cell edge, 1.2:
    the pattern is a literal, `find_in_block`), `at` stays in the block, and `splits`
    stays 0, so `added` and `last_block` count no block. Outside a table nothing changes.
    Stage 4c, with `colon_s_with_backslash_r_in_a_cell_breaks_the_line_in_the_cell`
    (the cell gains a line, the next block is still the one after the table, and a `%s`
    over a table and the paragraphs below it changes every one of them once).
  - **`J` stops at a cell's last line.** `join_lines`
    (`crates/innerword-vim/src/engine/operators.rs:701`) looks for the end of the next
    line with `nt[next_start..].find('\n')` over the next block's whole text (the review's
    N3): in a table that search runs past separators into the next cells. It looks for the
    line's end with `text::line_end` instead, which stops at a separator, and `J` on a
    cell's last line does nothing, as on an image.
  - `0`, `$`, `o` / `O` (a line break in the cell) and `ip` (the cell) stay in a cell;
    `j` / `k` go through the layout trait and move as `up` / `down` do (3.2); Visual mode's
    selection is 3.5's. A separator is never a character the Normal-mode caret stands on:
    at a cell's end it stands on the last character, as at a line's end.
- **When `replace_range` says no.** Its refusal (2.2: a replacement across cells that
  does not line up, answered `false`) is silent: it is a safety net, not a path a feature
  takes. Every caller that could reach it with a table, and what the writer sees:

  | Caller | Can it be refused? | What the writer sees |
  |---|---|---|
  | Find and replace, one and all (`crates/innerword-editor-tools/src/find.rs:729`, `replace_all` `:757`) | No: a match never crosses a cell edge (the query is normalised and holds no separator, 1.2). | The replacement. |
  | Spelling's suggestion and "Correct" (`crates/innerword-spell/src/words.rs:104`) | No: a word never spans cells (1.2), and the part replaced is inside the word. | The corrected word. |
  | Input methods (`crates/innerword-editor/src/input.rs:254`, `:304`) | Only at the start of a composition over covered cells, which now clears them first (3.3); every other range is counted inside the cell and cannot reach a separator. | The composition in the first cell. Were it ever refused, the composition ends and nothing changes (`marked` is set only on `true`, 3.3). |
  | Vim: case changes, `r`, `cc`, `J` and a Visual Line put (`engine/operators.rs:568`, `:583`, `:627`, `:687`, `:398`, `:797`, `:1071`) | No: over `Lines::Cell` each stays inside one cell; over a rectangle or `Lines::Mixed` they go cell by cell (`cell_pieces`) or empty the cells first (3.4); `J` stops at a cell's last line (below). | The change, cell by cell. |
  | Vim: `:s` (`engine/cmdline.rs:767`, `:777`) | No: a match is inside one cell, and `\r` is a line break in that cell (above). | The substitution. |
  | Vim: Replace mode (`engine/insert.rs:470`, `:523`) | No, once `buf::is_newline` (`buf.rs:62`) is true at a separator as at a line's end (stage 4c): at a cell's end `R` types on as at the end of a line, and nothing overwrites or "restores" a separator. | The typed text. |
  | Vim: `>` / `<` and `o` / `O` (`operators.rs:480`, `insert.rs:710-715`) | No: they insert at one position, never across a cell edge. | The change. |
  | The assistant's Replace Selection, both chats (`crates/innerword-app/src/assistant/apply.rs:212`; `crates/innerword-assistant-quick/src/apply.rs:110`) | Not reached: both take the paste path in a table (6.7), which clears covered cells first (3.6). | The answer in the cell, or the grid filled. |
  | Agents' `edit` and rewrites (`crates/innerword-agent/src/rewrite.rs:485`, `:495`, `:851`) | Not reached: `edit` refuses first, with a sentence (6.6), and rewrites edit inside cells. | The tool's sentence, exit code 2. |

  So no refusal reaches the writer today. A caller added later that can be refused tells
  the writer, in one sentence kept beside the refusal
  (`innerword_core::table::ACROSS_CELLS`: "That change would move text between cells of a
  table, so nothing was changed."), as a toast where the caller can show one and on Vim's
  command line in Vim; a silent `false` is never what a writer gets. Each row's test is in
  its caller's stage (4a, 4b, 3a, 4c, 5, 3b): the case driven over a table, the change
  made, never refused.
- **Code that assumes `insert_paragraph_break` makes a block.** In a table it is a line
  break in the cell (3.2), so a caller that goes on at `block + 1` lands past the table.
  Every caller outside core and outside tests (`grep` for `insert_paragraph_break()`):
  Enter (`crates/innerword-editor/src/handlers.rs:469`), Vim's `r` with Enter
  (`engine/operators.rs:633`) and its repeat of typed text (`engine/insert.rs:645`, `:655`)
  read the caret after it, so they are right in a cell as they are; the side chat's
  whole-blocks path (`crates/innerword-app/src/assistant/apply.rs:268`) and the quick
  chat's `replace_with_blocks` (`crates/innerword-assistant-quick/src/apply.rs:164`) are
  never reached in a table (6.7); Vim's `:s` (`engine/cmdline.rs:773`) goes on at
  `block + 1` and is changed (above). The editor's `adopt.rs` calls it only in tests.
- **The library's search and stored text**: `plain_text` (1.3), so a word of a cell finds
  the document, and the snippet shows tabs as spaces.
- **An agent's change taken over by the editor** (`Editor::adopt_document`,
  `crates/innerword-editor/src/adopt.rs`) compares blocks and keeps the unchanged ones: a
  table whose cells did not change stays, with the caret in it.

## 4. Layout, painting, the pointer

### 4.1 What a table looks like

- As wide as the text column: the 700-point column of flow view (growing with the zoom as
  the column does), the text area of the sheet in page view and on paper.
- Column `j` is `width_j / 1000` of that width, the widths in force being `Table::widths`
  (the ones set, or equal shares; rounded so the columns sum to the table's width), or
  during a drag of a border the preview's (4.11). A cell's text has 6 points of room on
  each side and 4 above and below (`TABLE_PAD_X`, `TABLE_PAD_Y` in `layout/style.rs`);
  a cell whose room is narrower than a
  glyph still wraps (a glyph to a line), and the wrapper breaks a word wider than the cell
  as it breaks a word wider than the column today.
- The text is the document's body font and size, or the table's text size, at the body's
  line height; each cell's text is aligned as its column says; cells are aligned to the
  top.
- A hairline around the table and between rows and columns, in the theme's border colour;
  the header row tinted (a new theme token, Paper and Night) with a rule of two hairlines
  under it. No colour of its own for the writer to choose in this version.
- Space above and below the table as around a paragraph (`gap`, `pages.rs:169`).

### 4.2 Laying out a table (a new `layout/table.rs` in `innerword-editor`)

A table's `BlockLayout` (`layout/block.rs:360`) is built by shaping each cell on its own
with `shape_text` at the cell's width (`docs/gpui-notes.md`, "Text system": rich text is
shaped per block with `shape_text`, one font size per shaped line, which holds because a
table has one size):

- **Lines** (`Line`, `block.rs:274`) are the cells' hard lines, in reading order; `Line.start`
  is the block offset where each starts (a cell's start, or after a soft break in it).
- **Rows** (`Row`, `block.rs:321`) are the visual rows of the cells' lines, in reading
  order (table row by table row, cell by cell, line by line), so they stay sorted by offset
  as every row query (`row_for_offset` and the others, `block.rs:1374-1620`) assumes;
  section 4.9 says what that costs the code that walks rows by y. Each
  row has its own `y` (the table row's top, the cell's top padding and the row's index in
  the cell times the line height) and `dx` (the cell's left edge, its padding and the
  column's alignment shift), which rows already carry.
- **Bands.** A row also gets `band`: the index of the line slot it stands in across the
  whole table. Table row `r` has as many bands as its tallest cell has lines; a row's band
  is the first band of its table row plus its index in its cell. For every other block
  `band` equals the row's index, so nothing changes for them. Bands are what is vertical in
  a table: two rows side by side share a band. Beside the rows a table's layout keeps the
  **band index** (4.9): each band's y and the rows standing in it.
- **Reuse.** The previous layout of the block (`shape` takes `previous`, `block.rs:815`, as
  the long paragraph's pieces are taken over today) gives its cells' shaped lines to every
  cell with the same text, runs and width, so a keystroke shapes one cell. GPUI's own
  cache keeps lines of the last two frames by text, size, font runs and wrap width
  (gpui-notes, "Text system"), which helps where the reuse does not.
- **Measure** (`block.rs:138`, `Copy`) keeps `rows` (now the number of bands) and
  `line_height`, and gets one more `f32`: the sum of the space between table rows (the
  paddings and the rule), so `Measure::height()` stays exact. The heights of the table rows
  (bands per row) are kept in the slot as an `Rc<[u32]>` beside the measure and handed to
  placement; `Measure` stays `Copy`.
- **Estimates** for a table never on screen (`layout/mod.rs` module docs: blocks are
  estimated until shaped): its rows from its separators, one line each.

### 4.3 Placement and page view (`layout/pages.rs`)

A new `place_table_paged` beside `place_paged` (`pages.rs:219`) takes the table's row
heights:

- A table starts on a sheet when its first row fits under the block before it (its `lead`,
  so a heading that keeps with the next block keeps with the table's first row); with a
  header row, when the header row and the first line of the row after it fit, so a header
  never stands alone at the foot of a sheet (4.10). **Both hold only when what they keep
  together fits on a fresh sheet**, as `keep_together` holds only for a block that fits on
  one sheet (`pages.rs:19-20`): measured against a fresh sheet's whole text area (the
  table's first sheet has no copy of the header), a first row, or a header row with the
  first line of the next, that is taller does not send the table to the next sheet, where
  it would not fit either and the sheet left behind would end early for nothing. The table
  then starts where it is, and that row breaks between its bands (the next point).
- **A table row that does not fit in what is left of a sheet moves to the next sheet
  whole**, when it fits on a sheet; a row taller than a sheet's text area breaks between its
  bands, filling each sheet (Word's rule for a row that cannot be kept). The breaks are
  `RowShift`s (`pages.rs:122`) whose `first_row` counts bands. On a later sheet the room is
  the text area less the repeated header (4.10), and the shift of the first band there
  carries the header's height, so the rows start below it.
- `Placed::row_top` (`layout/mod.rs:1460`) becomes `top + rows[row].y + shift(rows[row].band)`;
  `row_at` (`:1547`), which divides by a uniform line height, gets a sibling
  `row_at_point(x, y)` (4.5) and, for a table, finds the band by its top among the
  bands' tops; `segment_starts` and `segments` (`:1510`, `:1526`), `on_sheet` (`:1489`),
  `row_page` (`:1470`) and `bottom` (`:1571`) count bands. For every block that is not a
  table, `band == row` and the functions answer what they answer today: a test holds every
  placement of the existing sample documents and of the generated book equal before and
  after (section 8, stage 2d). Section 4.9 lists every caller and what it does in a table.
- Flow view places a table as any block (`place_flow`, `pages.rs:202`): no shifts, and no
  repeated header (there are no sheets).

### 4.4 Painting, decorations and paper

- **Text** is painted row by row at `row_top` and `dx`, as every block's is; culling by
  what is on screen goes by band (the rows of the bands in view, 4.9).
- **The grid** is planned by `plan_block` (`crates/innerword-editor/src/decorations.rs:354`)
  as rectangles, per segment (a table split over two sheets is two closed grids, as the
  code panel is drawn per segment, `decorations.rs:488`): the outer border, the rules
  between columns and rows, the header's tint and its rule, and on a later sheet the
  repeated header's grid and tint (4.10). The same plan draws on screen and on paper (the
  print pass calls `plan_block`, `crates/innerword-editor/src/print.rs`), so the PDF is
  page view's grid. No crate draws a GPUI path (CLAUDE.md); hairlines are quads one device
  pixel thick on screen, as the quote bar and the divider are.
- **The selection of cells** (3.5) is drawn as the cells' boxes, tinted with the selection
  colour, not as text rectangles; it is the window's and never on paper.
- **The caret** is the row's line box, as anywhere.
- **Print and the PDF export change too**, in `crates/innerword-editor/src/print.rs` (the
  first version of this design said they needed nothing; the review showed why they do).
  The pass hands out a block's rows sheet by sheet: `placed.segment_starts()` (`:448`) and
  `for row_ix in rows[0]..rows[1]` (`:552-560`) take a sheet's rows as a contiguous range
  of row indices, which a table row broken between its bands is not (4.9). The pass asks
  `Placed::sheet_rows(segment)` instead, draws the repeated header's rows at its place on
  each later sheet (4.10), and so has on paper exactly what page view has on that sheet.
  The "rows off" check (CLAUDE.md, "Printing") compares each cell's rows, the repeated
  header's among them, as any row.

### 4.5 Hit-testing and the pointer

- `Editor::hit_test` (`crates/innerword-editor/src/geometry.rs:226`) finds the block by y,
  then the row with `placed.row_at(y)`. For a table it asks `row_at_point(x, y)`: the band
  by y, the column by x, the row of that cell in that band, or the cell's last row when the
  cell has fewer lines (a click under a short cell's text goes to its end), or the nearest
  band when y is in a padding. Then `offset_for_x` as today. `position_under_point` the
  same. Over a repeated header (4.10) `row_at_point` answers the first line of the row
  below it on that sheet, in the column at x, and `position_under_point` answers nothing
  (no link opens from it).
- A click in a cell puts the caret there; a drag inside a cell selects text; a drag that
  leaves the cell selects the rectangle (3.5); a double click selects a word, a triple
  click the cell's text (the triple click selects "the paragraph", which a cell is).
- A right-click in a cell opens the text menu with the Table submenu (5.3).
- Dropping picture files on a table: 3.8.
- **Over an inner column border** the pointer is the resize cursor and a press starts a
  drag of that border (4.11). That is the one handle on the grid; rows have none (the
  menus and `alt-up` / `alt-down` move them).
- **Cursors over a table**: the I-beam over cells, `CursorStyle::ResizeColumn` within 3
  pixels of an inner column border (on every sheet the table is on, the repeated header
  included), the arrow over a repeated header elsewhere (it is not text).

### 4.6 Caret movement

- `move_rows` (`crates/innerword-editor/src/movement.rs:211`) walks row indices one at a
  time. In a table the row above or below is not the previous or next index. A new
  question to the layout, `BlockLayout::vertical_neighbour(row, up, goal_x)`, answers it:
  the previous / next row of the same cell; past the cell's first / last row the cell above
  / below in the same column (its last / first row); past the table's first / last row,
  none, and `move_rows` goes on to the block above / below as today. For other blocks it is
  `row ± 1`.
- `rows_within` (`:281`), `visible_rows` (`:158`) and `rows_in_a_page` (`:378`) measure by
  `row_top`, which is band-aware (4.3), take a table's rows by band (4.9) and order them
  top to bottom, then left to right.
- The caret kept in view while typing, the sideways scroll of a wide sheet and
  `scroll_by_pixels` go through `caret_bounds`, which is the row's box: nothing to change.

### 4.7 Zoom

Free: the layout never sees the zoom and one transform (`layout::View`) puts it into the
window (CLAUDE.md, "Zoom"). The test that holds the same words on the same lines and pages
at every zoom (`tests/zoom.rs`) gets a table.

### 4.8 GPUI facts that bite

- **One font size per shaped line**: holds, since a table has one size. A cell cannot have
  a size of its own (section 7).
- **`shape_text` splits on `\n` without the `\n` bytes in the result** (gpui-notes, "Text
  system"): a cell's soft breaks are mapped as a block's are. A separator is never handed to
  the text system: each cell is shaped by itself.
- **The line cache keeps a line for two frames**: a long table scrolled into view shapes its
  cells once; unchanged cells of an edited table come from the previous layout (4.2).
- **No `paint_path`** (CLAUDE.md): the grid is rectangles.
- **The input handler speaks UTF-16 in one "document" the editor chooses**: the cell
  (3.3).
- **A binding's key context is read from the last frame.** Commands that do something else
  in a table (tab, alt-up, cmd-enter, the align keys) decide in their handler from the
  editor's state, not from a key context the editor would set when the caret enters a
  table, so a key pressed before the next frame cannot reach the wrong command
  (gpui-notes, "Actions and keys", on `dispatch_tree.context_stack`; section 5.2).
- **A cursor style is set per hitbox in the frame** (`window.set_cursor_style`, as
  `element.rs:1267-1291` sets the I-beam, the arrow and the pointing hand, and `:1062` the
  image's resize cursors): the border zones and the repeated headers are hitboxes of the
  frame's plan, so the cursor is right from the frame that draws them.

### 4.9 Rows in reading order, and every caller that walks rows by y

A table's rows stay in reading order, by byte offset (4.2), because every offset query of
the layout is a `partition_point` on `Row::range.start` (`row_for_offset`,
`layout/block.rs:1374`; `row_for_caret`, `:1384`; the early stop of `rects_for_range`,
`:1578`), and rows sorted by band would break each of them. What is vertical is the band.
So a stretch of height (a sheet, the viewport) holds a set of bands, and in a table that
set is **not a contiguous range of row indices** once a table row has more than one line:
on a sheet that a tall row breaks across, the first lines of each of its cells are there
and their later lines are not, and in reading order those later lines lie between them; in
a viewport that cuts through a tall row, the rows in view are a few lines of each cell. The
first version of this design assumed contiguous ranges in places that take them (the
review's S1), and the repeated header (4.10) adds rows drawn where no index range puts
them.

What the layout gives instead, for a table:

- **The band index**, kept in `BlockLayout` beside the rows: for each band its y (from the
  block's top) and the indices of the rows in it, at most one per column, left to right.
  For any other block band `b` is row `b` and nothing is stored.
- **`RowWindow`**, what a question for "the rows between two heights" answers: a
  `Range<usize>` for every block but a table (exactly the rows of today), and for a table
  the rows of the bands it covers, in reading order, with a `contains(row)` that the code
  walking byte ranges asks. `Placed::rows_between(top, bottom)` answers it for a stretch of
  content, `Placed::sheet_rows(segment)` for one sheet.

Every caller that takes a range of rows from a height, or iterates one, and what it does in
a table (the list was made by `grep` for `row_at(`, `segment_starts()`, `segments()`,
`row_top(` and `rows.len()` in `crates/innerword-editor/src`, the layout's own building of
rows left out, and for `visible_range(` in every crate; the review found the last two
rows):

| Caller | Today | In a table |
|---|---|---|
| The rows planned on screen (`element.rs:509`): `placed.row_at(view_top)..placed.row_at(view_bottom) + 1`, handed to `plan_block`, the text rows (`element.rs:729-736`) and the selection's `row_rects` (`element.rs:650`) | a contiguous range | `rows_between(view_top, view_bottom)`; the three take the window. |
| A selection that runs on into the next block (`element.rs:666-669`, `*row + 1 == block_layout.rows.len()`) | "this block's last row" | the table's last band (its bottom), which need not hold the last row in reading order. |
| The print pass (`print.rs:448`, `segment_starts()`; `:552-560`, `for row_ix in rows[0]..rows[1]`) | each sheet's rows as a contiguous range | `sheet_rows(segment)`, and the repeated header's rows at its place (4.4, 4.10). |
| `visible_rows` (`movement.rs:158-200`; `row_at` at `:177`, the loop at `:180`, the fallback at `:191`) | the rows between `row_at(top)` and `row_at(bottom)` | `rows_between`, ordered top to bottom, then left to right (Vim's `H`, `M`, `L` read them in that order). |
| `rows_within` and `move_rows` (`movement.rs:281-316`, `:211`) | `row ± 1` | `vertical_neighbour` (4.6). |
| `segment_starts` (`layout/mod.rs:1510`), `segments` (`:1526`, a segment's bottom is `row_top(rows.end - 1)` at `:1536`), `on_sheet` (`:1489`), `row_page` (`:1470`) | row indices of the shifts | band indices: `RowShift::first_row` counts bands (4.3), a segment's bottom is the bottom of its last band, `row_page(row)` looks up `rows[row].band`; `segments` also says where a repeated header stands (4.10). |
| `row_at` (`layout/mod.rs:1547`) | divides a height by one line height | the band at or above the height (a binary search in the band tops); the callers that want a row and not a band ask `row_at_point(x, y)` (4.5): hit-testing (`geometry.rs:234`, `:259-260`) and the zoom's anchor under the pointer (`zoom.rs:261`). `visible_range` (`geometry.rs:279-293`) is the next row. |
| `Editor::visible_range` (`geometry.rs:279-293`: one `TextRange`, from the start of the row at the top of the view to the end of the row at its bottom) | the positions on screen, exactly | One range cannot say it: in a tall row the lines in view are A10..A20, B10..B20, C10..C20, not one interval. With the first column at each edge, a match in view in column B lies outside the range; with the widest range, A30, below the view, lies inside it. So it is split in two (stage 2d: the viewport's `RowWindow` per block, `rows_between`; stage 3a: the editor's two queries). `visible_range` stays, defined as a range that **holds** every position on screen (in a table: from the smallest start to the largest end among the rows in view), for the callers that want the stretch of blocks to work on: spelling's first pass over what is on screen (`crates/innerword-spell/src/work.rs:109`, which checks those blocks first; a few lines more is harmless) and the scripted runs' report (`crates/innerword-app/src/automation.rs:1539`). The new **`Editor::is_on_screen(range: TextRange) -> bool`** answers "are both ends of this range in a row in view", asking the `RowWindow` of each end's block to `contains` the end's row (`row_for_offset`), for the callers that decide whether to scroll: find's `select_match` (`crates/innerword-editor-tools/src/find.rs:617-628`, `visible.start <= found.start && found.end <= visible.end`; stage 4a) and spelling's next and previous misspelling (`crates/innerword-spell/src/navigate.rs:98-110`, `visible.contains(range.start) && visible.contains(range.end)`; stage 4b). Outside tables it answers what the old comparison answered. The doc comment that names it (`crates/innerword-editor/src/spelling.rs:26`) and the spelling demo's script (`crates/innerword-spell/examples/spell_demo/automation.rs:248`) follow in 4b. |
| Room under the last line in flow view (`scroll.rs:463-466`: `position.block + 1 == document.block_count() && row_for_caret(..) + 1 == rows.len()`, `PendingScroll::Writing`) | the caret is on the document's last line | in a table that ends the document "the last line" is the caret's row being in the table's **last band** (the band index), not the last row in reading order: with the caret on the last line of the first cell of a last table row whose second cell is longer, the old test says "not the last line" and the room is not kept, and on the last line of the last cell of a last row whose first cell is longer, it says "the last line" although lines are below. Stage 2d, with `writing_in_the_lowest_line_of_a_table_that_ends_the_document_keeps_room_under_it`. |
| `Placed::bottom` (`layout/mod.rs:1571`, `row_top(last row)`) | the last row's bottom | the last band's: in reading order the last row is the last cell's last line, which is not the lowest when another cell of the last table row has more lines. |
| `rects_for_range` (`layout/block.rs:1578`): rows from `row_for_offset(start)` to the window's end, stopping at the first row that starts past the range | needs rows in byte order | the same walk, still in byte order, keeping the rows the window `contains`. |
| `row_top` of one row (`scroll.rs:369`, `stats.rs:89`, `decorations.rs:374`, `element.rs:733`, `:948`, `movement.rs:294`, `:316`) | that row's top | unchanged: `row_top` is band-aware (4.3). |

Stage 2d makes these changes and holds them with
`the_viewport_paints_every_visible_line_of_a_tall_row` (a row of three cells, forty lines
each, scrolled so the view cuts through it), `a_row_broken_over_two_sheets_has_each_line_on_one_sheet`
(screen and print alike) and the placements of documents without tables unchanged. Stage
3a adds `Editor::is_on_screen` with
`a_match_in_the_second_column_of_a_tall_row_in_view_is_on_screen` and
`an_offscreen_line_of_the_first_column_is_not_on_screen` (the same row of three cells,
the view cutting through it); stage 4a holds find with
`finding_a_match_in_the_second_column_of_a_tall_row_in_view_does_not_scroll`, stage 4b
spelling with `the_next_misspelling_in_view_in_a_second_column_does_not_scroll`.

### 4.10 The header row on later sheets

In page view, in print and in the PDF export, a table with a header row that runs onto
another sheet shows its header row again at the top of each later sheet, as Word does with
"repeat as header row" and as the DOCX asks Word to (6.3). Flow view has no sheets and
never repeats it.

- **What the copy is: a picture of the header, drawn only.** It is not text of the
  document and not a row of the layout. It is never a caret position, no movement stops on
  it (`up` from the first row below it goes to the last row of the sheet before, as without
  it), nothing is drawn on it but the header itself: no selection tint (the header row may
  be selected, the copy shows it plain), no find marks, no spelling marks, no comment
  tints, no hover. Links in it are drawn as links and open nothing.
- **The pointer on it**: the arrow cursor (it is not text), the resize cursor over its
  column borders, which drag as anywhere on the table (4.11). A press on it acts as a
  press on the first line of the row below it on that sheet, at the same x: a click puts
  the caret there, a drag selects from there, a right-click opens the table's menu for that
  cell. It does not go to the real header row: that is pages back, and the caret going
  there would scroll the view away from where the writer is. A writer who wants to change
  the header's words edits them in the header row itself, where they change on every copy.
- **Where it goes, and the bands.** The copy is as tall as the header row: its bands times
  the line height, its paddings and the double rule under it. `place_table_paged` (4.3)
  takes the height on each later sheet: the room for rows there is the sheet's text area
  less the copy, and the `RowShift` that moves the table's first band on that sheet down
  carries the copy's height on top of what it carried, so that band's `row_top` is the
  text area's top plus the copy. Whether a row fits on a sheet is judged against that room
  (a row "fits" when it is no taller than the text area less the copy). `Placed::segments`
  says, for each later segment, the y where its copy stands; the grid (4.4), the text (the
  header row's own shaped rows, painted at the copy's y instead of their own) and the hit
  zones (4.5, 4.11) take it from there. The text area does not change for the blocks after
  the table: they follow the table's last band as before.
- **Kept with the row after it**: a table with a header row starts on a sheet only where
  the header row and the first line of the row after it fit (4.3), so a header never stands
  at the foot of a sheet with its copy at the head of the next. **The escape**: when the
  two are taller than a fresh sheet's text area, keeping them together cannot succeed on
  any sheet, so the table starts where it falls and the header breaks between its bands
  like any row taller than a sheet (4.3). Such a header is far over the third of the next
  point, so it is never repeated. Stage 2d, with
  `a_header_taller_than_a_sheet_starts_where_it_falls_and_is_not_repeated` and
  `a_first_row_taller_than_a_sheet_does_not_leave_a_sheet_empty`.
- **A header too tall to repeat.** A header row taller than **a third of the sheet's text
  area** is not repeated anywhere in that table (on A4 that is eight or nine lines of body
  text at the default size): repeating it would leave less than two thirds of every
  later sheet for rows, and a header taller than a sheet would need a sheet of its own each
  time. The rule is per table, so the sheets of one table never differ; a header row that
  shrinks below the third (a line removed) is repeated again at the next layout. A table
  without a header row, or with nothing but a header row, has no copy.
- **Paper is page view**: the print pass draws the copy where page view does (4.4), so a
  PDF's text has the header's words at the top of each later sheet of the table, as page
  view's sheet has, and the print tests' contract ("on each page the text page view has on
  it") holds with the copy in it.
- **Zoom** is free (4.7): the copy is placed in layout points like everything else.

Stage 2d places and paints the copy (screen and paper), stage 3a gives it its pointer.

### 4.11 Column widths: the drag and its keys

The model's side is 2.1 and 2.2: widths in thousandths of the table's width, as an
image's width is thousandths of the column (`ImageWidth`), the same share in flow view, on
a sheet, on paper and in a DOCX. None set means equal shares, which is what a new table, a
table read from Markdown and "Equal Column Widths" give. Why equal shares and not columns
sized to their contents (Apple Notes, a web page): a keystroke never moves a column's
edge, so typing reshapes the caret's cell only (4.2, risk 4), the rule needs no font and
reads the same on screen, on paper, in Word and after a round trip through Markdown, and it
is what Word ("AutoFit to Window"), Pages and Google Docs give a new table. Columns sized
to their contents are not in this version (section 7, and a question in section 10).

**With the pointer** (`crates/innerword-editor/src/mouse.rs`, beside the image's resize;
the precedent in every part):

- **Where**: an inner column border, the rule between column `j` and `j + 1`, over the
  table's whole height on every sheet it is on (the repeated header included), within 3
  window pixels of the rule at any zoom. The table's outer edges have no zone: a table is
  always as wide as the column.
- **The cursor** over the zone is `CursorStyle::ResizeColumn` (4.5); the zone wins over the
  I-beam of the text under it, as an image's handles win over the picture.
- **A press in the zone** starts a drag of that border; it does not move the caret or the
  selection, and a selection stays as it was.
- **During the drag** the border follows the pointer, trading width between columns `j`
  and `j + 1` only: the columns to the left and right of the pair do not move, so the
  writer sees the one edge they hold move. Each of the two keeps `MIN_COLUMN_WIDTH`; the
  share moves in steps of 5 thousandths and snaps to where the border stands under equal
  shares when it comes within the image's `SNAP_DISTANCE` (6 pixels, `mouse.rs:80`) of
  it. A chip near the pointer says the two shares
  ("35 % · 15 %"), as the image's chip says its width.
- **A preview, not an edit**: the layout lays the table out at the dragged widths
  (`DocumentLayout::set_table_preview(Some((block id, widths)), document)`, beside
  `set_image_preview`, `crates/innerword-editor/src/layout/mod.rs:971`, and built the same
  way: the block's cached layout is dropped and it is laid out again, what comes after it
  is placed again), and the cells of the two columns wrap anew and the text below follows.
  The document is not touched: nothing is edited, saved or added to the undo history while
  the drag lasts. A table that started without widths is previewed from its equal shares.
- **On release**, when the widths changed, one transaction sets them
  (`EditorState::set_column_widths(block, Some(widths))`): one undo step, and `cmd-z` puts
  the border back (to equal shares, for a table that had none set). Released where it
  started, nothing happens and no step is added.
- **`escape` during the drag** ends it with nothing changed: the editor's interceptor of
  `escape` for the length of a drag (`mouse.rs:84`, `watch_escape` at `:759`) does for the
  border what it does for an image. A drag that loses its button outside the window ends
  as a release does, as an image's resize does.
- **The table changes shape during the drag**: an agent's change taken in
  (`Editor::adopt_document`), an undo or a command of the menu bar run while the button is
  held can add or remove a column, or remove the table. The preview's widths are one per
  column of the table as it was at the press, and set against another table they would be
  laid out wrong and stored with the wrong count. The image's precedent ends its drag only
  when its block is gone (`resize_image_to_pointer`, `mouse.rs:863-873`, `cancel_image_drag`)
  and stores by block id on release (`finish_image_resize`, `:902-912`, `block_index` and
  `set_image_width`). The border's drag keeps the block id **and the number of columns** at
  the press; every pointer move and the release first find the block by its id and compare
  its number of columns, and **when the block is gone or the count differs the drag ends as
  `escape` ends it**: the preview cleared (`set_table_preview(None, ..)`), nothing stored,
  the cursor back. A change that keeps the count (an agent's change of a cell's words)
  goes on with the drag; the release stores the widths by block id against the table as it
  is then. Stage 3a, with `a_border_drag_ends_when_the_table_changes_shape_meanwhile` (a
  column added by an adopted change during the drag: no widths stored, the preview gone, the
  table as the change left it) and `a_border_drag_ends_when_its_table_is_removed`.
- **Vim mode** changes nothing of it (it is the pointer's), and a compact editor has no
  tables.

**With the keyboard** (product rule 1), on the caret's column or the covered columns:
"Wider Column" and "Narrower Column" (5 % of the table, taken from or given to the other
columns in proportion, 3.7) and "Equal Column Widths" (back to equal shares), from the
palette, Format > Table, the text menu's Table submenu, the format menu and the status
bar's Table menu (5.3). **No default key**: the honest chords are taken. `cmd-alt-left` /
`cmd-alt-right` widen and narrow the library sidebar (`crates/innerword-app/src/actions.rs:208`),
`cmd-shift-,` / `cmd-shift-.` are the text size, which a table keeps (3.2), and `alt-left`
/ `alt-right` are word moves; a key for a column's width is one the writer can give it
("Changing keys"). The two are each one undo step per press, as the image's sizes are.

**What carries the widths elsewhere**: a DOCX writes them (the `w:gridCol` of each column
and the `w:tcW` of each cell, from `Table::widths`, so a table without widths set is written
with equal columns, 6.3). Markdown has no place for a width: they are dropped when a table
is written (6.1) and a table read from Markdown has none set (6.2). Agents see them only in
`--format json`, the stored JSON (2.3), and cannot set them; a rewrite keeps them while the
number of columns stays and drops them when it changes (6.6). The plain text has no
widths. A scripted run sets them with `table:widths:<w1>,<w2>,…` or `table:widths:equal`
(stage 5), there being no pointer steps.

## 5. Commands, keys, menus

### 5.1 The commands

All in the `editor` namespace (`crates/innerword-editor/src/actions.rs`), in a new palette
category "Table" (`crates/innerword-editor/src/commands.rs`), with no default key:

| Action | Title (palette, list of shortcuts) | Keywords |
|---|---|---|
| `InsertTable` | Insert Table | grid, rows, columns, cells, spreadsheet |
| `InsertRowAbove` | Insert Row Above | table |
| `InsertRowBelow` | Insert Row Below | table |
| `InsertColumnLeft` | Insert Column Left | table |
| `InsertColumnRight` | Insert Column Right | table |
| `DeleteRow` | Delete Row | table, remove |
| `DeleteColumn` | Delete Column | table, remove |
| `DeleteTable` | Delete Table | remove |
| `ToggleHeaderRow` | Header Row | table, heading, title row |
| `WidenColumn` | Wider Column | table, width, resize, larger |
| `NarrowColumn` | Narrower Column | table, width, resize, smaller |
| `EqualColumnWidths` | Equal Column Widths | table, width, automatic, even, distribute, reset |
| `SelectTable` | Select Table | cells |
| `ParagraphAboveTable` | Paragraph Above Table | line, before |
| `ParagraphBelowTable` | Paragraph Below Table | line, after, leave |

Five titles change, because the commands do the table's thing in a table and the list of
shortcuts finds a command by its title (the precedent is "Larger Text or Image",
`crates/innerword-editor/src/commands.rs:65`):

| Action | Today | New title |
|---|---|---|
| `Indent` (`tab`, `cmd-]`) | Indent | Indent or Next Cell |
| `Outdent` (`shift-tab`, `cmd-[`) | Outdent | Outdent or Previous Cell |
| `MoveBlockUp` (`alt-up`) | Move Block Up | Move Block or Rows Up |
| `MoveBlockDown` (`alt-down`) | Move Block Down | Move Block or Rows Down |
| `InsertPageBreak` (`cmd-enter`) | Page Break | Page Break or Paragraph Below Table |

The menu bar keeps its labels ("Indent", "Move Block Up", "Page Break"). Insert > Page
Break runs `InsertPageBreak` (`crates/innerword-app/src/menus.rs:349`), so in a table it
makes the paragraph below the table as `cmd-enter` does, and run again there it makes the
page break straight below the table (3.2, 3.8): no path puts a page break inside a table,
and none needs another command to put one below it.

The user's answers to the first version change no count: the input rule that is gone was
no command, the drag of a border is the pointer's way to what "Wider Column" and "Narrower
Column" already did, and the way back to equal widths is the command the first version
called "Even Column Widths", renamed "Equal Column Widths" (it now removes the widths that
were set, 3.7). The repeated header is how page view lays a table out, not a command.

### 5.2 Default keys and collisions

**No new default key**, so nothing collides with the tables of CLAUDE.md ("Default
keymap"). Why the table reuses keys through the commands that have them, and does not bind
them again in a key context of its own (`Editor && in_table`):

- One precedent already: `cmd-shift-.` is "Larger Text or Image".
- A key context of its own would need a place name ("In a table") in
  `shortcuts::Place::of_predicate` (`crates/innerword-app/src/shortcuts.rs:236`) and lines
  in `keymap::places` (`crates/innerword-app/src/keymap.rs`, from `:144`), and `tab` would
  then be two commands in two places (the list would say "Keep Both" about the defaults).
- The menu bar shows beside an item the key the list shows (`menus::menu_key_bindings`,
  CLAUDE.md "The key beside a menu bar item"), and AppKit runs an enabled item on that key
  where GPUI has no binding: "Move Row Up" on `alt-up` in the menu bar would run in the
  library. Keeping the keys on the existing items avoids a rule against it.
- A key context set from the caret is read from the last frame (4.8): a `down` then `tab`
  typed faster than a frame would indent.

The user can still give each of the 15 commands a key of their own (CLAUDE.md, "Changing
keys"): their home context is `Editor` (`HOME_CONTEXTS`, `keymap.rs:83`, by the namespace),
so such a key works in the text and, outside a table, says what it needs (5.5).

### 5.3 Menus

- **The menu bar** (`crates/innerword-app/src/menus.rs`): Insert > Table (after Page
  Break, `menus.rs:345`); Format > Table, a submenu after Image (`menus.rs:315`): Insert Row
  Above, Insert Row Below, Insert Column Left, Insert Column Right, separator, Delete Row,
  Delete Column, Delete Table, separator, Header Row, separator, Wider Column, Narrower
  Column, Equal Column Widths, separator, Select Table, Paragraph Above Table, Paragraph
  Below Table. Column alignment is Format > Align. GPUI's menu items carry no check marks
  (CLAUDE.md, "Mouse"): Header Row is not checked there; the context menu and the format
  menu check it.
- **The text's context menu** (`crates/innerword-editor-tools/src/text_menu.rs`): with the
  caret or a selection in a table, a "Table" submenu after "Insert" with the items of
  Format > Table and an "Align Column" row (Left, Centre, Right, the one in force checked)
  and "Header Row" checked while on. "Paragraph Above" / "Paragraph Below" of void blocks
  (`text_menu.rs:597`) are not shown in a table (they are the line break and new paragraph
  there); the submenu has its own two.
- **The format menu** (`cmd-.`, `crates/innerword-editor-tools/src/format_menu.rs`): in a
  table it leads with a "Table" section, as a selected image's menu is the image's
  (`format_menu.rs:1-13`): the rows of the submenu, with Header Row and the column's
  alignment checked; then the inline formatting rows; no Turn Into rows, no Justify.
- **The insert menu** (`/`, `crates/innerword-editor-tools/src/insert_menu.rs:130`): a row
  "Table" (keywords "grid rows columns cells spreadsheet", detail "3 × 3") after "Code
  block". It does not open in a table (3.2).
- **The format bar** (`crates/innerword-editor-tools/src/format_bar.rs`): over a mouse
  selection in a table its Turn Into button reads "Table" and opens the table's submenu
  (`format_bar.rs:480-487` names the block kind).
- **The visible control** (product rule 1: "a small visible control wherever a
  right-click would not be discovered"): a status bar item **"Table"** while the caret is in
  a table, with the caret's place ("Table, row 2 of 5"), whose click or right-click opens
  the table's menu (a new `MenuKind::Table` in `crates/innerword-app/src/workspace/menus.rs`).
  The status bar already carries the items of what the caret is in (the counts, the page,
  the zoom); a control drawn beside the table would cover the neighbouring text in a narrow
  window and would need an overlay inside the editor's element.

### 5.4 The list of shortcuts and the palette

- The 15 commands are rows "In the text" and entries of the shortcuts file (each one key
  context, `Editor`). Expected: 458 rows with the assistant (443 + 15), 427 without
  (412 + 15), 440 entries (425 + 15), the same as before the revision (5.1). Stage 5
  counts them in a scripted run as before (`keys:cmd-/; state` with and without
  `INNER_WORD_ASSISTANT_FAKE=ready`, and the file
  written by "Export…") and writes the numbers into CLAUDE.md and the tests
  (`tests/suite/keybindings.rs`).
- No new key context, so `every_key_of_the_keymap_is_a_row_and_an_entry_of_the_file` and
  `two_rows_under_one_place_name_are_in_the_same_place` need nothing new: the `editor`
  namespace is in `KEY_GROUPS` already.
- The palette lists the table commands while a document is open (as the image commands),
  and Vim's `:` finds them by name (`:insertrowbelow`).

### 5.5 Outside a table

As the image commands do (`crates/innerword-app/src/workspace/images.rs:10-17`,
`SELECT_AN_IMAGE_FIRST`, `image_command_came_this_far`): the editor takes a table command
only while the caret is in a table and lets it travel on otherwise; at the workspace root
`Workspace::table_command_came_this_far` says "Put the caret in a table first." (a toast)
for the 14 commands that need a table. Turn Into in a table travels on the same way and
says "A table cannot be turned into another kind of block." `Workspace::forward_to_text`
(CLAUDE.md, "Commands for the text work wherever the keyboard is") passes the table
commands to the text with the other commands of the text.

## 6. Export, import, agents, the assistant

### 6.1 Markdown out (`crates/innerword-export/src/markdown/mod.rs:634-667`)

```markdown
| Item | Price |
| --- | ---: |
| Ink | 12 |
```

- One line per row; the delimiter row after the first says each column's alignment (`---`,
  `:---:`, `---:`). No padding to align the pipes: GFM does not need it and agents read it
  as well.
- A table without a header row is written with an empty header row (`|  |  |`), which is
  how GFM says "no header" and how Pandoc writes one; the importer reads an empty header
  row back as no header (6.2).
- A cell's text is the inline Markdown the exporter writes for any block (emphasis, code,
  links, `<u>`, `<mark>`, colours as `<span>`), with `|` escaped as `\|`
  (`escape_text`, `crates/innerword-export/src/markdown/escape.rs:169`, gets a table cell
  context) and a line break as `<br>`. Leading and trailing spaces of a cell are not
  written (GFM trims them).
- Comments in cells, written as HTML comments or footnotes as elsewhere, stay inline.
- Widths are not written: Markdown has no place for them (agents' rewrites keep them while
  the number of columns stays, 6.6).
- An empty table is written, as a table of empty cells: `is_blank_text`
  (`crates/innerword-export/src/common.rs:111`), which leaves blank lines out, is false for
  a table (2.2), so neither this exporter nor the plain-text one drops an empty 1 x 1 table
  and an agent that writes back what it read keeps it.

### 6.2 Markdown in (`crates/innerword-export/src/import/markdown.rs`)

- A GitHub table (`Options::ENABLE_TABLES`, `:255`) becomes a table block, in place of
  today's code block and its warning (`Table`, `:988`, and `table_event`, `:1730`, gather
  the cells already; they keep their formatting now instead of being flattened to text).
  The header row is the header, unless every cell of it is empty (then no header and no
  such row). Alignment from the delimiter row. `<br>` in a cell is a line break (the
  importer reads `<br>` already, `:1453`). An image in a cell stays a link with the
  `Image` warning, as an image in a heading or a quote does (`markdown.rs:86`).
- Widths: none set, so the columns are equal shares (4.11). (The first version of this
  design guessed widths from the length of the cells; a table that comes from Markdown now
  reads the same whether it was written here or elsewhere, and the writer drags a border
  where a column should be wider.)
- A table inside a list item or a quote (GFM allows both) cannot be one block of the
  document: it is kept as today, a code block of aligned text with the `Table` warning, as
  is a table past the limits of 2.5. `ImportWarningKind::Table`
  (`crates/innerword-export/src/import/mod.rs:132`) keeps its name and says that now.
- The exporter's output reads back to the same table (a test holds the round trip, widths
  aside).

### 6.3 DOCX (`crates/innerword-export/src/docx/body.rs:731-944`)

A `w:tbl` with `w:tblPr` (width 100 % of the text, `w:tblLayout w:type="fixed"`, single
borders of half a point in the theme's border grey on Paper, cell margins matching 4.1),
`w:tblGrid` with a `w:gridCol` per column in twips of the text width, from the widths in
force (`Table::widths`: the ones the writer set, or equal shares), and per row a `w:tr`
with `w:cantSplit` (Word then keeps a row on one page when it fits, which is 4.3's rule)
and, on the header row, `w:tblHeader` and a `w:shd` tint. A cell is a `w:tc` with its
`w:tcW` and one `w:p` aligned as its column, whose runs are written as a paragraph's are
(soft breaks as `w:br`, comments as comment ranges, the table's text size on every run),
with no space before or after the paragraph. `w:tblHeader` makes Word repeat the header
row on every page, as page view does (4.10); Word repeats a header that page view finds too
tall to repeat (over a third of a sheet), which the document can do nothing about and
section 7 lists for a person to look at.

### 6.4 Plain text, and the copies

`crates/innerword-export/src/plain.rs:184-216`: a table is its flat text (1.3), byte for
byte what `Document::plain_text` has for it: a tab between cells, a line break between
rows, a space for a line break inside a cell. That is also the plain text agents read
(6.6). An empty table is written (6.1, `is_blank_text`). "Copy as plain text" and "Copy as
Markdown" in the export picker write the same as the files.

### 6.5 PDF and print

The pages Print makes (section 4.4), the repeated header on each later sheet of a table
among them (4.10); the PDF export makes nothing of its own. A folder's PDF and its DOCX and
Markdown exports go through the same exporters.

### 6.6 Agents (`innerword-agent`, `innerword-mcp`, `innerword-cli`, `innerword-agent-setup`)

- **Reading**: `innerword get` gives Markdown with GFM tables (6.1); `--format text` the
  plain text, in which a row is a line, its cells are separated by tabs and a line break
  inside a cell is a space (the flat text, 1.3); `--format json` the stored JSON (2.3),
  the one place an agent sees column widths.
- **The plain text an agent reads is the text `edit` matches.** `render`
  (`crates/innerword-agent/src/write_text.rs:46`) makes the plain text with the plain-text
  exporter, and `edit` and comments match in `Document::plain_text` (`Flat::of`,
  `matching.rs:35`). The first version of this design had the exporter write a line break
  inside a cell as a space and `plain_text` keep it as `\n` (the review's S4): an agent that
  quoted a cell it had read would not have been found. Both now write the flat text of 1.3,
  and stage 3b's `the_plain_text_an_agent_reads_of_a_table_is_the_text_it_matches` holds
  them equal over tables with line breaks in cells, empty cells and formatting.
- **Writing**: `append`, `insert`, `replace-section`, `set` and the MCP tools that take
  Markdown make tables from GFM tables (`markdown_in::read_against`,
  `crates/innerword-agent/src/markdown_in.rs:54`, over the importer).
- **`edit`** (`matching::find`, `crates/innerword-agent/src/matching.rs:95`) matches in the
  plain text, in which a cell edge is a tab or a line break and the edge of the table
  block is the `\n` between blocks. So a match can run across cells, and also **into a
  table or out of one**: `--old "intro\nIte" --new "intro\nThi"`, over a paragraph
  "intro" and a table whose header row is "Item | Price", is the last word of the
  paragraph, the block edge and the first letters of the first cell. Unrefused it would go
  `replace_across` (`rewrite.rs:837-851`) -> `replace_range` -> with two blocks
  `delete_range_impl` then `insert_in_block` (`search_cmds.rs:44-52`): by 3.4 the end
  inside the table empties every cell of the rows it covers ("Price" too) and the new text
  lands in the paragraph above, against "an edit keeps what it does not change". **The
  rule: a match that touches a table block is taken only when it lies inside one cell**
  (both ends in the same cell of the same table block, by `Block::cell_at`). Any other
  match that touches a table, whether across cells, from text outside into a cell, from a
  cell out to text outside, or around a whole table with text on either side, is refused,
  as one that runs across an image is (`across_an_image`, `:276`; the check sits beside it,
  `matching::touches_a_table`, before `replace_across` is reached, so `replace_across` is
  never handed a range with an end in a table and another outside it). The sentence names
  the case and what to do: "the text to replace runs across cells of a table", "... runs
  into a table", "... runs out of a table" (as fits the match), then "; quote text within
  one cell, or give the whole table as Markdown as --old and the new table as --new".
  `Error::invalid`, exit code 2, as `ACROSS_AN_IMAGE` is (`write_text.rs:449`), so no new
  exit code. The one exception is the whole-table edit: an old text
  given as Markdown that is a whole GFM table, found as the plain text of a whole table
  block and nothing more; the edit then replaces that table with what the new text says
  (6.6's rewrite rules). `find` marks every occurrence the rule refuses
  (`Occurrence::across_cells`, beside `across_image`: true for across cells, into and out
  of a table), so an agent sees before it edits that `edit` would refuse it. Stage 3b, with
  `edit_from_a_paragraph_into_a_cell_is_refused`,
  `edit_from_a_cell_to_the_paragraph_below_is_refused`,
  `edit_across_cells_is_refused_and_says_what_to_do` and
  `find_marks_an_occurrence_into_or_out_of_a_table`, each checking that the document is
  unchanged and no version was kept.
- **Rewrites keep what they do not change** (`rewrite.rs`): a table's key
  (`KindKey`, `rewrite.rs:82`) is its number of columns, their alignments and its header
  flag, not its widths (Markdown does not say them, as an image's key is its picture and
  not its width). A table that reads the same is not touched; one of the same shape whose
  cells changed is edited cell by cell with the word-by-word rule of paragraphs
  (`edit_block`, `rewrite.rs:422`, applied to each cell's range), so the cells that did not
  change keep their colours, fonts and comments; one whose shape changed is replaced, its
  widths kept when its number of columns stayed and none set when it changed (a rewrite
  cannot tell which column was added or removed, so it does not guess). A replaced table's
  comment threads lose their anchors, as a replaced paragraph's do.
- **Widths are not an agent's to set** in this version: Markdown has no place for them and
  no tool takes them (section 7). An agent's table comes in with equal columns; the writer
  drags.
- **The live channel** goes to protocol 5 (2.6). Every operation on a document with a
  table runs both ways in the suites of `innerword-agent` and `innerword-cli`, and the two
  libraries are compared row by row, as for every operation today.
- **The skill** (`crates/innerword-agent-setup/src/skill_body.md`, after "Images", `:72`)
  gets a paragraph "Tables": as Markdown a table is a GitHub table, one without a header row
  has an empty first row; a cell holds one line of formatted text and `<br>` for a line
  break; in the plain text a row is a line, its cells are separated by tabs and a line
  break inside a cell reads as a space; `edit` changes the text inside one cell (a text to
  replace that runs across cells, or into or out of a table, is refused), and to
  change a table's shape you give the whole table as Markdown as `--old` and the new table
  as `--new`; the writer's column widths are kept when the number of columns stays, and an
  agent cannot set them. A test holds what the paragraph has to say, and its example runs
  against the built tool.
- **No new tool and no new exit code**; the MCP server keeps 41 tools.

### 6.7 The assistant

- **The side chat** is sent the document as Markdown (`apply::document_markdown`,
  `crates/innerword-app/src/assistant/apply.rs:60`): tables are GFM tables in it. The
  prompts are not changed: the models read and write GFM tables without being told.
- **The quick chat** is sent the selected text: in a table, the covered cells as
  tab-separated rows (1.3), read from the covered pieces (3.5), not from the byte range
  between anchor and head.
- **Applying an answer** with the selection's start in a table goes the way a paste goes
  (3.6, a paste over covered cells included), as an answer in a code block does today.
  - The side chat's Insert at Caret and Replace Selection: `insert_fragment`
    (`crates/innerword-app/src/assistant/apply.rs:235`) takes its `in_code` branch for a
    table too (`state.paste(fragment)`), before its running-text and whole-blocks paths.
  - **The quick chat's Replace Selection** (`replace_selection`,
    `crates/innerword-assistant-quick/src/apply.rs:110`) treats only a code block
    specially today. An answer of several blocks, or one table (no longer inline, 2.7),
    takes `Replacement::Blocks` and `replace_with_blocks` (`apply.rs:150-170`), which
    calls `insert_paragraph_break` (`:160-166`): in a cell that is a line break, so the
    selected words would go, a stray line break would stay in the cell and the answer
    would land below the table. So a target in a table is the code block's case:
    `Replacement::Inline(fragment)` and `state.paste`, which puts several blocks into the
    cell as running text joined by line breaks and fills the grid with a table (3.6);
    `replace_with_blocks` is never reached with a selection in a table. Its Insert Below
    (`insert_below`, `:184`) already puts whole blocks after the block the selection ends
    in, which for a cell is below the table: unchanged.
  - An answer that holds a GFM table, applied outside a table, brings the table in as a
    block (with equal columns, 6.2); an answer that is nothing but one table is not
    running text (`Fragment::is_inline` is false for it, 2.7), so it is never put into the
    paragraph at the caret.
  - Stage 5, with `quick_chat_replace_selection_in_a_cell_stays_in_the_cell` (an answer of
    two paragraphs: the cell holds them with a line break, no stray break, nothing below
    the table), `quick_chat_replace_selection_with_a_table_fills_the_grid` and
    `side_chat_replace_over_a_rectangle_fills_the_first_cell`.
- Drawings and whiteboards: nothing changes.

### 6.8 The library

The store stores the document's JSON and its plain text (`StoredForm::of`,
`crates/innerword-app/src/document_io.rs:29`) and reads one more token (2.6). Search finds
the words of cells (1.3). Nothing else of the library changes.

## 7. Not in this version, and what only a person can check

**Not in this version**:

- Merged cells; a table inside a cell; lists, headings, quotes, code blocks, dividers or
  images inside a cell (GFM's cells are inline, and Markdown is how agents and the
  assistant read).
- Dragging a row (to move it or to set its height) or the table's outer edges; a handle on
  the grid other than the inner column borders (4.11).
- Columns sized to their contents (Apple Notes, a web page): columns are equal until the
  writer sets them (4.11).
- Column widths from agents or from Markdown (no syntax carries them).
- A switch per table for the repeated header row: a header row is repeated on later sheets
  whenever it is no taller than a third of the sheet (4.10); more than one header row.
- An input rule that makes a table of a typed line of pipes (`| a | b |` and Enter): not
  wanted (the user's answer, section 10).
- Cell shading, border styles, colours of the grid, vertical alignment other than top, a
  height for a row, cell padding the writer chooses, table styles.
- A table narrower than the column, or aligned or indented in the column.
- A text size per cell (GPUI shapes a line at one size; the table has one).
- Sorting, formulas, a caption.
- Turning tab-separated text into a table outside a table, or a table into text.
- A table on the clipboard as HTML or RTF for Pages, Word or Numbers (GPUI writes text and
  the app's metadata only; other apps get tab-separated text).
- More than 20 columns or 1,000 rows made in the app.
- A table in a whiteboard, a page, a comment or the assistant's composer.
- Vim text objects for cells, rows or columns.
- Accessibility: there is none in the app (CLAUDE.md, "Images").

**Checked by a person only, or by nothing**:

- An input method in a cell (Japanese, Chinese, the accent menu) in a real active window:
  the cell as the input method's document (3.3).
- `tab` and `shift-tab` in a table with a real keyboard, with Vim mode off and on.
- Pasting from Numbers, Excel and Google Sheets (what they put on the pasteboard: text with
  tabs, quoted cells with line breaks), and pasting a table here into Numbers, Pages and
  Word.
- A DOCX with tables opened in Word, Pages and LibreOffice: widths set and equal, borders,
  the header row repeated (and a header taller than a third of a page, which Word repeats
  and page view does not), a row kept on a page.
- Dragging across cells with a real pointer; a right-click in a cell; the status bar
  item's menu.
- Dragging a column border with a real pointer and a trackpad: the resize cursor where the
  zone begins, the chip, the snap, `escape` mid-drag, a release outside the window, a drag
  on a repeated header (the editor's tests call what the listeners call, as for an image's
  resize; no scripted run has pointer steps).
- The repeated header in a real print panel's preview and in Preview.app's view of an
  exported PDF; the arrow cursor over it.
- The print panel with a table (as every print panel: CLAUDE.md, "Printing").
- Everything on an Intel Mac.

## 8. The build: stages

Each stage is a set of crates one agent owns alone, with its deliverables, the tests that
hold them, and a gate: `cargo test -p <crate>` for each of its crates
(`CARGO_TARGET_DIR=target-pure` for the pure ones), and `cargo build -p innerword-app`
for every stage (the app links every crate of the plan). Every stage
commits its milestones as CLAUDE.md says ("Commits are incremental"), checks `df -h .`
before a large build ("The disk is the limit"), and leaves no placeholder behaviour behind
except the one stage 1 names. The importer makes tables from stage 2b on, so between 2b
and the later stages a document an agent or an import made can hold a table that the
editor shows with stage 1's fallback (its cells as lines of a paragraph) and that Vim's
`dd` would remove whole (until 4c). That is a state of the main branch for a few days,
never of a release: nobody ships between stages, and Insert Table reaches the menus only
in stage 5.

```
1 core: the model ──┬─> 2a core: editing engine ────┬─> 3a editor: interaction ──┬─> 4a editor-tools ─┐
                    ├─> 2b export                   │                            ├─> 4b spell         │
                    ├─> 2c store                    │                            ├─> 4c vim           ├─> 5 app, CLAUDE.md
                    └─> 2d editor: layout, paper ───┘                            └─> 4d comments      │
                        2a, 2b and 2c done ─────────────> 3b agents ────────────────────────────────┘
```

### Stage 1: the model and its format (`innerword-core`; alone in the workspace)

Deliverables: `table.rs` (2.1: the alignments, the widths as `Option`, `Table::widths`),
`BlockKind::Table`, the block's table methods (`cell_pieces` among them) and invariants
(2.2) in `check`, `repair`, the mutators and `is_empty`; `replace_text` on a table, cell by
cell or nothing (2.2); JSON version 3 with widths written only when set (2.3, 2.4); the
flat text (1.3) in `plain_text`, `text_in` and `Fragment::to_plain_text`; `Stats::of_text`,
`Document::title`, `text::line_start` / `line_end` / `char_class` (1.3);
`Document::moved` word moves by cell (3.2); `BlockKind::stands_apart` and every guard of
2.7 that keeps a merge, a split or a slice away from a table (`join`, the inline paste and
`Fragment::is_inline`, the paste's last block, `convert_blocks`' code run,
`merge_with_next`, `delete_range_impl`'s merge) with the debug assertions of 2.2, so no
merge reaches a table before stage 2a exists. The new arms of every `match` on `BlockKind`
outside the crate (the exporters, `decorations.rs:584`, `layout/style.rs:397`,
`format_bar.rs:480`, `pdf_export.rs`, the examples and test harnesses): the honest fallback
until their stage, the cells' flat text in the exporters, and in the editor a paragraph's
metrics with the text shaped in its flat form (the same offsets), so no control character
reaches the text system. That is the one placeholder of the plan, unreachable from the
app, and each later stage replaces its own.

Tests (`crates/innerword-core`): `a_table_reads_back_as_written`,
`a_table_without_widths_is_written_without_them_and_reads_back_without_them`,
`a_document_with_a_table_is_version_3_and_one_without_is_written_as_before`,
`an_older_reader_refuses_version_3`, `reading_a_damaged_table_keeps_the_text_of_every_cell`
(short rows, long rows, missing columns, widths on some columns only, widths that do not
sum, more than 20 columns), `typed_pasted_and_imported_text_never_makes_a_separator`,
`removing_text_across_cells_keeps_the_shape`, `formatting_never_lands_on_a_separator`,
`a_replacement_across_cells_that_lines_up_keeps_each_cell_and_its_formatting`,
`a_replacement_across_cells_that_does_not_line_up_changes_nothing`,
`a_tab_in_a_cell_becomes_a_space`, `a_one_by_one_empty_table_is_not_an_empty_block`,
`the_flat_text_of_a_table_has_the_length_of_its_text` (a line break in a cell is a space
in it), `the_title_never_comes_from_a_table`,
`a_table_counts_its_words_and_not_its_separators`, `a_search_never_matches_across_a_cell_edge`,
`left_and_right_cross_a_cell_edge_in_one_step`, `a_fragment_of_one_table_is_not_inline`,
`no_merge_split_or_slice_reaches_into_a_table` (one case for each row of 2.7).

Gate: `CARGO_TARGET_DIR=target-pure cargo test -p innerword-core`;
`CARGO_TARGET_DIR=target-pure cargo build -p innerword-cli`; `cargo build -p innerword-app`.

### Stage 2a: the editing engine (`innerword-core`)

After stage 1; beside 2b, 2c and 2d. Deliverables: 3.1 to 3.9 in `EditorState`: next and
previous cell in `indent` / `outdent`, Enter and soft breaks in a cell, 3.4's deletion
rule with its definition of "inside" at the top of `delete_range_impl` and
`covered_cells`, Select All over a table that opens or closes the document, 3.5's coverage
(`covered_cells`, `selected_ranges`) and the readers of the selection that are the engine's
(`selected_text`, `selection_stats`), copy, cut and paste with grid filling and growth, the
paste of a table outside a table (2.7), Turn Into over a selection with a table in it, the
shape commands with their limits, the three width commands and the widths kept through
every shape change (2.2, 3.7), alignment of columns, move rows, insert table and where it
goes, paragraphs above and below, the edges of Backspace and Delete next to a table,
`inherited_attrs` by cell, `replace_range` answering `false` when a replacement across
cells is refused (with `table::ACROSS_CELLS`, the sentence 3.10 gives a later caller), the
empty 1 x 1 table's rule of 3.4 (a range's start there is after the table, its end before
it), a paste over covered cells (3.6: delete first, then the paste where typing would go),
and `InsertPageBreak` in a table making the paragraph below it (3.8). Commit first what stage 3a asks of the engine (`covered_cells`,
`table_at_caret`, `set_column_widths`, the shape commands' signatures), so the editor can
build against it while the rest is finished.

Tests: `tab_walks_the_cells_and_adds_a_row_at_the_end`,
`shift_tab_in_the_first_cell_changes_nothing`, `enter_in_a_cell_is_a_line_break_in_it`,
`enter_at_the_start_of_a_table_that_opens_the_document_makes_a_paragraph_above`,
`a_typed_line_of_pipes_and_enter_stay_text`,
`backspace_at_a_cell_start_changes_nothing`, `backspace_below_a_table_goes_into_its_last_cell`,
`delete_above_a_table_goes_into_its_first_cell`,
`delete_in_an_empty_one_by_one_table_above_text_keeps_the_table` (the `delete_forward`
branch of `text_cmds.rs:649`),
`text_deletion_never_changes_the_shape_of_a_table`,
`a_selection_from_outside_to_outside_removes_the_table`,
`a_range_from_a_tables_start_to_text_below_removes_the_table`,
`a_range_from_text_above_to_a_tables_start_leaves_the_table`,
`select_all_and_delete_empties_a_document_that_begins_and_ends_with_a_table`,
`select_all_in_a_document_that_is_one_table_empties_its_cells`,
`a_rectangle_is_formatted_cell_by_cell`, `a_comment_over_cells_anchors_in_each_cell`,
`the_selected_text_and_the_count_of_a_rectangle_are_its_cells`,
`copy_of_cells_is_a_table_of_those_cells`, `pasting_tab_separated_text_fills_and_grows_the_grid`,
`pasting_copied_cells_outside_a_table_inserts_a_table_block`,
`pasting_copied_cells_into_a_paragraph_never_puts_a_separator_in_it`,
`turn_into_code_over_a_selection_with_a_table_leaves_the_table` (the table first, in the
middle and last in the selection),
`recasing_across_cells_keeps_each_cells_text` (`replace_range` with the upper case of the
flat text of three cells),
`a_pasted_table_is_never_cut`, `every_shape_command_is_one_undo_step`,
`wider_narrower_and_equal_column_widths`, `a_new_column_takes_an_equal_share_of_set_widths`,
`typing_at_a_cell_start_takes_that_cells_formatting`,
`inserting_a_table_last_keeps_a_paragraph_after_it`,
`a_divider_or_image_inserted_in_a_table_goes_below_it`,
`page_break_in_a_table_makes_a_paragraph_below_and_twice_a_page_break_below`,
`a_range_that_only_touches_an_empty_one_by_one_table_leaves_it` (a range from text above
to its one position, and one from it to text below),
`a_paste_of_text_over_a_rectangle_empties_it_and_fills_the_first_cell`,
`a_paste_of_a_smaller_table_over_a_rectangle_leaves_the_rest_empty`,
`random_edits_and_commands_keep_every_invariant_and_every_cells_text` (a property test:
random sequences of typing, deletion, selection, Select All, paste, Turn Into, case changes
through `replace_range` and shape and width commands on documents with tables,
`Block::check` after each, and no cell text lost by an operation that is not meant to
remove it).

Gate: `CARGO_TARGET_DIR=target-pure cargo test -p innerword-core`;
`cargo build -p innerword-app`.

### Stage 2b: export and import (`innerword-export`)

After stage 1; beside 2a, 2c and 2d. Deliverables: 6.1 to 6.4: `is_blank_text` false for a
table, the flat text in the plain-text export, the DOCX's widths in force and its header
row, a table read from Markdown with no widths set.

Tests: `a_table_round_trips_through_markdown`,
`a_headerless_table_is_written_with_an_empty_header_and_read_back_without_one`,
`pipes_line_breaks_and_formatting_in_cells_round_trip`, `a_gfm_table_becomes_a_table`,
`a_markdown_table_comes_in_without_widths`,
`an_empty_table_is_exported_and_never_taken_for_a_blank_line` (Markdown and plain text),
`a_table_in_a_list_or_a_quote_stays_text_with_a_warning`,
`a_table_past_the_limits_stays_text_with_a_warning`,
`the_docx_has_the_grid_the_header_and_the_borders` (the XML of the document part read
back), `the_docx_writes_set_widths_and_equal_ones`,
`the_plain_text_export_of_a_table_is_its_flat_text` (against `Document::plain_text`). And a
sample DOCX written to a temporary directory for a person to open in Word and Pages
(section 7).

Gate: `CARGO_TARGET_DIR=target-pure cargo test -p innerword-export`;
`cargo build -p innerword-app`.

### Stage 2c: the store (`innerword-store`)

After stage 1 (it needs nothing of it, only the token); beside the others. Deliverables:
`V6`, `take_steps_up_to`, one helper that looks for the token, called by `create_document`
and `save_document` and by nothing that writes a page or a whiteboard (2.6).

Tests: `a_library_without_a_table_stays_at_schema_5`,
`the_first_document_with_a_table_takes_the_library_to_6_whether_created_or_saved`,
`a_page_or_a_whiteboard_whose_content_holds_the_token_takes_no_step`,
`a_version_that_knows_5_refuses_a_library_at_6`,
`a_whiteboard_takes_the_library_to_5_and_no_further`, `a_rolled_back_save_takes_no_step`.

Gate: `CARGO_TARGET_DIR=target-pure cargo test -p innerword-store`; `cargo build -p innerword-app`.

### Stage 2d: layout, painting and paper (`innerword-editor`)

After stage 1; beside 2a, 2b and 2c. Deliverables: 4.1 to 4.4, 4.7 and 4.9:
`layout/table.rs`, bands and the band index, `Measure` and the slot's row heights,
`place_table_paged`, the band-aware `Placed`, `RowWindow` and every caller of 4.9's table
(the print pass among them), the grid in `plan_block`, the theme token for the header's
tint (a small additive change to `innerword-ui`'s theme, nobody else working there at that
moment, or reported as CLAUDE.md says), estimates, reuse of unchanged cells; 4.10's
placement and painting of the repeated header on screen and on paper, with the
fresh-sheet escape of 4.3 and 4.10 (a first row, or a header with the next row's first
line, taller than a sheet starts where it falls); the viewport's `RowWindow` per block
that `Editor::is_on_screen` asks (4.9; `visible_range` redefined as a range that holds the
view), and the room under the last line in flow view by the table's last band
(`scroll.rs:463-466`, 4.9); 4.11's layout half, `DocumentLayout::set_table_preview`. The
table's interaction is stage 3a; a table shows and prints here.

Tests (`crates/innerword-editor/tests`): `a_table_is_laid_out_in_its_cells`,
`a_cells_text_is_aligned_as_its_column`,
`equal_shares_and_set_widths_lay_out_as_their_thousandths`,
`a_table_row_moves_to_the_next_sheet_whole`,
`a_row_taller_than_a_sheet_breaks_between_its_lines`,
`a_row_broken_over_two_sheets_has_each_line_on_one_sheet` (screen and print),
`the_viewport_paints_every_visible_line_of_a_tall_row`, `a_tables_bottom_is_its_lowest_band`,
`the_header_row_is_drawn_again_at_the_top_of_each_later_sheet`,
`the_rows_after_a_repeated_header_start_below_it`,
`a_header_taller_than_a_third_of_a_sheet_is_not_repeated`,
`a_header_row_keeps_with_the_row_after_it`,
`a_header_taller_than_a_sheet_starts_where_it_falls_and_is_not_repeated`,
`a_first_row_taller_than_a_sheet_does_not_leave_a_sheet_empty`,
`writing_in_the_lowest_line_of_a_table_that_ends_the_document_keeps_room_under_it`,
`documents_without_tables_are_placed_exactly_as_before` (every placement of the sample
documents and the generated book, compared with the placements before the change, kept as
a fixture), `the_same_words_on_the_same_lines_and_pages_at_every_zoom` with a table,
`a_printed_table_is_page_views_table` (the print pass's pages against page view, text and
grid, repeated headers included), `the_table_preview_moves_the_text_and_touches_nothing`,
`typing_in_a_cell_shapes_only_that_cell` (a counter of cells shaped),
`twenty_columns_in_a_narrow_window_still_wrap`.

Gate: `cargo test -p innerword-editor`; `cargo build -p innerword-app`.

### Stage 3a: interaction in the editor (`innerword-editor`)

After 2a and 2d (best by the agent of 2d). Deliverables: 4.5, 4.6, the pointer on a
repeated header (4.10), the drag of a column border with its cursor, chip, snap, preview,
`escape` and release (4.11), the cell as the input method's document (3.3), the selection
of cells drawn (4.4), the 15 actions and the five new titles (5.1) with their handlers
(each taking its command only in a table and letting it travel on otherwise, 5.5), the
overloaded handlers of tab, shift-tab, alt-up, alt-down, cmd-enter and the align commands
(3.2), copy and paste wired to 3.6 (the tab-separated text for other apps),
`Editor::table_at_caret()` for the tools and the app, `Editor::is_on_screen(range)` over
2d's `RowWindow` (4.9), a composition over covered cells clearing them first and `marked`
set only when `replace_range` answered `true` (3.3), a border drag that ends when its
table changes shape or goes (4.11).

Tests: `up_and_down_move_between_cells_at_the_goal_x`, `up_from_the_first_row_leaves_the_table`,
`a_click_in_a_cell_puts_the_caret_there`, `a_click_under_a_short_cell_goes_to_its_end`,
`a_click_on_a_row_continued_on_the_next_sheet`,
`a_click_on_a_repeated_header_goes_to_the_row_below_it`,
`nothing_of_the_selection_is_drawn_on_a_repeated_header`,
`the_cursor_over_an_inner_border_is_the_resize_cursor_and_over_a_repeated_header_the_arrow`,
`dragging_a_column_border_previews_and_is_one_undo_step`,
`escape_during_a_border_drag_changes_nothing`, `a_border_drag_stops_at_the_minimum_width`,
`a_border_drag_released_where_it_started_adds_no_undo_step`,
`a_border_drag_shapes_only_the_cells_of_its_two_columns` (the counter of 2d),
`a_border_drag_ends_when_the_table_changes_shape_meanwhile`,
`a_border_drag_ends_when_its_table_is_removed`,
`a_composition_over_covered_cells_clears_them_and_composes_in_the_first`,
`a_refused_replacement_marks_nothing`,
`a_match_in_the_second_column_of_a_tall_row_in_view_is_on_screen`,
`an_offscreen_line_of_the_first_column_is_not_on_screen`,
`a_drag_across_cells_selects_a_rectangle`,
`the_input_method_sees_only_the_cell`, `pageup_and_pagedown_cross_a_long_table`,
`tab_is_next_cell_in_a_table_and_indent_elsewhere`, `a_table_command_outside_a_table_travels_on`,
`copy_of_cells_writes_tab_separated_text_and_the_fragment`.

Gate: `cargo test -p innerword-editor`; `cargo build -p innerword-app`.

### Stage 3b: agents (`innerword-agent`, `innerword-mcp`, `innerword-cli`, `innerword-agent-setup`)

After 2a, 2b and 2c; beside 3a. Deliverables: 6.6: `edit` refusing every match that
touches a table and is not inside one cell (across cells, into a table, out of one;
`matching::touches_a_table` beside `across_an_image`, before `replace_across`), the whole
table exception, `across_cells` in `find` for every such occurrence, the table's key and the cell-by-cell edit in
`rewrite.rs`, the widths kept or dropped by a rewrite, protocol 5 and its stand-ins, the
skill's paragraph, the stand-in runs of every operation both ways with tables.

Tests: `edit_inside_a_cell_keeps_its_formatting`,
`edit_across_cells_is_refused_and_says_what_to_do`,
`edit_from_a_paragraph_into_a_cell_is_refused`,
`edit_from_a_cell_to_the_paragraph_below_is_refused` (each: the document unchanged, no
version kept, exit code 2),
`a_whole_table_given_as_markdown_is_replaced`, `set_with_the_same_table_touches_nothing`,
`a_changed_cell_keeps_the_comments_of_the_other_cells`,
`a_table_with_another_shape_keeps_its_widths_when_its_columns_stay`,
`a_table_rewritten_with_another_number_of_columns_has_no_widths_set`,
`the_plain_text_an_agent_reads_of_a_table_is_the_text_it_matches` (`render` with
`TextFormat::PlainText` against `Flat::of`, a cell with a line break among them, and an
`edit` that quotes such a cell as it was read),
`an_empty_table_written_back_as_read_stays`,
`find_marks_an_occurrence_across_cells`, `find_marks_an_occurrence_into_or_out_of_a_table`,
`every_operation_on_a_document_with_a_table_agrees_both_ways`,
`a_version_4_app_and_a_version_5_tool_refuse_each_other`, the skill's test, and in
`innerword-cli` the built tool's `get` of a table in its three formats.

Gate: `CARGO_TARGET_DIR=target-pure cargo test` of the four crates; `cargo build -p
innerword-app` (the app links `innerword-agent` for the live channel, and the assistant
has `innerword-mcp` in its build).

### Stage 4a: the tools (`innerword-editor-tools`)

After 3a; beside 4b, 4c and 4d. Deliverables: 5.3's insert menu row, format menu section,
text menu submenu and format bar button; the find bar's seed and the link popover's text
over cells (3.5); `select_match` (`find.rs:617-628`) asking `Editor::is_on_screen` in
place of its comparison with `visible_range` (4.9).

Tests: `the_insert_menu_makes_a_table`, `the_insert_menu_does_not_open_in_a_cell`,
`the_text_menu_in_a_cell_has_the_table_submenu`, `the_format_menu_in_a_cell_leads_with_the_table`,
`the_format_bar_over_cells_offers_the_table_menu`,
`the_find_bar_takes_no_seed_from_several_cells`, `a_link_over_cells_links_each_cells_text`,
`finding_a_match_in_the_second_column_of_a_tall_row_in_view_does_not_scroll`,
`replace_and_replace_all_in_cells_are_never_refused`.

Gate: `cargo test -p innerword-editor-tools`; `cargo build -p innerword-app`.

### Stage 4b: spelling (`innerword-spell`)

After 3a; beside 4a, 4c and 4d. Deliverables: 1.3's `checkable_text`, an edit in a cell
checking that cell (3.10); the next and previous misspelling (`navigate.rs:98-110`) asking
`Editor::is_on_screen` in place of `visible_range` (4.9), with the doc comment of
`crates/innerword-editor/src/spelling.rs:26` and the demo's script following.

Tests: `a_misspelling_in_a_cell_is_marked`, `two_cells_are_never_one_word`,
`an_edit_in_a_cell_checks_that_cell_again`,
`the_next_misspelling_in_view_in_a_second_column_does_not_scroll`,
`a_correction_in_a_cell_is_never_refused`.

Gate: `cargo test -p innerword-spell`; `cargo build -p innerword-app`.

### Stage 4c: Vim (`innerword-vim`, `innerword-vim-mode`)

After 3a (and 2a's refusal in `replace_range`); beside 4a, 4b and 4d. Deliverables: 3.10's
Vim: the line units of a table in `buf.rs` (`unit_at`, `unit_next`, `unit_prev`,
`lines_between` with `Lines::Cell`, `Lines::Cells` and `Lines::Mixed`), the linewise
operators and `:d`, `:m`, `:t` over them, the case changes and `r` cell by cell,
`join_lines` ending a line with `text::line_end` (the review's N3: `operators.rs:701`
searches the next block's whole text for `\n`, past separators); the three kinds of
register and how each is put (`RegisterContent::cell_lines`, `put`), the register append
asking `stands_apart` (2.7); `:s` with `\r` in a table (a line break in the cell, no
block counted); `buf::is_newline` true at a separator (Replace mode at a cell's end).

Tests: `zero_and_dollar_stay_in_the_cell`,
`dd_in_a_table_never_removes_the_table` (on a cell's only line, on one line of several, on
the table's first and last lines, in a 1 x 1 table),
`a_count_of_dd_from_a_table_to_text_below_empties_its_rows`,
`a_count_of_dd_from_above_to_below_a_table_removes_it`,
`colon_d_in_a_table_clears_the_line_and_colon_m_says_why`,
`gUU_g_tilde_tilde_and_tilde_over_cells_keep_every_cell_in_place` (with an `ß`),
`visual_gU_over_a_rectangle_changes_each_cell`, `J_stops_at_the_last_line_of_a_cell`,
`o_opens_a_line_in_the_cell`, `j_and_k_move_between_cells`,
`visual_mode_across_cells_is_a_rectangle`, `the_normal_mode_caret_never_stands_on_a_separator`,
`p_of_a_cell_line_in_a_cell`, `p_of_a_cell_line_outside_a_table_makes_paragraphs`,
`p_of_whole_blocks_in_a_cell_goes_below_the_table`,
`appending_to_a_register_never_merges_a_table`,
`appending_cell_lines_keeps_them_cell_lines`, `a_linewise_range_from_a_cell_to_text_below`,
`colon_s_with_backslash_r_in_a_cell_breaks_the_line_in_the_cell`,
`replace_mode_at_a_cells_end_types_on`.

Gate: `CARGO_TARGET_DIR=target-pure cargo test -p innerword-vim`; `cargo test -p innerword-vim-mode`;
`cargo build -p innerword-app`.

### Stage 4d: comments (`innerword-comments`)

After 3a; beside 4a, 4b and 4c. Nobody else works in this crate. Deliverables: 3.5's two
readers of the comments: the composer's quote and its test for text over the covered
pieces (`panel/compose.rs:70`), the tracked selection of a comment being written as a list
of pieces (`track.rs:138`).

Tests: `a_comment_on_a_rectangle_quotes_only_its_cells`,
`the_tracked_selection_of_a_rectangle_follows_edits_in_each_cell`,
`a_comment_on_empty_cells_is_not_offered` (the "is there any text" test over the pieces).

Gate: `cargo test -p innerword-comments`; `cargo build -p innerword-app`.

### Stage 5: the app and CLAUDE.md (`innerword-app`, `innerword-assistant-quick`, then CLAUDE.md)

After everything. Deliverables: the menu bar (5.3), the status bar item and its menu,
the quick chat's capture of covered cells (`innerword-assistant-quick`, `capture.rs`: a
rectangle is sent as its cells' tab-separated rows from the covered pieces, not as the
byte range between anchor and head, which would bring cells outside it) and its Replace
Selection in a table (`apply.rs:110`: the code block's case, `Replacement::Inline` and
`state.paste`, never `replace_with_blocks` and its `insert_paragraph_break`, 6.7),
`table_command_came_this_far` and the Turn Into sentence (5.5), `forward_to_text`, the
version preview (3.10), the side chat's apply in a table (6.7: `insert_fragment`'s
`in_code` branch taken for a table), the scripted steps
`table:<rows>x<cols>` (inserts a table of that size at the caret, for QA and measuring) and
`table:widths:<w1>,<w2>,…` / `table:widths:equal` (sets the caret's table's widths as the
release of a drag does; there are no pointer steps), `state`'s
`table=[row=2/5 column=1/3 covered=2x1 header=on widths=equal|300,700]`, the counts of 5.4,
CLAUDE.md (the workspace table's rows of core, editor, export, store, agent, comments; the
document model paragraph; the keymap table's five rows; a section "Tables" in the manner of
"Images", with the repeated header, the drag and its keys, the flat text; "Not in this
version"), and the acceptance run.

Tests (`crates/innerword-app/tests/suite/tables.rs`, a new module of the one test binary):
`insert_table_from_the_menu_bar_the_palette_and_the_insert_menu`,
`every_table_command_from_the_palette_the_menu_bar_and_the_context_menu` (the pointer
through `simulate_*`, as `mouse.rs` and `context_menus.rs` do),
`a_table_command_outside_a_table_says_what_it_needs`, `the_status_bar_item_opens_the_table_menu`,
`the_status_bar_counts_a_rectangle`,
`a_document_with_a_table_survives_a_relaunch` (its widths too),
`the_exports_of_a_document_with_a_table` (Markdown, DOCX with its widths, plain text and the
PDF against `Workspace::print_job`'s, the repeated header on each later page of both),
`select_all_and_delete_in_the_app_empties_a_document_that_begins_with_a_table`,
`the_version_history_shows_a_table_as_its_rows`; in `live.rs` an agent's table taken into
the open document and its Undo; in `assistant.rs` an answer with a table applied outside
and inside a table, `quick_chat_replace_selection_in_a_cell_stays_in_the_cell` (an answer of
two paragraphs: the cell holds them with a line break, no stray break, nothing below the
table), `quick_chat_replace_selection_with_a_table_fills_the_grid` and
`side_chat_replace_over_a_rectangle_fills_the_first_cell` (3.6: the other covered cells
emptied); in `keybindings.rs` the counts. The acceptance run (release build,
`INNER_WORD_DATA_DIR` a temporary directory): `table:1000x5`, then `typecost:` in its
middle cell, `savecost:`, `print:pdf:` (the repeated headers in its report's row count) and
`state`; and what a step of a border drag costs, measured as the same layout work from the
keyboard (`shortcut:editor::WidenColumn=f5`, then `keycost:f5 f5 f5` in that table: each
press lays the table out at new widths, as each pointer move of a drag does); the numbers
written into CLAUDE.md as the other features' are.

Gate: `cargo test -p innerword-app`; `cargo build -p innerword-app`; the acceptance run.

## 9. Risks, and what would show each one early

| # | Risk | What shows it early |
|---|---|---|
| 1 | The band-aware placement changes page view for documents without tables (a row moved, a page more). | Stage 2d's `documents_without_tables_are_placed_exactly_as_before` against a fixture of placements taken before the change; the existing print and zoom tests unchanged. |
| 2 | A separator leaks into something a person or an agent reads (a title, a quote, a toast, an export, a snippet, the tool's output). | A test in stages 1, 2b, 3b and 5 that renders every text output of a document with a table (exports, plain text, titles, `get` in each format, the version preview, the comment quotes) and fails on U+001E or U+001F. |
| 3 | Code that treats a block's `text()`, `len()` or `is_empty()` generically, or merges, splits or slices blocks, does the wrong thing on a table (a merge, an "empty block" removed, a blank line in an export or a rewrite). The review found three such places the first version missed (B2, B3, S6). | `is_empty` false and `is_blank_text` false for tables (2.2); 2.7's list of every merge, split and slice with a test per row; the debug assertions of 2.2; stage 2a's property test; each stage greps its crate for `is_empty()`, `.text()`, `append(`, `split_off(`, `slice(` and `BlockKind::Paragraph` comparisons near block edges and says in its commit what it checked. |
| 4 | A large table makes typing slow: the block cloned into undo, laid out again, checked for spelling. | Stage 2d's counter of cells shaped per keystroke (one); stage 5's `typecost` in a 1,000 x 5 table in the release build, compared with a paragraph's (CLAUDE.md's 6 to 10 ms). If it is far over, a cache of cell ranges in `Block` and a cheaper undo copy are the next steps, then a lower row limit. |
| 5 | An input method misbehaves in a cell (a composition that reaches a separator, ranges off by one). | Stage 3a's `the_input_method_sees_only_the_cell` holds the UTF-16 ranges; a person types Japanese in a cell before the release (section 7). |
| 6 | An agent's rewrite damages a table (a word-by-word edit moving text between cells, widths lost), or what an agent reads is not what it matches. | Stage 3b's both-ways runs; `set_with_the_same_table_touches_nothing`; `the_plain_text_an_agent_reads_of_a_table_is_the_text_it_matches`; a property test that writing a document's own Markdown back changes nothing. |
| 7 | Vim removes a table or moves text between cells: a linewise operation that reaches `delete_blocks` over a table, a case change across cells (the review's B1). | A table's line units are its cells' lines (3.10); `replace_text` refuses what does not line up (2.2), so a Vim path nobody thought of changes nothing rather than piling cells together; stage 4c's tests of `dd`, `:d`, counts, `gUU`, `~` and `J`; stage 2a's recase test. What `Block::remove` cannot guard is a splice of the whole block, which only a linewise range over the table makes, and `lines_between` no longer answers one unless both ends are outside it. |
| 8 | A writer of content takes no schema step and a 0.12 opens a library with a table as text; or a page's or a whiteboard's content moves the schema. | Stage 2c's tests per writer (create, save) and for a page and a whiteboard holding the token; the store looks for the token in one helper that the two writers of document content call (2.6). |
| 9 | Hit-testing, selection drawing or painting are wrong where a table row continues on the next sheet or under a repeated header, or where the viewport cuts a tall row (rows in reading order are not a range by height, 4.9). | 4.9's list of every caller; stage 2d's `the_viewport_paints_every_visible_line_of_a_tall_row` and `a_row_broken_over_two_sheets_has_each_line_on_one_sheet`; stage 3a's `a_click_on_a_row_continued_on_the_next_sheet` and `a_click_on_a_repeated_header_goes_to_the_row_below_it`. |
| 10 | A DOCX table looks different in Word or Pages (widths, the header, a row split). | Stage 2b's sample file opened by a person in Word and Pages before stage 5 begins. |
| 11 | Overloaded keys surprise: `tab` in a table that should indent, `alt-up` that should move the table. | The titles say both (5.1); "Select table" then `alt-up` moves the table; the acceptance run and the first people who use it. Nothing in code shows it; it is a decision the user confirmed (section 10). |
| 12 | The lazy schema step locks 0.12 out of a library a writer only tried a table in. | Accepted (the same holds for whiteboards); the release notes say it. |
| 13 | A drag of a column border is slow on a large table: every pointer move lays the table out at new widths, and every cell of the two columns wraps anew. | Stage 3a's counter (the cells of two columns per move, no others); stage 5's `keycost` of Wider Column given a key in the 1,000 x 5 table, the same layout work as a move of the drag. If it is far over a frame, the preview lays out only the rows in view at the new widths and places the rest by estimate until the release (the layout already estimates what it has not shaped). |
| 14 | The repeated header makes page view and paper disagree, or the PDF's text differs from page view's (the header's words once more on each later sheet). | Both draw the copy from one placement (`Placed::segments`, 4.10); stage 2d's `a_printed_table_is_page_views_table` with repeated headers; stage 5's PDF export against `Workspace::print_job`'s. |
| 15 | Select All over a document that begins or ends with a table leaves an empty table (the review's S2), or the "before / after" rule of an end at a table's edge surprises a writer who drags from the start of a first cell out of the table. | 3.4's definition and stage 2a's tests of it; the selection drawn as the whole table in that case (4.4), so what is deleted is what was shown selected. The one case left on purpose: an empty 1 x 1 table at the document's start or end, whose one position cannot be both before and after it, stays (3.4), and it holds nothing. |
| 16 | A change that is refused does nothing and says nothing (`replace_range` answering `false`), or code that assumes Enter makes a block, or an edit that reaches over a table's edge, moves or loses a cell's text (the second review's N1, N2, N5, N6). | 3.10's table of every caller of `replace_range` and every caller of `insert_paragraph_break`, each with its test in its caller's stage; 6.6's refusal of a match that touches a table and is not inside one cell, tested from both sides of the table; the property test of stage 2a. A caller added later is found by the same two `grep`s. |

## 10. Questions: what the user decided, and what is still open

The user answered the eleven questions of the first version:

1. **Enter in a cell**: a line break in the cell (as Word, Pages and Google Docs). Kept.
2. **Deleting**: text deletion never changes a table's shape. Kept.
3. **The header row's look**: tinted with a heavier rule, its text not bold. Kept.
4. **Reusing keys** (`tab`, `shift-tab`, `alt-up`, `alt-down`, `cmd-enter` and the align
   keys do the table's thing in a table). Kept.
5. **`tab`** lands at the end of the next cell's text. Kept.
6. **Counts and title**: a table counts as one paragraph and never gives the title. Kept.
7. **Protocol 5**. Kept.
8. **Limits**: 20 columns and 1,000 rows. Kept.
9. **Dragging a column border and the repeated header row**: both are in this version
   (4.10, 4.11), with the keyboard's way to every width (product rule 1).
10. **The visible control**: the status bar item "Table". Kept.
11. **The input rule** `| a | b |` and Enter: not wanted, and taken out (3.3).

Still open, each with the choice this design makes until the user says otherwise:

1. **What "equal widths" is**: equal shares (chosen, 4.11) or columns sized to their
   contents, as in Apple Notes (they move as one types, and typing then reshapes every
   cell of the table).
2. **A click on a repeated header**: to the row below it on that sheet (chosen: the view
   does not jump) or to the real header row pages back.
3. **How tall a header may be and still repeat**: a third of the sheet's text area
   (chosen) or another share.
4. **Select All in a document that is one table and nothing else** selects every cell, and
   Delete empties them (chosen: both ends are in the table); "Delete Table" removes it.

## As built

Where each stage went its own way from the sections above, as the stages reported it.
What a stage left for a person or for another stage is under "Left open".

**Stage 2a, the editing engine.** Smart punctuation reads its context from the cell's
start, not the block's. `delete_range_impl` removes a void block at the end of the range
it deletes. `replace_range`, when it goes block by block, refuses a replacement of another
length that starts at offset 0 of a table instead of guessing which cells it meant.

**Stage 2b, export and import.** An address in a cell is made a link (autolink) with a
`|` in it escaped. A header cell that is only white space is written `&nbsp;` so that GFM
reads the line as a header. The row limit is checked after an empty head row is dropped.
Warnings the importer gave for a table it then could read are taken back. The header's
tint in a DOCX is `F2EEE7`. `pageBreakBefore` was kept.

**Stage 2c, the store.** The test that an older version refuses a library with a table is
a unit test in `schema.rs`. The token helper (`content_holds_a_table`) allows white space
around the colon. The step to schema 6 is taken first in the transaction that writes the
row, so a write that fails after it takes it back, through `take_steps_up_to` (which
takes 5 on the way when the library has no whiteboard); `SCHEMA_VERSION` is 6 and
`OPEN_SCHEMA_VERSION` stays 4.

**Stage 2d, layout, painting and paper.** One start rule for a table's lead
(`table_lead` / `table_start`). What is kept with the header on a sheet is the header and
the **whole** next row. A heading before a table is kept with it. The escape from the
header's room counts its rule. The selection is filled cell by cell. The tests are in
`src/tests/tables.rs`.

**Stage 3a, interaction in the editor.** A triple click takes the cell's text (as
`Drag::Words`); `word_at` stays within a cell. A border drag steps from where the border
stood at the press (`(stored - start) % 5`). Turn Into in a table travels on to whoever is
further out. A right-click checks the covered cells. `paste_plain_text` is shared with the
paste of cells. "Travels on" covers fourteen commands. `cargo fmt` touched other files of
the crate.

**Stage 3b, agents.** `edit_cells` removes rows first and then inserts them, doubling, so
a rewrite near 1,000 rows never writes over a row. A whole table replaced by white space
is removed. A line break in a cell is found as `<br>` and kept (`line_breaks_kept`).
Changes go through a wrapper of `replace_range`. Widths are kept by the number of columns,
without comparing the words of the cells. The check's findings were timed in the debug
build only (0.11 s, 0.19 s and 14.7 s).

**Stage 4a, the tools.** Align Column is a heading in the Table submenu, not a nested
submenu. The format menu has no Align section in a table. The `/` menu does not open in a
cell and says nothing. Table is offered only in editors of documents that can be edited.
The format bar's table menu comes only when every block the selection touches is a table.
The Insert submenu of the text menu has no Table. Find scrolls by
`Editor::is_on_screen`.

**Stage 4b, spelling.** The tall-row tests go through next misspelling; identical cells
are served from the cache of words used (`used`).

**Stage 4c, Vim.** `put_over` puts whole blocks below the table. `ctrl-r` of lines types
them into the cell without a tab. `r<CR>` at the start of the first table breaks the
cell's line. The Enter typed there is recorded as `ParagraphBreak` for `.`. Ex offsets and
counts count the lines of cells in reading order. `dj` / `dk` in a table take the line
`j` / `k` go to.

**Stage 4d, comments.** The pieces of a selection are rebuilt from public APIs
(`selection_pieces`), the tracked target is a list of pieces (`RangeTracker`), the
anchoring selection is the rectangle; one more test than named.

**Stage 5, the app.**
- The status bar item reads "Table, row 2 of 5" and, over a rectangle, "Table, 2 × 3
  cells". Its menu checks Equal Column Widths while no widths are set, besides Header Row
  and the column's alignment, and shows Align Column as a heading with Left, Centre and
  Right, as the text menu's Table submenu does.
- `table:<rows>x<columns>` fills the cells with words ("Column 2" in the header, "Row 20,
  column 2" below) and puts the caret at the end of the middle cell, so `typecost:` right
  after it types there; a step `table:cell:<row>,<column>` (from 1) was added beside it.
  The table goes below the caret's block (never in its place) and a paragraph follows it
  when it would be the last block.
- The side chat's answers in a table take the paste branch (`state.paste(fragment)`), as
  6.7 says: what is pasted keeps the answer's formatting.
- The status bar's absence of the item is tested through the state line and the menu's
  items, not GPUI's debug bounds: a frame of gpui 0.2.2 never forgets a debug selector
  once one was drawn.
- The quick chat's capture keeps the flat text of the range beside the covered cells'
  tab-separated rows (`Capture::in_document`), and its check that the text is still what
  was captured compares both (`Capture::intact_range`): the covered cells, because a
  rectangle drawn from its top right corner (or rows covered from outside the table) has
  cells outside the byte range between its ends, and the flat text, because the offsets it
  resolves to are the same cells only while nothing between them changed length. After
  its Replace over cells the answer is selected from the first covered cell
  (`first_covered_cell`), not from the range's start, which the paste moves.
- Insert Table chosen while the keyboard is in the comment composer (a compact editor,
  which lets it travel on) goes to the text, as from the library
  (`table_command_came_this_far`). The other insert commands of the text (Divider and the
  like) still do nothing there, as before tables.
- The keymap table of CLAUDE.md changes four rows for the five retitled commands: Indent
  and Outdent share the row of `tab` / `shift-tab`.
- The state line has `table=[…]` after `images=…` and the selected image's `image=[…]`,
  so a test of the images' state line names it.
- The acceptance run's numbers are in CLAUDE.md, "Tables": typing in the middle cell of a
  table of 1,000 rows reaches the picture in 9.4 ms against 7.5 ms in a paragraph, its
  dispatch 4.9 ms against 0.5; a step of a border drag is about 50 ms on it.

**After the checkers and the final review.** Three reviews of the whole feature (text
lost or a table damaged, across core, Vim, agents, export and the store; the product rules;
a scripted run of the real app) and the checkers' last findings changed these rules:
- **Text that replaces a selection which starts outside a table never goes into a cell**
  (3.4 and 3.6 for typing, every paste, Enter, Cut and an input method's composition;
  `EditorState::delete_selection_to_type`). Where the deletion would leave the caret in a
  table only because the blocks before it went whole (a divider to the divider right
  above the table), an empty paragraph stays above the table and takes the text. Delete
  and Backspace keep 3.4 and leave none. **Cut keeps that paragraph too**, so a cut
  pasted back puts its blocks above it and never into the first cell. `replace_range`
  goes block by block there, or changes nothing.
- **A characterwise Vim operator over a cell edge takes only what it spans** (3.10): a
  cell edge is a line end that is never joined, so `de` on a cell's last character takes
  that character and the first word of the next cell, never the rest of either cell
  (`Vim::delete_by_pieces`); the register holds those pieces. Before, the range went to
  the editor whole and emptied every cell it reached.
- **Vim's put adds text and never removes any** (3.10; `EditorState::paste_inserting`,
  `Block::insert_cells`): a register of cells puts its first cell with text at the caret
  and every later one at the start of the cell that lies from the caret's cell as it lay
  from the first, the table growing to take them; `dep` puts back what `de` took. The
  ordinary paste of copied cells still fills the grid, replacing (3.6).
- **A Visual selection that selects a table's first or last character is inside the
  table**: its rows are emptied and the table stays (the editor's rule, an end at the
  table's very start counts as before it, is for Select All and the pointer).
- `:j`, `dNj` / `dNk` and `:pu` in a table follow the lines of cells; `select_word_at`
  stays in the position's cell.
- Turn Into and Justify travel on when the blocks they could change are none but tables
  (`EditorState::turn_into_meets_only_tables`), and the app says why
  (`A_TABLE_IS_NOT_TURNED_INTO`, `A_TABLE_IS_NOT_JUSTIFIED`). Align Left, Centre and Right
  chosen with the keyboard in the find bar or the comment composer act on the caret's
  table. The status bar's menu checks a column alignment only when every covered column
  has it, as the text menu does, and the text menu's Insert submenu has Table.
- **Markdown** (2.4, 6.x): a header row with nothing in it is written with the mark
  `<!-- header row -->` in its first cell (`EMPTY_HEADER_ROW_MARK`), which the importer
  reads as that empty header row, so an agent that writes back what it read changes
  nothing; an empty first line without the mark still means no header, and a rewrite
  keeps an empty header row the agent wrote without the mark. A row with more cells than
  its header widens the table (`ImportWarningKind::RaggedTable`), so no cell's text is
  dropped. Cells quoted with `|` as the Markdown shows them are refused as across cells
  (exit code 2) and marked by `find`, as with tabs. A rewrite that changes only a
  column's alignment sets it in place, keeping the cells' comments.
- The spell checker keeps the cache of every line of a table checked across several
  slices; core's debug check of a table's runs walks them once.

**Left open.**
- A person opens the sample DOCX in Word and Pages (stage 2b; the review's exports are in
  the session's scratch folder).
- No release measurement of a large rewrite by an agent (stage 3b).
- A border drag on a table of 1,000 rows follows the pointer in steps of about 50 ms
  (stage 5's acceptance run): every cell is laid out again at each step.
- After an agent's rewrite that changes a table's columns, the caret keeps its byte
  offset in the block, which can be another cell (the block was replaced).
- A DOCX comment over a rectangle of cells marks only its first cell (the exporter's rule
  of a thread's first range).
