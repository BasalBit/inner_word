//! Finding a piece of text in a document: what an edit's `old_text` and a comment's
//! `quote` are matched against.
//!
//! The text of a document, for this purpose, is the text of its blocks with one line
//! break between two blocks (a soft line break inside a block is a line break too). A
//! match may run across blocks.
//!
//! An image is a block without text: an empty line in that text. So a text that names
//! the paragraph before an image and the one after it, with an empty line between them,
//! is found across the image, and replacing it would take the image away without a word
//! about it. An edit therefore asks [`across_an_image`] of every match it is about to
//! replace. A text read as Markdown that names the image where it stands
//! (`![…](image:<id>)`) is found there too, and only there: then the image is part of
//! what was asked for.
//!
//! A table is its flat text there (`innerword_core::flat_text`: a tab between cells, a
//! line break between rows, a space for a line break inside a cell), as many bytes as the
//! block's text, so every offset of the match is the offset in the block. A match inside
//! one cell is an edit of that cell; any other match that touches a table block would
//! move text between cells (or between a cell and the text outside), and an edit refuses
//! it ([`touches_a_table`]) unless the old text is a whole table given as Markdown. A text
//! read as Markdown is looked for first with the line breaks of cells as line breaks
//! (`<br>` in the Markdown an agent reads), and then as the plain text has them, a space.

use innerword_core::table::{CELL_END, ROW_END};
use innerword_core::{Block, Document, ImageId, Position, TextRange, text};

use crate::error::{Error, Occurrence, Result};
use crate::markdown_in;
use crate::rewrite;
use crate::sections::heading_above;
use crate::types::MatchedAs;

/// How many occurrences an error or a listing names.
pub(crate) const SHOWN_OCCURRENCES: usize = 10;

/// The text of a document as one string, and the way back to positions.
pub(crate) struct Flat {
    text: String,
    /// The offset in `text` at which each block starts.
    starts: Vec<usize>,
}

impl Flat {
    /// The text of `document`.
    pub(crate) fn of(document: &Document) -> Flat {
        let mut starts = Vec::with_capacity(document.block_count());
        let mut at = 0;
        for block in document.blocks() {
            starts.push(at);
            at += block.len() + 1;
        }
        Flat {
            text: document.plain_text(),
            starts,
        }
    }

    /// The text of `document` with a line break inside a cell of a table as the line break
    /// it is, where the plain text has a space for it: what a text read as Markdown is looked
    /// for in first, since the Markdown an agent reads writes that line break as `<br>`.
    /// Offset for offset the text of [`Flat::of`] (a line break is one byte, as a space is).
    fn with_line_breaks_in_cells(document: &Document) -> Flat {
        let mut starts = Vec::with_capacity(document.block_count());
        let mut at = 0;
        for block in document.blocks() {
            starts.push(at);
            at += block.len() + 1;
        }
        let mut text = String::with_capacity(at);
        for (index, block) in document.blocks().iter().enumerate() {
            if index > 0 {
                text.push('\n');
            }
            if block.is_table() {
                text.extend(block.text().chars().map(|c| match c {
                    CELL_END => '\t',
                    ROW_END => '\n',
                    c => c,
                }));
            } else {
                text.push_str(&block.flat_text());
            }
        }
        debug_assert_eq!(text.len() + 1, at.max(1));
        Flat { text, starts }
    }

    /// The position of offset `offset` of the text. An offset on the line break between
    /// two blocks is the end of the first.
    fn position(&self, offset: usize) -> Position {
        let block = self.starts.partition_point(|&start| start <= offset) - 1;
        Position::new(block, offset - self.starts[block])
    }

    /// Every place where `needle` stands, left to right, without overlaps. A match starts
    /// and ends between two characters as a reader sees them (never inside a letter with
    /// its accent, or an emoji made of several code points).
    fn find(&self, document: &Document, needle: &str) -> Vec<TextRange> {
        let mut found = Vec::new();
        if needle.is_empty() {
            return found;
        }
        let mut from = 0;
        while from <= self.text.len() {
            let Some(at) = self.text[from..].find(needle) else {
                break;
            };
            let start = self.position(from + at);
            let end = self.position(from + at + needle.len());
            let whole =
                text::is_grapheme_boundary(document.blocks()[start.block].text(), start.offset)
                    && text::is_grapheme_boundary(document.blocks()[end.block].text(), end.offset);
            if whole {
                found.push(TextRange::new(start, end));
                from += at + needle.len();
            } else {
                from = text::ceil_char_boundary(&self.text, from + at + 1);
            }
        }
        found
    }
}

