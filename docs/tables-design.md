# Tables in the text: design

A writer asked for tables: "I want to add the possibility to have tables in the text,
currently I can't." Today the nearest thing is what the Markdown importer makes of a GitHub
table: a code block holding the table as aligned text, with a warning
(`crates/innerword-export/src/import/markdown.rs:53`, `:988`, `:1730`;
`ImportWarningKind::Table`, `crates/innerword-export/src/import/mod.rs:132`).

With this feature a document holds **tables**: a grid of cells in the column of text, each
cell holding a line or a few lines of formatted text, an optional header row, an alignment
per column and a width per column. A table is made from the insert menu, the palette, the
menu bar, by pasting cells copied from a spreadsheet, by typing `| a | b |` and Enter, by
an agent's Markdown and by an answer of the assistant; it is written to Markdown as a
GitHub table, to DOCX as a Word table, to plain text as tab-separated rows, and to paper as
page view shows it.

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
| 2 | What `Table` holds | The columns (a width in thousandths of the table's width, summing to 1000, and an alignment: left, centre or right) and whether the first row is a header row. The number of rows is in the text. |
| 3 | Stored form | Document format **version 3**, written only when a table is present (as version 2 is only when an image is). On disk a table is structured JSON, `"rows": [[{"text", "runs"}, ...], ...]`: the separators are an in-memory detail and never reach a file. |
| 4 | Older versions | A library takes **schema 6** lazily, in the transaction of the first content that holds a table (as whiteboards take 5), so 0.12 refuses a library with a table instead of showing its JSON as text. The live channel goes to **protocol 5**. |
| 5 | Width | Always the full width of the text column. Column widths are stored: equal when made in the app, from the length of the cells when read from Markdown; "Wider column", "Narrower column" and "Even column widths" change them. No drag of a column border in this version. |
| 6 | Header row | On by default. Drawn with a tint and a heavier rule under it; its text is not drawn bold (bold is an attribute the writer sets, and the exports would disagree with the screen). |
| 7 | Keys | **No new default key.** In a table `tab` / `shift-tab` go to the next / previous cell (`tab` in the last cell adds a row), `alt-up` / `alt-down` move rows, `cmd-enter` makes a paragraph below the table, and the alignment keys align columns: the commands that have those keys do the table's thing in a table, as `cmd-shift-.` is "Larger text or image" today. Their titles say both. |
| 8 | Enter | A line break inside the cell (Word, Pages and Google Docs do the same). `shift-enter` too. |
| 9 | Deleting | **Text deletion never changes the shape of a table.** Backspace at a cell's start and Delete at its end do nothing; a selection with an end inside the table clears the cells it covers. A table is removed only by "Delete table" or by a selection that covers it from outside (both ends outside it). |
| 10 | Selection across cells | Both ends in one table, in different cells: the rectangle of cells between them, each cell whole. One end outside: the whole rows from the inside end's row to the table's edge. Formatting, comments, copy and clearing work cell by cell. |
| 11 | Clipboard | Copy of cells is a table fragment (with the cells as tab-separated rows as its text for other apps). Pasting a table fragment or tab-separated text into a cell fills the grid from that cell and grows rows and columns as needed: nothing pasted is dropped. |
| 12 | Commands | 15 new commands, all without a default key, in a palette category "Table", the menu bar (Insert > Table, Format > Table), the text's context menu (a Table submenu), the format menu (`cmd-.`) and a status bar item "Table" with the same menu. Outside a table those that need one say "Put the caret in a table first." |
| 13 | Page view and paper | A table row moves to the next sheet whole when it fits on one; a row taller than a sheet breaks between its lines. The header row is not repeated on the next sheet in this version. Paper is what page view shows. |
| 14 | Agents | Markdown in and out as GFM tables. `edit` works inside a cell and refuses a text that runs across cells, except a whole table given as Markdown. No new tool. |
| 15 | Stages | 1: the model (core). Then in parallel: 2a the editing engine (core), 2b export and import, 2c the store, 2d layout and painting (editor). Then 3a interaction (editor) beside 3b agents. Then 4a tools, 4b spelling, 4c Vim in parallel. 5: the app and CLAUDE.md (section 8). |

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
  blocks (`move_block_to`, `editor/blocks.rs:662`), Vim's linewise operations across
  blocks. Readers that walk blocks (the exporters, the agents' `rewrite_blocks`,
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

Several readers take a block's text as text. Each gets the cells in a form that keeps byte
offsets where offsets are kept:

| Reader | What a table is there |
|---|---|
| `Document::plain_text` (`document.rs:426`: the library's search index, agents' matching `Flat`, `crates/innerword-agent/src/matching.rs:27`) and `Document::text_in` (`document.rs:351`) | U+001F reads as `\t`, U+001E as `\n`: same length, so `flat_offset` (`document.rs:404`) and agents' `Flat::position` stay exact. A soft break inside a cell stays `\n`. A table's text holds no tab (2.2), so a tab there is always a cell edge. |
| `Fragment::to_plain_text` (`fragment.rs:72`: the clipboard's text for other apps) and the plain-text export | Tab-separated rows: one line per row, cells separated by a tab, a soft break inside a cell written as a space (a spreadsheet reads such text as cells; a line break inside a cell would start a new row there). |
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
    columns: Vec<Column>,
    header: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Column {
    /// Thousandths of the table's width; the columns of a table sum to 1000.
    pub width: u16,
    /// Left, Center or Right; never Justify (as an image's).
    pub align: Alignment,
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
that are never merged with a neighbour (`join`, `crates/innerword-core/src/editor/clipboard.rs:16`;
`merge_with_next`, `editor/text_cmds.rs:497`; the merge in `delete_range_impl`, `:423`).

On `Block`: `Block::table(rows, columns, header)` (empty cells, equal widths),
`as_table()`, `row_count()`, `cell_at(offset) -> Option<(Cell, Range<usize>)>`,
`cell_range(Cell)`, `cells()`, and the shape changes, each of which rebuilds text and runs
together so they cannot disagree: `insert_rows`, `remove_rows`, `insert_columns`,
`remove_columns`, `move_rows`, `set_column_widths`, `set_column_align`, `set_header`,
`fill_cells` (a grid of fragments from a cell on, growing the table). The cell ranges are
computed from the text on demand (a scan of the block's bytes); a cache inside `Block` is
added only if stage 5's measurements ask for it.

These names are a proposal; the builder of stage 1 settles them and commits them first,
because stages 2a, 2b and 2d build on them.

### 2.2 Invariants, and where each is held

| Invariant | Held by |
|---|---|
| The text has `rows - 1` row separators and, in each row, `columns.len() - 1` cell separators; at least one row; 1 to `MAX_COLUMNS` columns. | `Block::check` (debug, after every edit); `Block::repair` (on reading); the shape methods of 2.1, the only writers of separators. |
| A separator carries default attributes: no formatting, no link, no comment. | `Block::check`; `Block::apply_attrs` (`block.rs:945`) leaves separator bytes alone on a table, so formatting a range across cells formats the cells and never the edges; `Block::insert` gives an inserted separator nothing (it never inserts one: 2.1). |
| A table's text holds no `\t`. A tab in text inserted into a cell becomes a space. | `Block::check`; `Block::insert` and `insert_content` (`block.rs:813`, `:833`) on a table. (So the tab of 1.3 always means a cell edge.) |
| Removing text never removes a separator. `Block::remove` (`block.rs:856`) and `replace_text` (`:872`) on a table remove the text of the cells the range covers and keep every separator in it. | `Block::remove` itself: it is the chokepoint every deletion goes through, so no path of the engine can merge two cells by mistake. |
| A table's kind never changes and no other block becomes one: `set_kind` (`block.rs:779`) to or from a table does nothing; `split_off` (`:902`) and `append` (`:921`) are never called on a table. | `set_kind` (refuses); `debug_assert!` in `split_off` and `append`; `stands_apart` keeps the engine's merges and splits away (2.1). |
| Widths are at least `MIN_COLUMN_WIDTH` each and sum to 1000; each column's alignment is Left, Center or Right. | `Block::check`; `set_column_widths` (rescales and rounds, the remainder to the last column); `repair`. |
| The block's own alignment is Left and its indent 0; its text size (`Block::text_size`) is the size of every cell. | `Block::check`; a `hold_table_invariants` beside `hold_image_invariants` (`block.rs:766`), called by `set_alignment`, `set_indent` and `set_text_size`. |
| **A table is never an empty block.** `Block::is_empty()` (`block.rs:689`) is false for a table, even a 1 x 1 table with an empty cell (whose text is `""`). | `is_empty` itself. Without it, Backspace below an empty 1 x 1 table would remove it as "an empty block above text" (`backspace_at_block_start`, `text_cmds.rs:563`), the assistant's apply would replace it as an empty block (`apply.rs`, `replaces_empty`), and the agents' rewrite would take it for a blank line (`rewrite.rs:140`, `is_blank`). A table whose cells are all empty is asked about with a new `Block::has_text()`. |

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
  block. `header` is omitted when false, `align` when left. `width` is always written.
  A table block has no `text`, `runs`, `align` or `indent` of its own.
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
- `columns` missing: as many columns as the longest row, equal widths. Widths that are not
  numbers, below the minimum or not summing to 1000: rescaled (`set_column_widths`).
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
| This version | the first content that holds a table, written by any writer of `documents.content` or `versions.content` | the library takes schema 6 in the same transaction. |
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
transaction of the first write of content that holds the token `"type":"table"`: the
store looks for it in every writer of document content (`create_document`,
`save_document`, `crates/innerword-store/src/documents.rs:443`, the version kept by
`snapshot`, an import), because a version can hold a table before any save did (the
version history keeps the current text before a restore, and that text may not be saved
yet). `take_steps_above_open` (`schema.rs:241`) becomes `take_steps_up_to(tx, target)`:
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
| `enter` | New paragraph | A line break in the cell. At the start of the first cell of a table that is the document's first block: an empty paragraph above the table (Word's rule; the only way to the line above such a table besides "Paragraph above table"). After a line of pipes, the input rule of 3.3. |
| `shift-enter` | Soft line break | A line break in the cell. |
| `cmd-enter` | Page break (`actions.rs:280`) | An empty paragraph below the table, the caret in it. (A page break cannot stand in a table; a second `cmd-enter` there makes one.) |
| `alt-up` / `alt-down` | Move block up / down (`actions.rs:325`) | Move the rows the selection covers one row up / down. With every row covered (after "Select table") the table moves as a block. |
| `up` / `down`, `ctrl-p` / `ctrl-n` | The row above / below at the goal x | The line above / below in the cell; from its first / last line the cell above / below at the goal x; from the first / last row of the table the block above / below. |
| `left` / `right` | One grapheme | One grapheme, crossing a cell edge in one press (1.2). |
| `alt-left` / `alt-right` | Word left / right, crossing blocks where no word is left | The same with the cell in place of the block. |
| `home` / `end`, `cmd-left` / `cmd-right` | Visual row start / end | Of the visual row in the cell. |
| `ctrl-a` / `ctrl-e` | Paragraph start / end | Cell start / end (a cell is the paragraph). |
| `pageup` / `pagedown` | By the window's height less a line (`Editor::rows_in_a_page`, `movement.rs:378`) | The same, the table's rows counted by height (4.6). |
| `backspace` | Deletes back; at a block's start merges or changes kind | Deletes back inside the cell. At a cell's start: nothing (a cell edge is a wall, as in Word and Pages). |
| `delete` | Deletes forward; at a block's end merges | Inside the cell; at a cell's end nothing. |
| `alt-backspace`, `cmd-backspace`, `ctrl-k` and the other word and line deletes | Delete to a word or line edge | The same, never past the cell's edge; at the edge nothing. |
| `backspace` at the start of the paragraph below a table | (merges with the block above) | The caret goes to the end of the table's last cell; an empty paragraph it was in goes in the same step (as with an image above, `select_image_beside`, `text_cmds.rs:551`). Nothing is merged. |
| `delete` at the end of the block above a table | (merges the next block in) | The caret goes to the start of the first cell; an empty block it was in goes in the same step. |
| `cmd-shift-l` / `e` / `r` | Align the blocks | Align the columns the selection covers. |
| `cmd-shift-j` | Justify | Nothing in a table (a column is never justified; the format menu leaves it out there). |
| `cmd-shift-.` / `cmd-shift-,` | Larger / smaller text (or image) | The table's text size, all its cells. |
| `cmd-a` | Select all | Select all (unchanged). |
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
- **Inline rules and smart punctuation** (`editor/rules.rs:1-30`) work in a cell: they look
  back to the line's start, which a cell edge is (1.3), and a quote at a cell's start opens.
- **Block rules** never run in a table: they run only in a paragraph
  (`try_block_rule`, `rules.rs:136`).
- **A new rule, on Enter**: a paragraph (not indented, input rules on) whose whole text is a
  line of pipes with at least two cells, `| Item | Price |`, becomes a table with that line
  as its header row and one empty row, the caret in its first empty cell. The cells are
  read as the importer reads a GitHub row (trimmed, `\|` is a pipe). It is one undo step,
  and the first `cmd-z` gives back the line as typed with the caret at its end, as the
  other rules do ("one undo gives back the literally typed characters"). The rule is new in
  kind (the others run after a typed character); it lives in `rules.rs` and is called from
  `insert_paragraph_break` (`text_cmds.rs:267`).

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
  edge on the side of the outside end (Word, Google Docs). The rows are drawn selected.
- **Both ends outside**: the whole table, as a block in the middle of a selection.

`EditorState::selected_ranges` (`editor/mod.rs:748`), the chokepoint of formatting,
returns the text range of each covered cell (empty cells left out), so bold, colours, links,
clear formatting and every inline command apply cell by cell and never to a separator. A
comment added over a rectangle anchors in each cell's text: one thread, several ranges
(1.2). `EditorState::covered_cells() -> Option<(usize, CellRect)>` tells the editor what to
draw (4.4) and the commands what they act on.

### 3.6 The clipboard

- **Copy** of a selection inside one cell is text, as today. Copy of a rectangle of cells
  is a fragment holding one table block made of those cells (their columns' widths
  rescaled to 1000, their alignment, the header flag when the first row is among them),
  with the tab-separated rows as its text for other apps (1.3). A selection that runs out
  of a table copies the text around it and the covered rows as a table block.
- **Cut** is copy and then 3.4's deletion: cells are emptied, never removed.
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
- **Paste outside a table** of a fragment that holds a table: the table comes in as a block
  (the multi-block paste of `paste_impl`, `clipboard.rs:87`, with `stands_apart` keeping it
  from being joined to the text around it).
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
| Wider column / Narrower column | The covered columns by `COLUMN_WIDTH_STEP` (5 % of the table), taken from or given to the other columns in proportion to what they have above the minimum. At the limit nothing. |
| Even column widths | Every column of the table the same width. |
| Align column left / centre / right | The align commands, in a table (3.2). |
| Move rows up / down | The move block commands, in a table (3.2). |
| Select table | The rectangle of every cell. |
| Paragraph above table / below table | An empty paragraph above / below the table, the caret in it. |

### 3.8 Block commands on a table

- **Turn Into** (`set_block_kind`, `convert_blocks`, `editor/blocks.rs:105`, `:145`) leaves
  a table as it is; in a selection of several blocks the others change. The format menu
  and the format bar do not offer it in a table; from the palette and the menu bar it
  changes nothing and the app says "A table cannot be turned into another kind of block."
  (section 5.5).
- **Indent / outdent** never indent a table (they are next and previous cell there).
- **Duplicate** and **Delete block** (`duplicate_blocks`, `delete_blocks`,
  `blocks.rs:403`, `:435`) take the table whole.
- **Insert a divider, page break or image** with the caret in a table: below the table
  (`insert_void`, `blocks.rs:467`, puts it after the caret's block; `insert_image` after the
  touched blocks). An image dropped on a table lands at the block boundary nearest the
  pointer, which is above or below the table (`Editor::drop_files`,
  `crates/innerword-editor/src/images/insert.rs:181`).
- **Insert table** with the caret in a table: below it (no nesting).
- **Toggle to-do checked** in a table: nothing.

### 3.9 Making a table

- **Insert table** (3.7) goes where `insert_void` puts a divider (`blocks.rs:467`): an
  empty paragraph becomes the table (keeping nothing of it but its place), otherwise the
  table goes after the caret's block. The caret goes into the first cell, the header's,
  which is where a writer starts. When the table is then the last block, an empty
  paragraph is added after it in the same step, so the writer can always click or arrow
  below it.
- **The input rule** of 3.3.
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
- **Vim** (stage 4c): a cell's lines are lines (`text::line_start`, 1.3; Vim's `buf.rs`
  asks core), so `0`, `$`, `dd` (which empties the line and never removes a separator:
  2.2), `o` / `O` (a line break in the cell), `J` (stops at the cell's last line), `ip`
  (the cell) stay in a cell; `j` / `k` go through the layout trait and move as `up` /
  `down` do (3.2); Visual mode's selection is 3.5's. A separator is never a character the
  Normal-mode caret stands on: at a cell's end it stands on the last character, as at a
  line's end.
- **The library's search and stored text**: `plain_text` (1.3), so a word of a cell finds
  the document, and the snippet shows tabs as spaces.
- **An agent's change taken over by the editor** (`Editor::adopt_document`,
  `crates/innerword-editor/src/adopt.rs`) compares blocks and keeps the unchanged ones: a
  table whose cells did not change stays, with the caret in it.

## 4. Layout, painting, the pointer

### 4.1 What a table looks like

- As wide as the text column: the 700-point column of flow view (growing with the zoom as
  the column does), the text area of the sheet in page view and on paper.
- Column `j` is `width_j / 1000` of that width (rounded so the columns sum to the table's
  width). A cell's text has 6 points of room on each side and 4 above and below
  (`TABLE_PAD_X`, `TABLE_PAD_Y` in `layout/style.rs`); a cell whose room is narrower than a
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
  as every row query (`row_of_offset` and the others, `block.rs:1374-1620`) assumes. Each
  row has its own `y` (the table row's top, the cell's top padding and the row's index in
  the cell times the line height) and `dx` (the cell's left edge, its padding and the
  column's alignment shift), which rows already carry.
- **Bands.** A row also gets `band`: the index of the line slot it stands in across the
  whole table. Table row `r` has as many bands as its tallest cell has lines; a row's band
  is the first band of its table row plus its index in its cell. For every other block
  `band` equals the row's index, so nothing changes for them. Bands are what is vertical in
  a table: two rows side by side share a band.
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
  so a heading that keeps with the next block keeps with the table's first row).
- **A table row that does not fit in what is left of a sheet moves to the next sheet
  whole**, when it fits on a sheet; a row taller than a sheet's text area breaks between its
  bands, filling each sheet (Word's rule for a row that cannot be kept). The breaks are
  `RowShift`s (`pages.rs:122`) whose `first_row` counts bands.
- `Placed::row_top` (`layout/mod.rs:1460`) becomes `top + rows[row].y + shift(rows[row].band)`;
  `row_at` (`:1547`), which divides by a uniform line height, gets a sibling
  `row_at_point(x, y)` (4.5) and, for a table, finds the band by its top among the
  bands' tops; `segment_starts` and `segments` (`:1510`, `:1526`) and `on_sheet` (`:1489`)
  count bands. For every block that is not a table, `band == row` and the functions answer
  what they answer today: a test holds every placement of the existing sample documents
  and of the generated book equal before and after (section 8, stage 2d).
- Flow view places a table as any block (`place_flow`, `pages.rs:202`): no shifts.
- The header row is not repeated on the next sheet in this version (section 7).

### 4.4 Painting, decorations and paper

- **Text** is painted row by row at `row_top` and `dx`, as every block's is; culling by
  what is on screen goes by band.
- **The grid** is planned by `plan_block` (`crates/innerword-editor/src/decorations.rs:354`)
  as rectangles, per segment (a table split over two sheets is two closed grids, as the
  code panel is drawn per segment, `decorations.rs:488`): the outer border, the rules
  between columns and rows, the header's tint and its rule. The same plan draws on screen
  and on paper (the print pass calls `plan_block`, `crates/innerword-editor/src/print.rs`),
  so the PDF is page view's grid. No crate draws a GPUI path (CLAUDE.md); hairlines are
  quads one device pixel thick on screen, as the quote bar and the divider are.
- **The selection of cells** (3.5) is drawn as the cells' boxes, tinted with the selection
  colour, not as text rectangles; it is the window's and never on paper.
- **The caret** is the row's line box, as anywhere.
- **Print and the PDF export** need nothing of their own: the print pass lays out with the
  editor's layout and walks rows with `row_top` and `for_each_glyph`. The "rows off" check
  (CLAUDE.md, "Printing") compares each cell's rows as any row.

### 4.5 Hit-testing and the pointer

- `Editor::hit_test` (`crates/innerword-editor/src/geometry.rs:226`) finds the block by y,
  then the row with `placed.row_at(y)`. For a table it asks `row_at_point(x, y)`: the band
  by y, the column by x, the row of that cell in that band, or the cell's last row when the
  cell has fewer lines (a click under a short cell's text goes to its end), or the nearest
  band when y is in a padding. Then `offset_for_x` as today. `position_under_point` the
  same.
- A click in a cell puts the caret there; a drag inside a cell selects text; a drag that
  leaves the cell selects the rectangle (3.5); a double click selects a word, a triple
  click the cell's text (the triple click selects "the paragraph", which a cell is).
- A right-click in a cell opens the text menu with the Table submenu (5.3).
- Dropping picture files on a table: 3.8.
- No pointer handle on the grid in this version (no drag of a border, no row handle): the
  menus reach every command (5.3).

### 4.6 Caret movement

- `move_rows` (`crates/innerword-editor/src/movement.rs:211`) walks row indices one at a
  time. In a table the row above or below is not the previous or next index. A new
  question to the layout, `BlockLayout::vertical_neighbour(row, up, goal_x)`, answers it:
  the previous / next row of the same cell; past the cell's first / last row the cell above
  / below in the same column (its last / first row); past the table's first / last row,
  none, and `move_rows` goes on to the block above / below as today. For other blocks it is
  `row ± 1`.
- `rows_within` (`:281`), `visible_rows` and `rows_in_a_page` (`:378`) measure by
  `row_top`, which is band-aware (4.3), and order rows by band in a table.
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
| `WidenColumn` | Wider Column | table, width |
| `NarrowColumn` | Narrower Column | table, width |
| `EvenColumnWidths` | Even Column Widths | table, distribute, equal |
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

The menu bar keeps its labels ("Indent", "Move Block Up", "Page Break").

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
  Column, Even Column Widths, separator, Select Table, Paragraph Above Table, Paragraph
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
  (412 + 15), 440 entries (425 + 15). Stage 5 counts them in a scripted run as before
  (`keys:cmd-/; state` with and without `INNER_WORD_ASSISTANT_FAKE=ready`, and the file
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
- Widths are not written: Markdown has no place for them (agents' rewrites keep them, 6.6).

### 6.2 Markdown in (`crates/innerword-export/src/import/markdown.rs`)

- A GitHub table (`Options::ENABLE_TABLES`, `:255`) becomes a table block, in place of
  today's code block and its warning (`Table`, `:988`, and `table_event`, `:1730`, gather
  the cells already; they keep their formatting now instead of being flattened to text).
  The header row is the header, unless every cell of it is empty (then no header and no
  such row). Alignment from the delimiter row. `<br>` in a cell is a line break (the
  importer reads `<br>` already, `:1453`). An image in a cell stays a link with the
  `Image` warning, as an image in a heading or a quote does (`markdown.rs:86`).
- Widths: each column's share is its longest cell line in characters (at least 3), the
  shares made thousandths and held to the minimum. A rough picture of what the writer
  meant; "Even column widths" is one command away.
- A table inside a list item or a quote (GFM allows both) cannot be one block of the
  document: it is kept as today, a code block of aligned text with the `Table` warning, as
  is a table past the limits of 2.5. `ImportWarningKind::Table`
  (`crates/innerword-export/src/import/mod.rs:132`) keeps its name and says that now.
- The exporter's output reads back to the same table (a test holds the round trip, widths
  aside).

### 6.3 DOCX (`crates/innerword-export/src/docx/body.rs:731-944`)

A `w:tbl` with `w:tblPr` (width 100 % of the text, `w:tblLayout w:type="fixed"`, single
borders of half a point in the theme's border grey on Paper, cell margins matching 4.1),
`w:tblGrid` with a `w:gridCol` per column in twips of the text width, and per row a `w:tr`
with `w:cantSplit` (Word then keeps a row on one page when it fits, which is 4.3's rule)
and, on the header row, `w:tblHeader` and a `w:shd` tint. A cell is a `w:tc` with its
`w:tcW` and one `w:p` aligned as its column, whose runs are written as a paragraph's are
(soft breaks as `w:br`, comments as comment ranges, the table's text size on every run),
with no space before or after the paragraph. `w:tblHeader` makes Word repeat the header
row on every page, which page view does not do (section 7).

### 6.4 Plain text, and the copies

`crates/innerword-export/src/plain.rs:184-216`: a table is its tab-separated rows (1.3), a
soft break in a cell a space. "Copy as plain text" and "Copy as Markdown" in the export
picker write the same as the files.

### 6.5 PDF and print

The pages Print makes (section 4.4); nothing of their own. A folder's PDF and its DOCX and
Markdown exports go through the same exporters.

### 6.6 Agents (`innerword-agent`, `innerword-mcp`, `innerword-cli`, `innerword-agent-setup`)

- **Reading**: `innerword get` gives Markdown with GFM tables (6.1); `--format text` the
  plain text, in which a row is a line and its cells are separated by tabs (1.3);
  `--format json` the stored JSON (2.3).
- **Writing**: `append`, `insert`, `replace-section`, `set` and the MCP tools that take
  Markdown make tables from GFM tables (`markdown_in::read_against`,
  `crates/innerword-agent/src/markdown_in.rs:54`, over the importer).
- **`edit`** (`matching::find`, `crates/innerword-agent/src/matching.rs:95`) matches in the
  plain text, so a match can run across a cell edge. As with an image
  (`across_an_image`, `:276`), it is refused with a sentence: "the text to replace runs
  across cells of a table; replace the text of each cell separately, or give the whole
  table as Markdown". The one exception: an old text given as Markdown that is a whole GFM
  table, found as the plain text of a whole table block of the document; then the edit
  replaces that table with what the new text says. `find` marks an occurrence across cells
  (`Occurrence::across_cells`, beside `across_image`).
- **Rewrites keep what they do not change** (`rewrite.rs`): a table's key
  (`KindKey`, `rewrite.rs:82`) is its number of columns, their alignments and its header
  flag, not its widths (Markdown does not say them, as an image's key is its picture and
  not its width). A table that reads the same is not touched; one of the same shape whose
  cells changed is edited cell by cell with the word-by-word rule of paragraphs
  (`edit_block`, `rewrite.rs:422`, applied to each cell's range), so the cells that did not
  change keep their colours, fonts and comments; one whose shape changed is replaced, its
  widths kept when its number of columns stayed. A replaced table's comment threads lose
  their anchors, as a replaced paragraph's do.
- **The live channel** goes to protocol 5 (2.6). Every operation on a document with a
  table runs both ways in the suites of `innerword-agent` and `innerword-cli`, and the two
  libraries are compared row by row, as for every operation today.
- **The skill** (`crates/innerword-agent-setup/src/skill_body.md`, after "Images", `:72`)
  gets a paragraph "Tables": as Markdown a table is a GitHub table, one without a header row
  has an empty first row; a cell holds one line of formatted text and `<br>` for a line
  break; in the plain text a row is a line and its cells are separated by tabs; `edit`
  changes the text inside one cell, and to change a table's shape you give the whole table
  as Markdown as `--old` and the new table as `--new`; widths are kept when the number of
  columns stays. A test holds what the paragraph has to say, and its example runs against
  the built tool.
- **No new tool and no new exit code**; the MCP server keeps 41 tools.

### 6.7 The assistant

- **The side chat** is sent the document as Markdown (`apply::document_markdown`,
  `crates/innerword-app/src/assistant/apply.rs:60`): tables are GFM tables in it. The
  prompts are not changed: the models read and write GFM tables without being told.
- **The quick chat** is sent the selected text: in a table, the covered cells as
  tab-separated rows (1.3).
- **Applying an answer** with the caret in a table goes the way a paste goes (3.6), as an
  answer in a code block does today (`insert_fragment`, `apply.rs:235`, its `in_code`
  branch). An answer that holds a GFM table, applied outside a table, brings the table in
  as a block.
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
- Dragging a column border or a row with the pointer; a handle on the grid.
- The header row repeated at the top of the next sheet in page view and on paper (a DOCX
  does repeat it, through `w:tblHeader`).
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
- A DOCX with tables opened in Word, Pages and LibreOffice: widths, borders, the header row
  repeated, a row kept on a page.
- Dragging across cells with a real pointer; a right-click in a cell; the status bar
  item's menu.
- The print panel with a table (as every print panel: CLAUDE.md, "Printing").
- Everything on an Intel Mac.

## 8. The build: stages

Each stage is a set of crates one agent owns alone, with its deliverables, the tests that
hold them, and a gate: `cargo test -p <crate>` for each of its crates
(`CARGO_TARGET_DIR=target-pure` for the pure ones), and for a GPUI crate also
`cargo build -p innerword-app`. Every stage commits its milestones as CLAUDE.md says
("Commits are incremental"), checks `df -h .` before a large build ("The disk is the
limit"), and leaves no placeholder behaviour behind except the one stage 1 names. The
importer makes tables from stage 2b on, so between 2b and 2d a document an agent or an
import made can hold a table that the editor shows with stage 1's fallback (its cells as
lines of a paragraph). That is a state of the main branch for a few days, never of a
release: nobody ships between stages, and Insert Table reaches the menus only in stage 5.

```
1  core: the model ───────────────┬─> 2a core: editing engine ──┬─> 3a editor: interaction ─┬─> 4a editor-tools ─┐
                                  ├─> 2b export                 │                           ├─> 4b spell         ├─> 5 app, CLAUDE.md
                                  ├─> 2c store                  ├─> 3b agents (after 2a,2b,2c) ──────────────────┤
                                  └─> 2d editor: layout, paint ─┘                           └─> 4c vim ──────────┘
```

### Stage 1: the model and its format (`innerword-core`; alone in the workspace)

Deliverables: `table.rs` (2.1), `BlockKind::Table`, the block's table methods and
invariants (2.2) in `check`, `repair`, the mutators and `is_empty`; JSON version 3 (2.3,
2.4); `plain_text`, `text_in`, `Fragment::to_plain_text`, `Stats::of_text`,
`Document::title` (1.3); `text::line_start` / `line_end` / `char_class` (1.3);
`Document::moved` word moves by cell (3.2); `BlockKind::stands_apart` used by `join`,
`merge_with_next` and `delete_range_impl` (so no merge reaches a table before stage 2a
exists). The new arms of every `match` on `BlockKind` outside the crate (the exporters,
`decorations.rs:584`, `layout/style.rs:397`, `format_bar.rs:480`, `pdf_export.rs`, the
examples and test harnesses): the honest fallback until their stage, the cells' text as
tab-separated lines in the exporters, and in the editor a paragraph's metrics with the
text shaped in its `plain_text` form (a separator as a tab or a line break, the same
offsets), so no control character reaches the text system. That is the
one placeholder of the plan, unreachable from the app, and each later stage replaces its
own.

Tests (`crates/innerword-core`): `a_table_reads_back_as_written`,
`a_document_with_a_table_is_version_3_and_one_without_is_written_as_before`,
`an_older_reader_refuses_version_3`, `reading_a_damaged_table_keeps_the_text_of_every_cell`
(short rows, long rows, missing columns, widths that do not sum, more than 20 columns),
`typed_pasted_and_imported_text_never_makes_a_separator`,
`removing_text_across_cells_keeps_the_shape`, `formatting_never_lands_on_a_separator`,
`a_tab_in_a_cell_becomes_a_space`, `a_one_by_one_empty_table_is_not_an_empty_block`,
`the_plain_text_of_a_table_has_the_length_of_its_text`, `the_title_never_comes_from_a_table`,
`a_table_counts_its_words_and_not_its_separators`, `a_search_never_matches_across_a_cell_edge`,
`left_and_right_cross_a_cell_edge_in_one_step`, `no_merge_reaches_into_a_table`.

Gate: `CARGO_TARGET_DIR=target-pure cargo test -p innerword-core`;
`CARGO_TARGET_DIR=target-pure cargo build -p innerword-cli`; `cargo build -p innerword-app`.

### Stage 2a: the editing engine (`innerword-core`)

After stage 1; beside 2b, 2c and 2d. Deliverables: 3.1 to 3.9 in `EditorState`: next and
previous cell in `indent` / `outdent`, Enter and soft breaks in a cell, the input rule,
3.4's deletion rule, 3.5's coverage (`covered_cells`, `selected_ranges`), copy, cut and
paste with grid filling and growth, the shape commands with their limits, alignment of
columns, move rows, insert table and where it goes, paragraphs above and below, the edges
of Backspace and Delete next to a table, `inherited_attrs` by cell. Commit first what
stage 3a asks of the engine (`covered_cells`, `table_at_caret`, the shape commands'
signatures), so the editor can build against it while the rest is finished.

Tests: `tab_walks_the_cells_and_adds_a_row_at_the_end`,
`shift_tab_in_the_first_cell_changes_nothing`, `enter_in_a_cell_is_a_line_break_in_it`,
`enter_at_the_start_of_a_table_that_opens_the_document_makes_a_paragraph_above`,
`backspace_at_a_cell_start_changes_nothing`, `backspace_below_a_table_goes_into_its_last_cell`,
`delete_above_a_table_goes_into_its_first_cell`,
`text_deletion_never_changes_the_shape_of_a_table`,
`a_selection_from_outside_to_outside_removes_the_table`,
`a_rectangle_is_formatted_cell_by_cell`, `a_comment_over_cells_anchors_in_each_cell`,
`copy_of_cells_is_a_table_of_those_cells`, `pasting_tab_separated_text_fills_and_grows_the_grid`,
`a_pasted_table_is_never_cut`, `every_shape_command_is_one_undo_step`,
`the_pipe_line_and_enter_make_a_table_and_undo_gives_the_line_back`,
`typing_at_a_cell_start_takes_that_cells_formatting`,
`inserting_a_table_last_keeps_a_paragraph_after_it`,
`a_divider_or_image_inserted_in_a_table_goes_below_it`,
`random_edits_and_commands_keep_every_invariant_and_every_cells_text` (a property test:
random sequences of typing, deletion, selection, paste and shape commands on documents with
tables, `Block::check` after each, and no cell text lost by an operation that is not
meant to remove it).

Gate: `CARGO_TARGET_DIR=target-pure cargo test -p innerword-core`;
`cargo build -p innerword-app`.

### Stage 2b: export and import (`innerword-export`)

After stage 1; beside 2a, 2c and 2d. Deliverables: 6.1 to 6.4.

Tests: `a_table_round_trips_through_markdown`,
`a_headerless_table_is_written_with_an_empty_header_and_read_back_without_one`,
`pipes_line_breaks_and_formatting_in_cells_round_trip`, `a_gfm_table_becomes_a_table`,
`a_table_in_a_list_or_a_quote_stays_text_with_a_warning`,
`a_table_past_the_limits_stays_text_with_a_warning`,
`widths_from_markdown_follow_the_longest_cell`,
`the_docx_has_the_grid_the_header_and_the_borders` (the XML of the document part read
back), `plain_text_writes_a_table_as_tab_separated_rows`. And a sample DOCX written to a
temporary directory for a person to open in Word and Pages (section 7).

Gate: `CARGO_TARGET_DIR=target-pure cargo test -p innerword-export`.

### Stage 2c: the store (`innerword-store`)

After stage 1 (it needs nothing of it, only the token); beside the others. Deliverables:
`V6`, `take_steps_up_to`, the token looked for by every writer of content (2.6).

Tests: `a_library_without_a_table_stays_at_schema_5`,
`the_first_content_with_a_table_takes_the_library_to_6_whichever_writer_wrote_it`
(create, save, snapshot, import), `a_version_that_knows_5_refuses_a_library_at_6`,
`a_whiteboard_takes_the_library_to_5_and_no_further`, `a_rolled_back_save_takes_no_step`.

Gate: `CARGO_TARGET_DIR=target-pure cargo test -p innerword-store`.

### Stage 2d: layout and painting (`innerword-editor`)

After stage 1; beside 2a, 2b and 2c. Deliverables: 4.1 to 4.4 and 4.7: `layout/table.rs`,
bands, `Measure` and the slot's row heights, `place_table_paged`, the band-aware `Placed`,
the grid in `plan_block`, the theme token for the header's tint (a small additive change
to `innerword-ui`'s theme, nobody else working there at that moment, or reported as
CLAUDE.md says), estimates, reuse of unchanged cells. The table's interaction is stage 3a;
a table shows and prints here.

Tests (`crates/innerword-editor/tests`): `a_table_is_laid_out_in_its_cells`,
`a_cells_text_is_aligned_as_its_column`, `a_table_row_moves_to_the_next_sheet_whole`,
`a_row_taller_than_a_sheet_breaks_between_its_lines`,
`documents_without_tables_are_placed_exactly_as_before` (every placement of the sample
documents and the generated book, compared with the placements before the change, kept as
a fixture), `the_same_words_on_the_same_lines_and_pages_at_every_zoom` with a table,
`a_printed_table_is_page_views_table` (the print pass's pages against page view, text and
grid), `typing_in_a_cell_shapes_only_that_cell` (a counter of cells shaped),
`twenty_columns_in_a_narrow_window_still_wrap`.

Gate: `cargo test -p innerword-editor`; `cargo build -p innerword-app`.

### Stage 3a: interaction in the editor (`innerword-editor`)

After 2a and 2d (best by the agent of 2d). Deliverables: 4.5, 4.6, the cell as the input
method's document (3.3), the selection of cells drawn (4.4), the 15 actions and the five
new titles (5.1) with their handlers (each taking its command only in a table and letting
it travel on otherwise, 5.5), the overloaded handlers of tab, shift-tab, alt-up, alt-down,
cmd-enter and the align commands (3.2), copy and paste wired to 3.6 (the tab-separated text
for other apps), `Editor::table_at_caret()` for the tools and the app.

Tests: `up_and_down_move_between_cells_at_the_goal_x`, `up_from_the_first_row_leaves_the_table`,
`a_click_in_a_cell_puts_the_caret_there`, `a_click_under_a_short_cell_goes_to_its_end`,
`a_click_on_a_row_continued_on_the_next_sheet`, `a_drag_across_cells_selects_a_rectangle`,
`the_input_method_sees_only_the_cell`, `pageup_and_pagedown_cross_a_long_table`,
`tab_is_next_cell_in_a_table_and_indent_elsewhere`, `a_table_command_outside_a_table_travels_on`,
`copy_of_cells_writes_tab_separated_text_and_the_fragment`.

Gate: `cargo test -p innerword-editor`; `cargo build -p innerword-app`.

### Stage 3b: agents (`innerword-agent`, `innerword-mcp`, `innerword-cli`, `innerword-agent-setup`)

After 2a, 2b and 2c; beside 3a. Deliverables: 6.6: matching across cells and the whole
table exception, `across_cells` in `find`, the table's key and the cell-by-cell edit in
`rewrite.rs`, protocol 5 and its stand-ins, the skill's paragraph, the stand-in runs of
every operation both ways with tables.

Tests: `edit_inside_a_cell_keeps_its_formatting`, `edit_across_cells_is_refused_with_a_sentence`,
`a_whole_table_given_as_markdown_is_replaced`, `set_with_the_same_table_touches_nothing`,
`a_changed_cell_keeps_the_comments_of_the_other_cells`,
`a_table_with_another_shape_keeps_its_widths_when_its_columns_stay`,
`find_marks_an_occurrence_across_cells`, `every_operation_on_a_document_with_a_table_agrees_both_ways`,
`a_version_4_app_and_a_version_5_tool_refuse_each_other`, the skill's test, and in
`innerword-cli` the built tool's `get` of a table in its three formats.

Gate: `CARGO_TARGET_DIR=target-pure cargo test` of the four crates.

### Stage 4a: the tools (`innerword-editor-tools`)

After 3a; beside 4b and 4c. Deliverables: 5.3's insert menu row, format menu section, text
menu submenu and format bar button.

Tests: `the_insert_menu_makes_a_table`, `the_insert_menu_does_not_open_in_a_cell`,
`the_text_menu_in_a_cell_has_the_table_submenu`, `the_format_menu_in_a_cell_leads_with_the_table`,
`the_format_bar_over_cells_offers_the_table_menu`.

Gate: `cargo test -p innerword-editor-tools`; `cargo build -p innerword-app`.

### Stage 4b: spelling (`innerword-spell`)

After 3a; beside 4a and 4c. Deliverables: 1.3's `checkable_text`, an edit in a cell
checking that cell (3.10).

Tests: `a_misspelling_in_a_cell_is_marked`, `two_cells_are_never_one_word`,
`an_edit_in_a_cell_checks_that_cell_again`.

Gate: `cargo test -p innerword-spell`; `cargo build -p innerword-app`.

### Stage 4c: Vim (`innerword-vim`, `innerword-vim-mode`)

After 3a; beside 4a and 4b. Deliverables: 3.10's Vim.

Tests: `zero_and_dollar_stay_in_the_cell`, `dd_empties_a_line_of_a_cell_and_keeps_the_table`,
`o_opens_a_line_in_the_cell`, `j_and_k_move_between_cells`, `visual_mode_across_cells_is_a_rectangle`,
`the_normal_mode_caret_never_stands_on_a_separator`.

Gate: `CARGO_TARGET_DIR=target-pure cargo test -p innerword-vim`; `cargo test -p innerword-vim-mode`;
`cargo build -p innerword-app`.

### Stage 5: the app and CLAUDE.md (`innerword-app`, `innerword-assistant-quick`, then CLAUDE.md)

After everything. Deliverables: the menu bar (5.3), the status bar item and its menu,
the quick chat's capture of covered cells (`innerword-assistant-quick`, `capture.rs`: a
rectangle is sent as its cells' tab-separated rows, not as the byte range between anchor
and head, which would bring cells outside it),
`table_command_came_this_far` and the Turn Into sentence (5.5), `forward_to_text`, the
version preview (3.10), the assistant's apply in a table (6.7), the scripted steps
`table:<rows>x<cols>` (inserts a table of that size at the caret, for QA and measuring)
and `state`'s `table=[row=2/5 column=1/3 covered=2x1 header=on]`, the counts of 5.4,
CLAUDE.md (the workspace table's rows of core, editor, export, store, agent; the document
model paragraph; the keymap table's five rows; a section "Tables" in the manner of
"Images"; "Not in this version"), and the acceptance run.

Tests (`crates/innerword-app/tests/suite/tables.rs`, a new module of the one test binary):
`insert_table_from_the_menu_bar_the_palette_and_the_insert_menu`,
`every_table_command_from_the_palette_the_menu_bar_and_the_context_menu` (the pointer
through `simulate_*`, as `mouse.rs` and `context_menus.rs` do),
`a_table_command_outside_a_table_says_what_it_needs`, `the_status_bar_item_opens_the_table_menu`,
`a_document_with_a_table_survives_a_relaunch`, `the_exports_of_a_document_with_a_table`
(Markdown, DOCX, plain text and the PDF against `Workspace::print_job`'s),
`the_version_history_shows_a_table_as_its_rows`; in `live.rs` an agent's table taken into
the open document and its Undo; in `assistant.rs` an answer with a table applied outside
and inside a table; in `keybindings.rs` the counts. The acceptance run (release build,
`INNER_WORD_DATA_DIR` a temporary directory): `table:1000x5`, then `typecost:` in its
middle cell, `savecost:`, `print:pdf:` and `state`, with the numbers written into CLAUDE.md
as the other features' are.

Gate: `cargo test -p innerword-app`; `cargo build -p innerword-app`; the acceptance run.

## 9. Risks, and what would show each one early

| # | Risk | What shows it early |
|---|---|---|
| 1 | The band-aware placement changes page view for documents without tables (a row moved, a page more). | Stage 2d's `documents_without_tables_are_placed_exactly_as_before` against a fixture of placements taken before the change; the existing print and zoom tests unchanged. |
| 2 | A separator leaks into something a person or an agent reads (a title, a quote, a toast, an export, a snippet, the tool's output). | A test in stages 1, 2b, 3b and 5 that renders every text output of a document with a table (exports, plain text, titles, `get` in each format, the version preview, the comment quotes) and fails on U+001E or U+001F. |
| 3 | Code that treats a block's `text()`, `len()` or `is_empty()` generically does the wrong thing on a table (a merge, an "empty block" removed, a blank line in a rewrite). | `is_empty` false for tables (2.2); stage 2a's property test; each stage greps its crate for `is_empty()`, `.text()` and `BlockKind::Paragraph` comparisons near block edges and says in its commit what it checked. |
| 4 | A large table makes typing slow: the block cloned into undo, laid out again, checked for spelling. | Stage 2d's counter of cells shaped per keystroke (one); stage 5's `typecost` in a 1,000 x 5 table in the release build, compared with a paragraph's (CLAUDE.md's 6 to 10 ms). If it is far over, a cache of cell ranges in `Block` and a cheaper undo copy are the next steps, then a lower row limit. |
| 5 | An input method misbehaves in a cell (a composition that reaches a separator, ranges off by one). | Stage 3a's `the_input_method_sees_only_the_cell` holds the UTF-16 ranges; a person types Japanese in a cell before the release (section 7). |
| 6 | An agent's rewrite damages a table (a word-by-word edit moving text between cells, widths lost). | Stage 3b's both-ways runs; `set_with_the_same_table_touches_nothing`; a property test that writing a document's own Markdown back changes nothing. |
| 7 | Vim's caret or a linewise operation stands on or deletes a separator. | Stage 4c's tests; `Block::remove` keeps separators whatever Vim hands it (2.2), so the worst case is a wrong caret, never a broken table. |
| 8 | A writer of content takes no schema step and a 0.12 opens a library with a table as text. | Stage 2c's test per writer; the store looks for the token in one helper that every writer calls. |
| 9 | Hit-testing and selection drawing are wrong where a table row continues on the next sheet. | Stage 3a's `a_click_on_a_row_continued_on_the_next_sheet`; stage 2d's grid drawn per segment. |
| 10 | A DOCX table looks different in Word or Pages (widths, the header, a row split). | Stage 2b's sample file opened by a person in Word and Pages before stage 5 begins. |
| 11 | Overloaded keys surprise: `tab` in a table that should indent, `alt-up` that should move the table. | The titles say both (5.1); "Select table" then `alt-up` moves the table; the acceptance run and the first people who use it. Nothing in code shows it; it is a decision (section 10). |
| 12 | The lazy schema step locks 0.12 out of a library a writer only tried a table in. | Accepted (the same holds for whiteboards); the release notes say it. |

## 10. Questions the code does not settle

1. **Enter in a cell**: a line break in the cell (chosen, as Word, Pages and Google Docs)
   or a move to the cell below (as a spreadsheet)?
2. **Deleting**: text deletion never changes a table's shape (chosen) or Word's rule
   (Backspace on a fully selected table removes it, Delete empties it)?
3. **The header row's look**: tinted with a heavier rule, its text not bold (chosen), or
   drawn bold?
4. **Reusing keys** (`tab`, `shift-tab`, `alt-up`, `alt-down`, `cmd-enter` do the table's
   thing in a table, chosen) or a key context "In a table" with commands of their own?
5. **`tab`** lands at the end of the next cell's text (chosen) or selects it (Word)?
6. **Counts and title**: a table counts as one paragraph and never gives the title
   (chosen)?
7. **Protocol 5** (chosen): a newer tool through an older app is refused entirely.
8. **Limits**: 20 columns and 1,000 rows?
9. **Not in this version**: dragging a column border, and the header row repeated on the
   next sheet. Either could be a later stage.
10. **The visible control**: a status bar item "Table" (chosen) or a button drawn beside
    the table?
11. **The input rule** `| a | b |` and Enter: wanted?