/// Where a piece of text was found.
pub(crate) struct Matches {
    /// The places, in the order of the document.
    pub(crate) ranges: Vec<TextRange>,
    /// How the text was found. `None` when it was not.
    pub(crate) matched_as: Option<MatchedAs>,
    /// The text, read as Markdown, is one whole table and nothing else: a match that is
    /// exactly one table block of the document is then that table named as a whole, and
    /// an edit may replace it ([`touches_a_table`]).
    pub(crate) whole_table: bool,
}

/// Looks for `wanted` in `document`: as it stands, and when that finds nothing and
/// `literal` is not set, read as Markdown (so a piece copied from the Markdown form of
/// the document finds its place). Line breaks at the ends of `wanted` do not count.
pub(crate) fn find(document: &Document, wanted: &str, literal: bool) -> Result<Matches> {
    let normalized = text::normalize_input(wanted);
    let needle = normalized.trim_matches('\n');
    if needle.is_empty() {
        return Err(Error::invalid("the text to look for is empty"));
    }
    let flat = Flat::of(document);
    let ranges = flat.find(document, needle);
    if !ranges.is_empty() {
        return Ok(Matches {
            ranges,
            matched_as: Some(MatchedAs::Text),
            whole_table: false,
        });
    }
    if !literal {
        let read = markdown_in::read_against(needle, document);
        let blocks = read.blocks();
        // A whole table given as Markdown is the table blocks of the document that read as
        // its flat text, every byte of it: line breaks at its ends are rows of its own (an
        // empty first or last row of a table of one column), so the flat text is not
        // trimmed and not looked for as a piece of the text, where an empty first row
        // would be found on the line break before the table.
        if blocks.len() == 1 && blocks[0].is_table() {
            let wanted = blocks[0].flat_text();
            // A table whose header row is on and empty reads, without the mark the
            // exporter writes for it, as a table without a header: such a table is the
            // one named when the rest of it is.
            let headed = blocks[0]
                .as_table()
                .filter(|table| !table.header())
                .map(|table| format!("{}\n{wanted}", "\t".repeat(table.columns() - 1)));
            let ranges: Vec<TextRange> = document
                .blocks()
                .iter()
                .enumerate()
                .filter(|(_, block)| {
                    block.is_table()
                        && (block.flat_text() == wanted
                            || headed.as_ref().is_some_and(|headed| {
                                block.column_count() == blocks[0].column_count()
                                    && rewrite::has_an_empty_header_row(block)
                                    && block.flat_text() == *headed
                            }))
                })
                .map(|(index, block)| {
                    TextRange::new(Position::new(index, 0), Position::new(index, block.len()))
                })
                .collect();
            if !ranges.is_empty() {
                return Ok(Matches {
                    ranges,
                    matched_as: Some(MatchedAs::Markdown),
                    whole_table: true,
                });
            }
        }
        let as_text = blocks
            .iter()
            .map(|block| block.flat_text())
            .collect::<Vec<_>>()
            .join("\n");
        let as_text = as_text.trim_matches('\n');
        let named = Named::of(blocks);
        let look = |flat: &Flat| -> Vec<TextRange> {
            flat.find(document, as_text)
                .into_iter()
                .filter_map(|range| named.at(document, range))
                .collect()
        };
        let ranges: Vec<TextRange> = if as_text.is_empty() {
            // Nothing but image lines: the places where those images stand in a row.
            rows(document, &named.before)
        } else {
            // A line break of the text (`<br>`, as a line break inside a cell reads in
            // Markdown) is first looked for where a cell has that line break; then, as
            // the plain text has it, where a space stands for it.
            let breaks_in_cells = as_text.contains('\n')
                && document
                    .blocks()
                    .iter()
                    .any(|block| block.is_table() && block.text().contains('\n'));
            let mut ranges = if breaks_in_cells {
                look(&Flat::with_line_breaks_in_cells(document))
            } else {
                Vec::new()
            };
            if ranges.is_empty() && as_text != needle {
                ranges = look(&flat);
            }
            ranges
        };
        if !ranges.is_empty() {
            return Ok(Matches {
                ranges,
                matched_as: Some(MatchedAs::Markdown),
                whole_table: blocks.len() == 1 && blocks[0].is_table(),
            });
        }
        let ranges = quoted_rows(document, &flat, needle);
        if !ranges.is_empty() {
            return Ok(Matches {
                ranges,
                matched_as: Some(MatchedAs::Markdown),
                whole_table: false,
            });
        }
    }
    Ok(Matches {
        ranges: Vec::new(),
        matched_as: None,
        whole_table: false,
    })
}

/// Where a text that quotes cells of a table as the Markdown an agent reads writes them
/// stands: a row is a line, its cells are divided by `|` (`Novelist | Rome`, `| Ann |
/// Novelist |`), and lines of text may stand before and after the rows. Such a quote is
/// no Markdown table (it has no delimiter row) and reads as a paragraph with pipes in it,
/// which the document does not have; read as the rows of a table it is the place it
/// quotes, across cells, into a table or out of one, which an edit refuses and `find`
/// marks ([`touches_a_table`]) as it does for the same quote with tabs between the
/// cells. Only such places are answered: a quote that lies inside one cell is the text of
/// that cell, and is found as such or not at all (its new text would be read as a
/// paragraph with pipes). Each row is read as the one row of a table under an empty
/// header row (which says "no header"), with as many cells as it has.
fn quoted_rows(document: &Document, flat: &Flat, needle: &str) -> Vec<TextRange> {
    let lines: Vec<&str> = needle.lines().collect();
    let Some(first) = lines.iter().position(|line| holds_a_pipe(line)) else {
        return Vec::new();
    };
    let last = lines
        .iter()
        .rposition(|line| holds_a_pipe(line))
        .unwrap_or(first);
    if !lines[first..=last].iter().all(|line| holds_a_pipe(line)) {
        return Vec::new();
    }
    // Each row by itself, so that a row with fewer cells than another (a quote that
    // begins or ends inside a row) is not padded with empty cells.
    let mut texts: Vec<String> = Vec::with_capacity(last - first + 3);
    let text_of = |markdown: &str| -> String {
        markdown_in::read_against(markdown, document)
            .blocks()
            .iter()
            .map(|block| block.flat_text().into_owned())
            .collect::<Vec<_>>()
            .join("\n")
    };
    if first > 0 {
        texts.push(text_of(&lines[..first].join("\n")));
    }
    for line in &lines[first..=last] {
        // A row that does not begin with a pipe begins with a cell, as GFM reads it.
        let line = line.trim();
        let row = if line.starts_with('|') {
            line.to_string()
        } else {
            format!("| {line}")
        };
        let read = markdown_in::read_against(&format!("|  |\n| --- |\n{row}\n"), document);
        match read.blocks() {
            [table] if table.is_table() => texts.push(table.flat_text().into_owned()),
            _ => return Vec::new(),
        }
    }
    if last + 1 < lines.len() {
        texts.push(text_of(&lines[last + 1..].join("\n")));
    }
    let as_text = texts.join("\n");
    let as_text = as_text.trim_matches('\n');
    if as_text.is_empty() {
        return Vec::new();
    }
    flat.find(document, as_text)
        .into_iter()
        .filter(|range| touches_a_table(document, range, false).is_some())
        .collect()
}

/// Whether a line of a quote holds a pipe that no backslash escapes: what divides two
/// cells of a row in Markdown.
fn holds_a_pipe(line: &str) -> bool {
    let mut escaped = false;
    for c in line.chars() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '|' {
            return true;
        }
    }
    false
}

/// The pictures of the image blocks among `blocks`, in order.
fn images_of(blocks: &[Block]) -> Vec<ImageId> {
    blocks
        .iter()
        .filter_map(|block| block.as_image().map(|image| image.id))
        .collect()
}

/// The pictures of the image blocks a match runs across, in order. (A match of text
/// never begins or ends on one: an image has no text, and the text that is looked for
/// has no line break at its ends.)
fn images_in(document: &Document, range: &TextRange) -> Vec<ImageId> {
    let last = range.end.block.min(document.block_count() - 1);
    images_of(&document.blocks()[range.start.block.min(last)..=last])
}

/// A block without text, as a text that was read as Markdown names it: the image with
/// this picture, or (`None`) anything else without text (a divider, an empty line).
type Line = Option<ImageId>;

fn line_of(block: &Block) -> Line {
    block.as_image().map(|image| image.id)
}

/// Whether the blocks of `document` from `at` on are `lines`, one for one.
fn stand(document: &Document, at: usize, lines: &[Line]) -> bool {
    lines.iter().enumerate().all(|(offset, line)| {
        document
            .blocks()
            .get(at + offset)
            .is_some_and(|block| block.is_empty() && line_of(block) == *line)
    })
}

/// The places where `lines` stand as blocks in a row: each from the first of them to
/// the last.
fn rows(document: &Document, lines: &[Line]) -> Vec<TextRange> {
    let mut found = Vec::new();
    let mut at = 0;
    while !lines.is_empty() && at + lines.len() <= document.block_count() {
        if stand(document, at, lines) {
            found.push(TextRange::new(
                Position::new(at, 0),
                Position::new(at + lines.len() - 1, 0),
            ));
            at += lines.len();
        } else {
            at += 1;
        }
    }
    found
}

/// The images a text that was read as Markdown names, by where they stand in it.
struct Named {
    /// The blocks without text before its first line of text, from the first image
    /// among them on (none when there is no image there: empty lines at the ends of a
    /// text do not count). For a text without any line of text: from its first image
    /// to its last.
    before: Vec<Line>,
    /// The images between its lines of text.
    inside: Vec<ImageId>,
    /// The blocks without text after its last line of text, up to the last image
    /// among them.
    after: Vec<Line>,
}

impl Named {
    fn of(blocks: &[Block]) -> Named {
        let first = blocks.iter().position(|block| !block.is_empty());
        let last = blocks.iter().rposition(|block| !block.is_empty());
        let (head, core, tail) = match (first, last) {
            (Some(first), Some(last)) => {
                (&blocks[..first], &blocks[first..=last], &blocks[last + 1..])
            }
            _ => (blocks, &blocks[..0], &blocks[..0]),
        };
        // Without a line of text the images are a row of their own: from the first
        // to the last.
        let head = match (
            first,
            head.iter().rposition(|block| block.kind().is_image()),
        ) {
            (None, Some(last_image)) => &head[..=last_image],
            _ => head,
        };
        let before = match head.iter().position(|block| block.kind().is_image()) {
            Some(image) => head[image..].iter().map(line_of).collect(),
            None => Vec::new(),
        };
        let after = match tail.iter().rposition(|block| block.kind().is_image()) {
            Some(image) => tail[..=image].iter().map(line_of).collect(),
            None => Vec::new(),
        };
        Named {
            before,
            inside: images_of(core),
            after,
        }
    }

    /// The match `range` of the text's own lines as a match of the whole text, the
    /// image lines at its ends included; `None` when the images are not there as the
    /// text names them. Exactly the images the text names between its lines stand inside
    /// the match (so a text that names none is never found across one), and the image
    /// lines at its ends are the blocks right before and right after it.
    fn at(&self, document: &Document, mut range: TextRange) -> Option<TextRange> {
        if images_in(document, &range) != self.inside {
            return None;
        }
        if !self.before.is_empty() {
            let first = range.start.block.checked_sub(self.before.len())?;
            if range.start.offset != 0 || !stand(document, first, &self.before) {
                return None;
            }
            range.start = Position::new(first, 0);
        }
        if !self.after.is_empty() {
            let last = range.end.block;
            let whole = range.end.offset == document.blocks()[last].len();
            if !whole || !stand(document, last + 1, &self.after) {
                return None;
            }
            range.end = Position::new(last + self.after.len(), 0);
        }
        Some(range)
    }
}

/// Whether replacing the match `range` would take an image with it that the text of the
/// match does not name: the match was found as plain text (`matched_as`) and an image
/// stands inside it. What was found as Markdown names every image in it, and no other
/// stands there ([`find`]).
pub(crate) fn across_an_image(
    document: &Document,
    range: &TextRange,
    matched_as: Option<MatchedAs>,
) -> bool {
    matched_as != Some(MatchedAs::Markdown) && !images_in(document, range).is_empty()
}

/// What an edit is told when its old text runs across an image.
pub(crate) const ACROSS_AN_IMAGE: &str = "the text to replace runs across an image; read the place again and replace the text \
     before and after the image separately, or name the image as it reads in Markdown";

/// How a match touches a table without being inside one cell of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TableTouch {
    /// Both ends are in a table (one or two): it runs across cells.
    AcrossCells,
    /// It starts outside a table and ends inside one.
    Into,
    /// It starts inside a table and ends outside it.
    Out,
    /// It starts and ends outside a table that stands between its ends.
    Around,
}

impl TableTouch {
    /// What an edit is told: the case, and what to do instead.
    pub(crate) fn sentence(self) -> String {
        let case = match self {
            TableTouch::AcrossCells => "runs across cells of a table",
            TableTouch::Into => "runs into a table",
            TableTouch::Out => "runs out of a table",
            TableTouch::Around => "runs across a table",
        };
        format!(
            "the text to replace {case}; quote text within one cell, or give the whole table \
             as Markdown as the old text and the new table as the new text"
        )
    }
}

/// Whether replacing the match `range` would touch a table block without being inside
/// one cell of it: across cells, from text outside a table into a cell, from a cell out
/// to the text outside, or around a whole table. Replacing such a match would move text
/// between cells (or into a table from outside), so an edit refuses it, as it refuses a
/// match across an image. A match with both ends in one cell of one table block is not
/// touching in this sense. The one match that is taken whatever it covers is a whole
/// table block named as Markdown (`whole_table`: the old text read as one whole table,
/// [`Matches::whole_table`]): the edit then replaces that table.
pub(crate) fn touches_a_table(
    document: &Document,
    range: &TextRange,
    whole_table: bool,
) -> Option<TableTouch> {
    let last = range.end.block.min(document.block_count() - 1);
    let first = range.start.block.min(last);
    let blocks = &document.blocks()[first..=last];
    if !blocks.iter().any(Block::is_table) {
        return None;
    }
    if first == last {
        let block = &blocks[0];
        let same_cell = block.cell_at(range.start.offset).map(|(cell, _)| cell)
            == block.cell_at(range.end.offset).map(|(cell, _)| cell);
        if same_cell {
            return None;
        }
        return if whole_table && range.start.offset == 0 && range.end.offset == block.len() {
            None
        } else {
            Some(TableTouch::AcrossCells)
        };
    }
    Some(
        match (blocks[0].is_table(), blocks[blocks.len() - 1].is_table()) {
            (true, true) => TableTouch::AcrossCells,
            (false, true) => TableTouch::Into,
            (true, false) => TableTouch::Out,
            (false, false) => TableTouch::Around,
        },
    )
}

/// Whether the match `range` is exactly one table block, named as a whole: the only
/// match that an edit replaces as a table.
pub(crate) fn is_a_whole_table(document: &Document, range: &TextRange, whole_table: bool) -> bool {
    whole_table
        && range.start.block == range.end.block
        && document
            .blocks()
            .get(range.start.block)
            .is_some_and(|block| {
                block.is_table() && range.start.offset == 0 && range.end.offset == block.len()
            })
}

/// The matches a request means: the only one, the one `occurrence` numbers (from 1), or
/// with `all` every one. Fails with [`Error::NoMatch`] and [`Error::NotUnique`].
pub(crate) fn choose(
    document: &Document,
    wanted: &str,
    matches: &Matches,
    all: bool,
    occurrence: Option<usize>,
) -> Result<Vec<TextRange>> {
    let count = matches.ranges.len();
    if count == 0 {
        return Err(Error::NoMatch {
            text: wanted.to_string(),
            hint: near_miss(document, wanted),
        });
    }
    if let Some(number) = occurrence {
        return match matches.ranges.get(number.wrapping_sub(1)) {
            Some(range) => Ok(vec![*range]),
            None => Err(Error::invalid(format!(
                "the text occurs {count} time{} in the document, so there is no occurrence \
                 {number}",
                if count == 1 { "" } else { "s" }
            ))),
        };
    }
    if all || count == 1 {
        return Ok(matches.ranges.clone());
    }
    Err(Error::NotUnique {
        text: wanted.to_string(),
        count,
        occurrences: occurrences_of(document, matches, SHOWN_OCCURRENCES),
    })
}

/// The first `limit` matches as data: number, block, heading and the line around each,
/// and whether an edit would refuse it for running across an image ([`across_an_image`];
/// `matched_as` is how the text was found).
pub(crate) fn occurrences(
    document: &Document,
    ranges: &[TextRange],
    matched_as: Option<MatchedAs>,
    limit: usize,
) -> Vec<Occurrence> {
    occurrences_in(document, ranges, matched_as, false, limit)
}

/// [`occurrences`] of what [`find`] found, a whole table named as Markdown included
/// (an edit takes that one, so it is not marked).
pub(crate) fn occurrences_of(
    document: &Document,
    matches: &Matches,
    limit: usize,
) -> Vec<Occurrence> {
    occurrences_in(
        document,
        &matches.ranges,
        matches.matched_as,
        matches.whole_table,
        limit,
    )
}

fn occurrences_in(
    document: &Document,
    ranges: &[TextRange],
    matched_as: Option<MatchedAs>,
    whole_table: bool,
    limit: usize,
) -> Vec<Occurrence> {
    ranges
        .iter()
        .take(limit)
        .enumerate()
        .map(|(index, range)| Occurrence {
            occurrence: index + 1,
            block: range.start.block,
            heading: heading_above(document, range.start.block),
            context: context(document, range),
            across_image: across_an_image(document, range, matched_as),
            across_cells: touches_a_table(document, range, whole_table).is_some(),
            element: None,
        })
        .collect()
}

/// The line a match is on, shortened around the match.
fn context(document: &Document, range: &TextRange) -> String {
    const AROUND: usize = 40;
    // A table as its flat text, offset for offset: no separator reaches an answer.
    let block = document.blocks()[range.start.block].flat_text();
    let block: &str = &block;
    let start = range.start.offset.min(block.len());
    let end = if range.end.block == range.start.block {
        range.end.offset.min(block.len())
    } else {
        block.len()
    };
    let before: Vec<char> = block[..start].chars().collect();
    let after: Vec<char> = block[end..].chars().collect();
    let mut line = String::new();
    if before.len() > AROUND {
        line.push('\u{2026}');
    }
    line.extend(&before[before.len().saturating_sub(AROUND)..]);
    line.push_str(&block[start..end]);
    if range.end.block != range.start.block {
        line.push('\u{23ce}');
        line.push('\u{2026}');
    } else {
        line.extend(&after[..after.len().min(AROUND)]);
        if after.len() > AROUND {
            line.push('\u{2026}');
        }
    }
    line.replace('\n', "\u{23ce}")
}

/// For a text that was not found: the place where it stands with other quotation marks,
/// dashes, spaces or capitals, when there is one.
fn near_miss(document: &Document, wanted: &str) -> Option<String> {
    fn fold(c: char) -> char {
        match c {
            '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{2032}' => '\'',
            '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{2033}' => '"',
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            c if c.is_whitespace() => ' ',
            c => c.to_lowercase().next().unwrap_or(c),
        }
    }
    let needle: String = wanted.trim().chars().map(fold).collect();
    if needle.is_empty() {
        return None;
    }
    let text = document.plain_text();
    let folded: String = text.chars().map(fold).collect();
    let at = folded.find(&needle)?;
    // Every character folds to one character: count characters to find the place in the
    // text as it is.
    let first = folded[..at].chars().count();
    let length = needle.chars().count();
    let found: String = text.chars().skip(first).take(length).collect();
    Some(format!(
        "The document has it with other quotation marks, dashes, spaces or capitals: {}. \
         Give the text exactly as it stands there",
        crate::error::quoted_excerpt(&found)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use innerword_core::{Block, BlockKind, InlineAttrs, InlineStyle};

    fn sample() -> Document {
        Document::from_blocks(vec![
            Block::with_text(BlockKind::heading(1), "Harbour"),
            Block::paragraph("The ")
                .with_span("Maren", InlineAttrs::default().with(InlineStyle::Italic))
                .with_span(" left at dawn. The gulls left too.", InlineAttrs::default()),
            Block::paragraph("It\u{2019}s caf\u{e9} time, e\u{301}t\u{e9}."),
            Block::with_text(BlockKind::BulletItem, "one"),
            Block::with_text(BlockKind::BulletItem, "two"),
        ])
    }

    #[test]
    fn text_is_found_as_it_stands_and_across_blocks() {
        let document = sample();
        let found = find(&document, "left", false).unwrap();
        assert_eq!(found.matched_as, Some(MatchedAs::Text));
        assert_eq!(
            found.ranges,
            [
                TextRange::in_block(1, 10, 14),
                TextRange::in_block(1, 34, 38)
            ]
        );
        // Across two blocks, and with the line breaks an agent leaves at the ends.
        let found = find(&document, "\nHarbour\nThe Maren\n", false).unwrap();
        assert_eq!(
            found.ranges,
            [TextRange::new(Position::new(0, 0), Position::new(1, 9))]
        );
        assert!(find(&document, "Left", false).unwrap().ranges.is_empty());
        assert!(matches!(
            find(&document, "\n", false),
            Err(Error::Invalid { .. })
        ));
        // Never inside a letter and its accent.
        assert!(find(&document, ", e", false).unwrap().ranges.is_empty());
        assert_eq!(find(&document, "caf\u{e9}", false).unwrap().ranges.len(), 1);
    }

    #[test]
    fn markdown_is_read_when_the_text_does_not_stand_as_given() {
        let document = sample();
        let found = find(&document, "The *Maren* left", false).unwrap();
        assert_eq!(found.matched_as, Some(MatchedAs::Markdown));
        assert_eq!(found.ranges, [TextRange::in_block(1, 0, 14)]);
        let found = find(&document, "- one\n- two", false).unwrap();
        assert_eq!(found.matched_as, Some(MatchedAs::Markdown));
        assert_eq!(
            found.ranges,
            [TextRange::new(Position::new(3, 0), Position::new(4, 3))]
        );
        // A blank line between two paragraphs is one line break in the document.
        let found = find(&document, "# Harbour\n\nThe *Maren*", false).unwrap();
        assert_eq!(found.ranges.len(), 1);
        // Taken literally, none of this is there.
        let found = find(&document, "The *Maren* left", true).unwrap();
        assert!(found.ranges.is_empty());
        assert_eq!(found.matched_as, None);
    }

    /// A document with two pictures: `[Harbour] [A] [One.] [---] [B] [B] [Two.] [A]`.
    fn pictures() -> (Document, String, String) {
        use innerword_core::{Image, ImageId};
        let id = |digit: char| ImageId::parse(&digit.to_string().repeat(32)).unwrap();
        let image = |digit: char| Block::image(Image::new(id(digit), (40, 30), 72));
        let document = Document::from_blocks(vec![
            Block::with_text(BlockKind::heading(1), "Harbour"),
            image('a'),
            Block::paragraph("One."),
            Block::new(BlockKind::Divider),
            image('b'),
            image('b'),
            Block::paragraph("Two."),
            image('a'),
        ]);
        let line = |digit: char| format!("![](image:{})", id(digit));
        (document, line('a'), line('b'))
    }

    #[test]
    fn an_image_is_an_empty_line_and_a_text_that_names_it_is_found_where_it_stands() {
        let (document, a, b) = pictures();
        let at = |first: (usize, usize), last: (usize, usize)| {
            TextRange::new(
                Position::new(first.0, first.1),
                Position::new(last.0, last.1),
            )
        };
        let found = |wanted: &str| find(&document, wanted, false).unwrap();

        // As plain text, the lines before and after an image are found across it: the
        // empty line between them is the image. An edit asks, and refuses.
        let across = found("Harbour\n\nOne.");
        assert_eq!(across.matched_as, Some(MatchedAs::Text));
        assert_eq!(across.ranges, [at((0, 0), (2, 4))]);
        assert!(across_an_image(
            &document,
            &across.ranges[0],
            across.matched_as
        ));
        let beside = found("One.");
        assert!(!across_an_image(
            &document,
            &beside.ranges[0],
            beside.matched_as
        ));

        // As Markdown that names the image between its lines: found, and for an edit
        // to replace.
        let named = found(&format!("# Harbour\n\n{a}\n\nOne."));
        assert_eq!(named.matched_as, Some(MatchedAs::Markdown));
        assert_eq!(named.ranges, [at((0, 0), (2, 4))]);
        assert!(!across_an_image(
            &document,
            &named.ranges[0],
            named.matched_as
        ));
        // Another image, no image, or something else without text in its place: not there.
        for other in [
            format!("# Harbour\n\n{b}\n\nOne."),
            "# Harbour\n\n---\n\nOne.".to_string(),
            format!("# Harbour\n\n{a}\n\n{a}\n\nOne."),
        ] {
            assert_eq!(found(&other).ranges, [], "{other}");
        }
        // Markdown that names no image is never found across one.
        assert_eq!(found("**One.**\n\n---\n\n---\n\n---\n\nTwo.").ranges, []);

        // The image lines a text begins or ends with are the blocks right beside its
        // own lines, and the match runs from the first to the last of them.
        assert_eq!(found(&format!("{a}\n\nOne.")).ranges, [at((1, 0), (2, 4))]);
        assert_eq!(
            found(&format!("# Harbour\n\n{a}")).ranges,
            [at((0, 0), (1, 0))]
        );
        assert_eq!(
            found(&format!("One.\n\n---\n\n{b}\n\n{b}")).ranges,
            [at((2, 0), (5, 0))]
        );
        assert_eq!(
            found(&format!("{b}\n\nTwo.\n\n{a}")).ranges,
            [at((5, 0), (7, 0))]
        );
        for not_beside in [
            // The image is not the block before, a divider is between, or the text
            // does not begin or end where its block does.
            format!("{b}\n\nOne."),
            format!("One.\n\n{b}"),
            format!("{a}\n\nne."),
            format!("# Harb\n\n{a}"),
            format!("{a}\n\n{a}\n\nOne."),
        ] {
            assert_eq!(found(&not_beside).ranges, [], "{not_beside}");
        }

        // Image lines and nothing else: the image blocks themselves, wherever they
        // stand in that row.
        let alone = found(&a);
        assert_eq!(alone.matched_as, Some(MatchedAs::Markdown));
        assert_eq!(alone.ranges, [at((1, 0), (1, 0)), at((7, 0), (7, 0))]);
        assert_eq!(found(&b).ranges, [at((4, 0), (4, 0)), at((5, 0), (5, 0))]);
        assert_eq!(found(&format!("{b}\n\n{b}")).ranges, [at((4, 0), (5, 0))]);
        assert_eq!(found(&format!("{b}\n\n{a}")).ranges, []);
        // What is no image and has no text is not looked for (as before images).
        assert_eq!(found("---").ranges, []);
        // Taken literally, the line is the characters it is, which stand nowhere.
        assert_eq!(find(&document, &a, true).unwrap().ranges, []);
    }

    #[test]
    fn one_match_or_a_choice() {
        let document = sample();
        let two = find(&document, "left", false).unwrap();
        match choose(&document, "left", &two, false, None) {
            Err(Error::NotUnique {
                count, occurrences, ..
            }) => {
                assert_eq!(count, 2);
                assert_eq!(occurrences[0].occurrence, 1);
                assert_eq!(occurrences[0].block, 1);
                assert_eq!(occurrences[0].heading.as_deref(), Some("Harbour"));
                assert_eq!(
                    occurrences[1].context,
                    "The Maren left at dawn. The gulls left too."
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            choose(&document, "left", &two, true, None).unwrap().len(),
            2
        );
        assert_eq!(
            choose(&document, "left", &two, false, Some(2)).unwrap(),
            [TextRange::in_block(1, 34, 38)]
        );
        assert!(matches!(
            choose(&document, "left", &two, false, Some(3)),
            Err(Error::Invalid { .. })
        ));
        assert!(matches!(
            choose(&document, "left", &two, false, Some(0)),
            Err(Error::Invalid { .. })
        ));
        let none = find(&document, "It's cafe", false).unwrap();
        assert!(matches!(
            choose(&document, "It's cafe", &none, false, None),
            Err(Error::NoMatch { hint: None, .. })
        ));
        let none = find(&document, "it's caf\u{e9}  time", false).unwrap();
        match choose(&document, "it's caf\u{e9}", &none, false, None) {
            Err(Error::NoMatch {
                hint: Some(hint), ..
            }) => {
                assert!(hint.contains("It\u{2019}s caf\u{e9}"), "{hint}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn long_lines_are_shortened_around_the_match() {
        let document = Document::from_blocks(vec![Block::paragraph(&format!(
            "{}needle{}",
            "a ".repeat(100),
            " b".repeat(100)
        ))]);
        let found = find(&document, "needle", false).unwrap();
        let shown = occurrences(&document, &found.ranges, found.matched_as, 5);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].context.chars().count(), 40 + 6 + 40 + 2);
        assert!(shown[0].context.starts_with('\u{2026}'));
        assert!(shown[0].context.ends_with('\u{2026}'));
        assert_eq!(shown[0].heading, None);
    }
}
