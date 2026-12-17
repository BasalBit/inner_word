//! Placement: where each block's box goes in the scrollable content, in
//! flow view (one column) and in page view (rows distributed over sheets).
//!
//! Placement is a pure function of the previous block's end, the block's
//! [`Measure`] and (for keeping a heading with what follows) the next
//! block's measure. `DocumentLayout` runs it block by block and stores the
//! results; nothing here shapes text.
//!
//! # Content space
//!
//! All y values are in content space: pixels from the top of the scrollable
//! content. In flow view a block's box simply follows the previous one
//! after a gap. In page view sheets are stacked with [`PAGE_GAP`] between
//! them; rows flow from sheet to sheet:
//!
//! - a row is never split and never crosses the bottom of the text area,
//!   and neither does the padding under a block's last row (the panel of
//!   a code block ends inside the text area, not in the margin);
//! - a block may continue on the next sheet at a row boundary, unless its
//!   measure says [`Measure::keep_together`] and it fits on one sheet;
//! - no single row is left alone: a block of up to three rows is not
//!   split, a longer one leaves at least two rows at the bottom of a sheet
//!   and takes at least two to the top of the next;
//! - a heading moves to the next sheet together with the first row of the
//!   block after it, and a run of headings moves together
//!   ([`Measure::keep_with_next`], [`kept_height`]);
//! - the block after a page break starts a new sheet.
//!
//! A block that continues on later sheets keeps one box top; its later
//! rows are moved down by [`RowShift`]s (the distance to the next sheet's
//! text area). Everything that maps rows to y goes through
//! [`row_shift`] / [`Placement`].

use std::rc::Rc;

use gpui::{Pixels, px};
use innerword_core::PageSetup;

use super::{
    block::{Measure, TableMeasure},
    style::{Group, TABLE_HEADER_RULE, TABLE_PAD_Y},
    table::{row_height, row_heights},
};

/// Space between two sheets, in layout units (it zooms with the sheets).
pub(crate) const PAGE_GAP: f32 = 20.;
/// Space between the sheets and the editor's top and bottom edges, in
/// layout units.
pub(crate) const DESK_PADDING: f32 = 24.;
/// Smallest space kept left and right of a sheet, in window pixels: where
/// a sheet is wider than its room, the view scrolls sideways and this
/// much desk shows at either end.
pub(crate) const DESK_SIDE_PADDING: f32 = 16.;
/// Tolerance for "fits on the page" comparisons (lengths in millimetres
/// or inches are not whole points).
const EPSILON: f32 = 0.01;
/// How many blocks after a heading can decide where the heading goes (a
/// run of headings is kept together with the text after it).
pub(crate) const KEEP_LOOKAHEAD: usize = 4;

/// The sheets of page view, in layout units (points). A pure function of
/// the document's page setup: neither the window nor the zoom of the view
/// is in it, so which row stands on which sheet cannot depend on either.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PageGeometry {
    pub(crate) sheet_width: Pixels,
    pub(crate) sheet_height: Pixels,
    pub(crate) margin_top: Pixels,
    pub(crate) margin_bottom: Pixels,
    pub(crate) margin_left: Pixels,
    pub(crate) content_width: Pixels,
    pub(crate) content_height: Pixels,
    pub(crate) gap: Pixels,
}

impl PageGeometry {
    pub(crate) fn new(setup: &PageSetup) -> Self {
        let (page_width, page_height) = setup.page_size();
        let (content_width, content_height) = setup.content_size();
        Self {
            sheet_width: px(page_width),
            sheet_height: px(page_height),
            margin_top: px(setup.margins.top),
            margin_bottom: px(setup.margins.bottom),
            margin_left: px(setup.margins.left),
            content_width: px(content_width.max(1.)),
            content_height: px(content_height.max(1.)),
            gap: px(PAGE_GAP),
        }
    }

    /// x of the sheets' left edge, from the left edge of the text column.
    pub(crate) fn sheet_x(&self) -> Pixels {
        -self.margin_left
    }

    /// Whether `other` places blocks exactly as this geometry does (only
    /// the horizontal measures may differ).
    pub(crate) fn same_flow(&self, other: &Self) -> bool {
        self.sheet_height == other.sheet_height
            && self.margin_top == other.margin_top
            && self.content_height == other.content_height
            && self.gap == other.gap
    }

    /// Distance from one sheet's top to the next one's.
    pub(crate) fn pitch(&self) -> Pixels {
        self.sheet_height + self.gap
    }

    /// Content-space y of the top of sheet `page` (0-based).
    pub(crate) fn sheet_top(&self, page: usize, pad_top: Pixels) -> Pixels {
        pad_top + self.pitch() * page as f32
    }

    /// The sheet whose pitch contains content-space `y` (0-based).
    pub(crate) fn page_at(&self, y: Pixels, pad_top: Pixels) -> usize {
        ((y - pad_top) / self.pitch()).floor().max(0.) as usize
    }
}

/// Rows from `first_row` on are `shift` further down than the block's box
/// alone would put them (cumulative: the last entry at or before a row
/// applies). In a table `first_row` counts bands (see `layout::table`):
/// every entry starts a sheet, and `header` says that the table's header
/// row is drawn again at the top of that sheet, above the band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RowShift {
    pub(crate) first_row: u32,
    pub(crate) shift: f32,
    pub(crate) header: bool,
}

/// The shift of row `row` for a block's shifts.
pub(crate) fn row_shift(shifts: Option<&[RowShift]>, row: usize) -> Pixels {
    let Some(shifts) = shifts else {
        return px(0.);
    };
    let ix = shifts.partition_point(|entry| entry.first_row as usize <= row);
    if ix == 0 {
        px(0.)
    } else {
        px(shifts[ix - 1].shift)
    }
}

/// Where one block goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placement {
    /// Content-space y of the top of the block's box.
    pub(crate) top: f32,
    /// Flow view: content-space y of the bottom of the box. Page view: y
    /// of the bottom of the box inside its last sheet's text area.
    pub(crate) end: f32,
    /// Sheet of the first row (0 in flow view).
    pub(crate) page: u32,
    /// Page view: how far below the top of its sheet's text area the box
    /// starts. `top` is this plus where that text area is in content
    /// space; kept by itself it stays exact however long the document is.
    /// 0 in flow view.
    pub(crate) page_y: f32,
    /// Sheet of the last row.
    pub(crate) end_page: u32,
    pub(crate) shifts: Option<Rc<[RowShift]>>,
}

/// The end of the previous block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Previous<'a> {
    pub(crate) measure: &'a Measure,
    pub(crate) end: f32,
    pub(crate) end_page: u32,
}

/// Vertical space between two neighbouring blocks.
pub(crate) fn gap(previous: &Measure, next: &Measure) -> f32 {
    if previous.group != Group::None && previous.group == next.group {
        previous.group_gap
    } else {
        previous.space_after + next.space_before
    }
}

/// The room a block that is kept with what follows needs on a sheet whose
/// text area is `page_height` tall: its own box, every heading directly
/// after it, and the start ([`Measure::lead`]) of the first block that is
/// not a heading. That start is what the block's own placement asks: for a
/// table its whole first rows where they fit on one sheet with the
/// headings, and otherwise the least it starts with after a heading
/// ([`table_lead`], which [`place_table_paged`] asks of a table below a
/// heading). `None` for a block that is not kept with anything.
pub(crate) fn kept_height<'a>(
    measure: &Measure,
    following: impl Iterator<Item = &'a Measure>,
    page_height: f32,
) -> Option<f32> {
    if !measure.keep_with_next {
        return None;
    }
    let mut total = measure.height();
    let mut previous = measure;
    for next in following.take(KEEP_LOOKAHEAD) {
        total += gap(previous, next);
        if !next.keep_with_next {
            let lead = next.lead(page_height);
            let lead = match &next.table {
                Some(table) if total + lead > page_height + EPSILON => {
                    table_lead(table, next.line_height, page_height, true)
                }
                _ => lead,
            };
            return Some(total + lead);
        }
        total += next.height();
        previous = next;
    }
    Some(total)
}

/// Flow view: the box follows the previous one.
pub(crate) fn place_flow(previous: Option<Previous>, measure: &Measure, pad_top: f32) -> Placement {
    let top = match previous {
        Some(previous) => previous.end + gap(previous.measure, measure),
        None => pad_top,
    };
    Placement {
        top,
        end: top + measure.height(),
        page: 0,
        page_y: 0.,
        end_page: 0,
        shifts: None,
    }
}

/// Page view: the rows are distributed over sheets. `kept` is the block's
/// [`kept_height`].
pub(crate) fn place_paged(
    geometry: &PageGeometry,
    pad_top: f32,
    previous: Option<Previous>,
    measure: &Measure,
    kept: Option<f32>,
) -> Placement {
    let page_height = f32::from(geometry.content_height);
    let pitch = f32::from(geometry.pitch());
    let content_top = |page: u32| pad_top + pitch * page as f32 + f32::from(geometry.margin_top);
    let line_height = measure.line_height.max(1.);
    let rows = measure.rows.max(1);
    let whole = measure.height();

    let (mut page, mut y) = match previous {
        None => (0, 0.),
        Some(previous) if previous.measure.page_break => (previous.end_page + 1, 0.),
        Some(previous) => (
            previous.end_page,
            previous.end + gap(previous.measure, measure),
        ),
    };
    if y > 0. {
        // What has to fit under `y` for the block to start on this sheet.
        let mut needed = measure.lead(page_height);
        if needed > page_height + EPSILON {
            // Too tall to keep together even on an empty sheet.
            needed = measure.pad_top + line_height;
        }
        if let Some(kept) = kept
            && kept <= page_height + EPSILON
        {
            needed = needed.max(kept);
        }
        if y + needed > page_height + EPSILON {
            page += 1;
            y = 0.;
        }
    }

    let top = content_top(page) + y;
    let first_fit = (((page_height - y - measure.pad_top + EPSILON) / line_height).floor() as i64)
        .max(1) as u32;
    // Whether the block can end on a sheet with `count` rows on it: under
    // its last row comes its bottom padding.
    let ends_on = |count: u32, first_sheet: bool| {
        let above = if first_sheet { y + measure.pad_top } else { 0. };
        above + count as f32 * line_height + measure.pad_bottom <= page_height + EPSILON
    };
    if rows <= first_fit && (ends_on(rows, true) || rows < 2) {
        return Placement {
            top,
            end: y + whole,
            page,
            page_y: y,
            end_page: page,
            shifts: None,
        };
    }
    // The block continues on the following sheets: rows per sheet.
    let per_page = (((page_height + EPSILON) / line_height).floor() as i64).max(1) as u32;
    let mut chunks = vec![first_fit.min(rows)];
    let mut left = rows - chunks[0];
    while left > 0 {
        let take = left.min(per_page);
        chunks.push(take);
        left -= take;
    }
    // The sheet the block ends on is too full for its bottom padding: its
    // last two rows go on to the next one, where there is room.
    let last = chunks.len() - 1;
    if chunks[last] >= 2 && !ends_on(chunks[last], last == 0) {
        let moved = 2.min(chunks[last] - 1);
        chunks[last] -= moved;
        chunks.push(moved);
    }
    // The last row does not go to a sheet alone: it takes the one before
    // it along.
    if let [.., before, last] = chunks.as_mut_slice()
        && *last == 1
        && *before >= 3
    {
        *before -= 1;
        *last += 1;
    }
    let mut shifts = Vec::with_capacity(chunks.len() - 1);
    let mut row = chunks[0];
    let mut sheet = page;
    for rows_here in &chunks[1..] {
        sheet += 1;
        // Without the shift the row would sit at `natural`.
        let natural = top + measure.pad_top + row as f32 * line_height;
        shifts.push(RowShift {
            first_row: row,
            shift: content_top(sheet) - natural,
            header: false,
        });
        row += rows_here;
    }
    let rows_on_last = chunks[chunks.len() - 1];
    Placement {
        top,
        end: rows_on_last as f32 * line_height + measure.pad_bottom,
        page,
        page_y: y,
        end_page: sheet,
        shifts: Some(shifts.into()),
    }
}

/// What has to fit under the block before a table for the table to start
/// on a sheet whose text area is `page_height` tall
/// (`docs/tables-design.md`, 4.3 and 4.10): the one answer that the
/// table's placement ([`place_table_paged`]) and the keep of a heading
/// above it ([`kept_height`], through [`Measure::lead`]) both ask.
///
/// - Its first row whole, or with a header row the header row and the
///   whole row after it, so that neither is broken where it could have
///   moved to the next sheet whole.
/// - Right below a heading (`after_heading`), or where that does not fit
///   on a fresh sheet: with a header row, the header row and the first line
///   of the row after it, the least that keeps a header from standing
///   alone at the foot of a sheet (that row then breaks between its
///   lines). A heading asks for the whole rows where they fit on one sheet
///   with it, so after a heading the table always has the room the heading
///   asked for, and keeps no more than that.
/// - Where that does not fit on a fresh sheet either: one line of the
///   first row with its paddings, and for a header row the room of its
///   rule. Keeping together what fits on no sheet cannot succeed, so the
///   table starts where it falls and its first row breaks between its
///   lines; this much on the sheet it starts on is what keeps its first
///   line there.
pub(crate) fn table_lead(
    table: &TableMeasure,
    line_height: f32,
    page_height: f32,
    after_heading: bool,
) -> f32 {
    table_start(
        table.first,
        table.second,
        table.header,
        line_height,
        page_height,
        after_heading,
    )
}

/// [`table_lead`] from the heights of the first two rows.
fn table_start(
    first: f32,
    second: Option<f32>,
    header: bool,
    line_height: f32,
    page_height: f32,
    after_heading: bool,
) -> f32 {
    let fits = |height: f32| height <= page_height + EPSILON;
    let line_height = line_height.max(1.);
    let (together, least) = match second {
        Some(second) if header => (first + second, first + row_height(1, line_height, false)),
        _ => (first, first),
    };
    if !after_heading && fits(together) {
        together
    } else if fits(least) {
        least
    } else {
        row_height(1, line_height, header)
    }
}

/// Page view: a table's rows distributed over sheets
/// (`docs/tables-design.md`, 4.3 and 4.10). `bands` are the lines of each
/// of its rows (see `layout::table`); the shifts count bands.
///
/// - The table starts on a sheet where it is when [`table_lead`] fits
///   under the block before it, and otherwise at the top of the next
///   sheet: that is the one place the table moves as a whole, so its first
///   row is never moved by a shift, and its first band is always on the
///   sheet the table starts on.
/// - A later row that does not fit in what is left of a sheet moves to the
///   next sheet whole when it fits there (on a later sheet the room is the
///   text area less the repeated header); a row taller than that breaks
///   between its bands, filling each sheet. The row right after the header
///   row breaks rather than move, so the header never stands alone at the
///   foot of a sheet, and so does a first row that is broken where the
///   table starts.
/// - A header row no taller than a third of the text area is drawn again
///   at the top of each later sheet (a table with nothing but a header row
///   has no copy), and the first band there stands below it.
pub(crate) fn place_table_paged(
    geometry: &PageGeometry,
    pad_top: f32,
    previous: Option<Previous>,
    measure: &Measure,
    bands: &[u32],
) -> Placement {
    let page_height = f32::from(geometry.content_height);
    let pitch = f32::from(geometry.pitch());
    let content_top = |page: u32| pad_top + pitch * page as f32 + f32::from(geometry.margin_top);
    let line_height = measure.line_height.max(1.);
    let header = measure.table.is_some_and(|table| table.header);
    let bands: &[u32] = if bands.is_empty() { &[1] } else { bands };
    let heights = row_heights(bands, line_height, header);
    // The header row drawn again at the top of each later sheet.
    let copy = if header && bands.len() > 1 && heights[0] <= page_height / 3. + EPSILON {
        heights[0]
    } else {
        0.
    };

    let (mut page, mut y) = match previous {
        None => (0, 0.),
        Some(previous) if previous.measure.page_break => (previous.end_page + 1, 0.),
        Some(previous) => (
            previous.end_page,
            previous.end + gap(previous.measure, measure),
        ),
    };
    if let Some(previous) = previous
        && y > 0.
    {
        // What has to fit under `y` for the table to start on this sheet.
        let needed = table_start(
            heights[0],
            heights.get(1).copied(),
            header,
            line_height,
            page_height,
            previous.measure.keep_with_next,
        );
        if y + needed > page_height + EPSILON {
            page += 1;
            y = 0.;
        }
    }

    let top = content_top(page) + y;
    let (first_page, first_y) = (page, y);
    // How many bands fit in `room` with their row's paddings and `rule`.
    let fit = |room: f32, rule: f32| -> u32 {
        ((room - 2. * TABLE_PAD_Y - rule + EPSILON) / line_height)
            .floor()
            .max(0.) as u32
    };
    let mut shifts: Vec<RowShift> = Vec::new();
    // Goes on on the next sheet with `band` (whose top is `band_y` from
    // the box's top, without a shift) as its first band, below the copy.
    let mut next_sheet = |page: &mut u32, band: u32, band_y: f32| {
        *page += 1;
        shifts.push(RowShift {
            first_row: band,
            shift: content_top(*page) + copy + TABLE_PAD_Y - (top + band_y),
            header: copy > 0.,
        });
    };
    // Where the next row's box starts: block-local without shifts, and in
    // the text area of the sheet `page`.
    let mut natural = 0.;
    let mut band = 0u32;
    for (row, (lines, height)) in bands.iter().zip(&heights).enumerate() {
        let lines = (*lines).max(1);
        let rule = if header && row == 0 {
            TABLE_HEADER_RULE
        } else {
            0.
        };
        if y + height <= page_height + EPSILON {
            y += height;
        } else if row > 0
            && *height <= page_height - copy + EPSILON
            && !(header && row == 1)
            && y > copy + EPSILON
        {
            // Whole, on the next sheet.
            next_sheet(&mut page, band, natural + TABLE_PAD_Y);
            y = copy + height;
        } else {
            // Taller than a sheet, the row after the header row, or the
            // first row where the table starts where it falls: between its
            // bands, filling each sheet.
            let mut piece_top = y;
            let mut take = fit(page_height - y, rule);
            let mut done = 0u32;
            if row == 0 {
                // Where the table starts, `table_lead` found room for its
                // first line (or the sheet is a fresh one and has no more
                // room for it anywhere): a table is never moved by a shift
                // of its first band.
                take = take.max(1);
            } else if take == 0 {
                next_sheet(&mut page, band, natural + TABLE_PAD_Y);
                piece_top = copy;
                take = fit(page_height - copy, rule).max(1);
            }
            loop {
                let here = take.min(lines - done);
                done += here;
                if done >= lines {
                    y = piece_top + 2. * TABLE_PAD_Y + here as f32 * line_height + rule;
                    break;
                }
                next_sheet(
                    &mut page,
                    band + done,
                    natural + TABLE_PAD_Y + done as f32 * line_height,
                );
                piece_top = copy;
                take = fit(page_height - copy, rule).max(1);
            }
        }
        natural += height;
        band += lines;
    }
    debug_assert!(
        shifts.iter().all(|shift| shift.first_row > 0),
        "a table's first band is on the sheet it starts on"
    );
    Placement {
        top,
        end: y,
        page: first_page,
        page_y: first_y,
        end_page: page,
        shifts: (!shifts.is_empty()).then(|| shifts.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(content_height: f32) -> PageGeometry {
        PageGeometry {
            sheet_width: px(600.),
            sheet_height: px(content_height + 144.),
            margin_top: px(72.),
            margin_bottom: px(72.),
            margin_left: px(72.),
            content_width: px(456.),
            content_height: px(content_height),
            gap: px(PAGE_GAP),
        }
    }

    fn paragraph(rows: u32) -> Measure {
        Measure {
            rows,
            line_height: 20.,
            space_after: 10.,
            ..Measure::default()
        }
    }

    /// A block to place: its measure and, for a table, the lines of each
    /// of its rows.
    type Item = (Measure, Option<Vec<u32>>);

    /// A table of rows of `bands` lines of 20, 10 below it as below a
    /// paragraph.
    fn table(header: bool, bands: &[u32]) -> Item {
        let metrics = super::super::style::BlockMetrics {
            font_size: px(16.),
            line_height: px(20.),
            text_left: px(0.),
            right_inset: px(0.),
            pad_top: px(0.),
            pad_bottom: px(0.),
            space_before: px(0.),
            space_after: px(10.),
            group: Group::None,
            group_gap: px(0.),
        };
        (
            super::super::table::measure(&metrics, header, bands),
            Some(bands.to_vec()),
        )
    }

    /// A block of one row `height` high with nothing below it: what puts
    /// the next block anywhere on a sheet.
    fn spacer(height: f32) -> Item {
        (
            Measure {
                rows: 1,
                line_height: height,
                ..Measure::default()
            },
            None,
        )
    }

    /// Places the blocks in order, as `DocumentLayout` does, and returns
    /// each one's placement with every row's (a table's every band's)
    /// (page, y of its top in the text area, y of its bottom).
    fn place_blocks(
        geometry: &PageGeometry,
        items: &[Item],
    ) -> Vec<(Placement, Vec<(usize, f32, f32)>)> {
        let pad_top = DESK_PADDING;
        let pitch = f32::from(geometry.pitch());
        let page_height = f32::from(geometry.content_height);
        let mut out: Vec<(Placement, Vec<(usize, f32, f32)>)> = Vec::new();
        for (ix, (measure, bands)) in items.iter().enumerate() {
            let previous = ix.checked_sub(1).map(|prev| Previous {
                measure: &items[prev].0,
                end: out[prev].0.end,
                end_page: out[prev].0.end_page,
            });
            let placement = match bands {
                Some(bands) => place_table_paged(geometry, pad_top, previous, measure, bands),
                None => place_paged(
                    geometry,
                    pad_top,
                    previous,
                    measure,
                    kept_height(
                        measure,
                        items[ix + 1..].iter().map(|item| &item.0),
                        page_height,
                    ),
                ),
            };
            // Where each row (band) is in the box, without the shifts.
            let natural: Vec<f32> = match bands {
                Some(bands) => {
                    let header = measure.table.is_some_and(|table| table.header);
                    let heights = row_heights(bands, measure.line_height, header);
                    let mut top = 0.;
                    let mut natural = Vec::new();
                    for (lines, height) in bands.iter().zip(&heights) {
                        natural
                            .extend((0..*lines).map(|line| top + TABLE_PAD_Y + line as f32 * 20.));
                        top += height;
                    }
                    natural
                }
                None => (0..measure.rows)
                    .map(|row| measure.pad_top + row as f32 * measure.line_height)
                    .collect(),
            };
            let rows = natural
                .iter()
                .enumerate()
                .map(|(row, natural)| {
                    let y = placement.top
                        + natural
                        + f32::from(row_shift(placement.shifts.as_deref(), row));
                    let page = ((y - pad_top) / pitch).floor() as usize;
                    let in_page =
                        y - pad_top - pitch * page as f32 - f32::from(geometry.margin_top);
                    (page, in_page, in_page + measure.line_height)
                })
                .collect();
            out.push((placement, rows));
        }
        out
    }

    /// Places `measures` in order and returns every row's (page, y in the
    /// text area, bottom).
    fn rows_of(geometry: &PageGeometry, measures: &[Measure]) -> Vec<Vec<(usize, f32, f32)>> {
        let items: Vec<Item> = measures.iter().map(|measure| (*measure, None)).collect();
        place_blocks(geometry, &items)
            .into_iter()
            .map(|(_, rows)| rows)
            .collect()
    }

    #[test]
    fn the_padding_under_a_block_stays_in_the_text_area() {
        // A code block: rows of 20 with 8 of padding above and below.
        let code = |rows| Measure {
            rows,
            pad_top: 8.,
            pad_bottom: 8.,
            ..paragraph(rows)
        };
        let geometry = geometry(200.);
        // Where the block's box ends on its last sheet: (sheet, y in the
        // text area).
        let end = |measures: &[Measure]| {
            let rows = rows_of(&geometry, measures);
            let last = rows.last().unwrap().last().unwrap();
            (last.0, last.2 + measures.last().unwrap().pad_bottom)
        };
        // 9 rows: 8 + 180 + 8 fit on the 200 of a sheet.
        assert_eq!(end(&[code(9)]), (0, 196.));
        // After two lines of text (50 with the gap) 7 rows fit, but their
        // padding would end at 206: the last two rows go to the next
        // sheet, where the panel ends inside the text area.
        let measures = [paragraph(2), code(7)];
        let rows = rows_of(&geometry, &measures);
        assert_eq!(rows[1].iter().filter(|row| row.0 == 0).count(), 5);
        assert_eq!(rows[1].iter().filter(|row| row.0 == 1).count(), 2);
        assert_eq!(end(&measures), (1, 48.));
        // A block that fills its last sheet to the row: 8 + 9 rows on the
        // first, 10 on the second would leave no room for the padding.
        let measures = [code(19)];
        let rows = rows_of(&geometry, &measures);
        let per_sheet: Vec<usize> = (0..3)
            .map(|sheet| rows[0].iter().filter(|row| row.0 == sheet).count())
            .collect();
        assert_eq!(per_sheet, [9, 8, 2]);
        assert_eq!(end(&measures), (2, 48.));
        // Whatever the mix, nothing ends below the text area.
        for first in 1..12 {
            for second in 1..25 {
                let measures = [paragraph(first), code(second), paragraph(3)];
                let rows = rows_of(&geometry, &measures);
                let last = rows[1].last().unwrap();
                assert!(
                    last.2 + 8. <= 200. + EPSILON,
                    "{first} rows, then code of {second}: the panel ends at {}",
                    last.2 + 8.
                );
                for (page, top, bottom) in rows.iter().flatten() {
                    assert!(
                        *top >= -EPSILON && *bottom <= 200. + EPSILON,
                        "{page} {top}"
                    );
                }
            }
        }
    }

    #[test]
    fn rows_never_cross_the_text_area() {
        let geometry = geometry(205.);
        let measures: Vec<Measure> = [3, 1, 7, 30, 2, 1, 1, 12, 5]
            .into_iter()
            .map(paragraph)
            .collect();
        let rows = rows_of(&geometry, &measures);
        let mut last = (0, -1.0_f32);
        for block in &rows {
            for (page, top, bottom) in block {
                assert!(*top >= -EPSILON, "row above the text area: {top}");
                assert!(
                    *bottom <= 205. + EPSILON,
                    "row below the text area: {bottom}"
                );
                assert!((*page, *top) > last, "rows go down the pages in order");
                last = (*page, *top);
            }
        }
        // 62 rows of 20px with 10px between blocks on 205px sheets: the
        // 30-row block alone spans four sheets.
        assert!(rows[3].first().unwrap().0 < rows[3].last().unwrap().0);
        assert_eq!(rows.last().unwrap().last().unwrap().0, 6);
    }

    #[test]
    fn page_break_heading_and_void_rules() {
        let geometry = geometry(200.);
        let page_break = Measure {
            page_break: true,
            keep_together: true,
            ..paragraph(1)
        };
        let heading = Measure {
            keep_with_next: true,
            keep_together: true,
            ..paragraph(2)
        };
        // A page break sends the next block to a new sheet.
        let rows = rows_of(&geometry, &[paragraph(2), page_break, paragraph(1)]);
        assert_eq!(rows[0][0].0, 0);
        assert_eq!(rows[1][0].0, 0);
        assert_eq!((rows[2][0].0, rows[2][0].1), (1, 0.));

        // 7 rows (140px) + gap: the two-row heading would fit (190px) but
        // the first row of the next block would not, so both move.
        let rows = rows_of(&geometry, &[paragraph(7), heading, paragraph(3)]);
        assert_eq!(rows[1][0].0, 1);
        assert_eq!(rows[1][0].1, 0.);
        assert_eq!(rows[2][0].0, 1);

        // Without the keep rule the heading would stay behind.
        let loose = Measure {
            keep_with_next: false,
            ..heading
        };
        let rows = rows_of(&geometry, &[paragraph(7), loose, paragraph(3)]);
        assert_eq!(rows[1][0].0, 0);
        assert_eq!(rows[2][0].0, 1);

        // A run of headings moves as one: the first would fit together
        // with the second (130 + 40 + 10 + 20 = 200), but the text after
        // the second would not.
        let rows = rows_of(&geometry, &[paragraph(6), heading, heading, paragraph(3)]);
        assert_eq!((rows[1][0].0, rows[1][0].1), (1, 0.));
        assert_eq!(rows[2][0].0, 1);
        assert_eq!(rows[3][0].0, 1);
        // With room for all of it nothing moves.
        let rows = rows_of(&geometry, &[paragraph(1), heading, heading, paragraph(3)]);
        assert!(rows.iter().all(|block| block[0].0 == 0));

        // A block that fills a sheet exactly leaves the next one on the
        // following sheet at its top, without the gap.
        let rows = rows_of(&geometry, &[paragraph(10), paragraph(1)]);
        assert_eq!(rows[0].last().unwrap().2, 200.);
        assert_eq!((rows[1][0].0, rows[1][0].1), (1, 0.));
    }

    #[test]
    fn no_row_is_left_alone() {
        let geometry = geometry(200.);
        let split = |before: u32, rows: u32| {
            let all = rows_of(&geometry, &[paragraph(before), paragraph(rows)]);
            let first_page = all[1][0].0;
            let on_first = all[1].iter().filter(|row| row.0 == first_page).count();
            (first_page, on_first, all[1].len() - on_first)
        };
        // Three rows fit under 130px, the block has five: 3 + 2.
        assert_eq!(split(6, 5), (0, 3, 2));
        // Four rows fit under 110px: the fifth would be alone on the next
        // sheet, so it takes the fourth along.
        assert_eq!(split(5, 5), (0, 3, 2));
        // All five fit under 90px.
        assert_eq!(split(4, 5), (0, 5, 0));
        // One row fits: a long block starts on the next sheet instead.
        assert_eq!(split(8, 6), (1, 6, 0));
        // Two rows fit: enough to start a long block.
        assert_eq!(split(7, 6), (0, 2, 4));
        // A block of three rows is never split.
        assert_eq!(split(7, 3), (1, 3, 0));
        assert_eq!(split(6, 3), (0, 3, 0));
        // A block longer than a sheet: full sheets, and the last row is
        // not alone (10 + 10 + 1 becomes 10 + 9 + 2).
        let all = rows_of(&geometry, &[paragraph(21)]);
        let per_sheet = |sheet: usize| all[0].iter().filter(|row| row.0 == sheet).count();
        assert_eq!((per_sheet(0), per_sheet(1), per_sheet(2)), (10, 9, 2));
    }

    #[test]
    fn a_table_starts_with_its_first_line_on_the_sheet_it_starts_on() {
        // Wherever on a sheet a table comes (the block before it ends
        // anywhere, in steps of a quarter point), no shift moves its first
        // band, which is on the sheet its box starts on, and every band
        // stands inside the text area of its sheet with its row's paddings
        // (and the header's rule).
        let geometry = geometry(200.);
        let shapes = [
            ("a header taller than a sheet", table(true, &[12, 1, 1, 1])),
            (
                "nothing but a header taller than a sheet",
                table(true, &[12]),
            ),
            (
                "a header that fits a sheet without a line of the next row",
                table(true, &[9, 2, 1]),
            ),
            ("a header and a short row", table(true, &[1, 3, 1, 1])),
            (
                "a header and a row taller than a sheet",
                table(true, &[1, 12, 1]),
            ),
            ("a first row taller than a sheet", table(false, &[12, 1, 1])),
            ("a first row that fits a sheet", table(false, &[4, 1])),
        ];
        for (name, shape) in &shapes {
            let measure = shape.0.table.expect("a table");
            let header_lines = if measure.header {
                shape.1.as_ref().expect("bands")[0] as usize
            } else {
                0
            };
            for step in 1..800 {
                let before = step as f32 * 0.25;
                let placed = place_blocks(&geometry, &[spacer(before), shape.clone()]);
                let (placement, bands) = &placed[1];
                let shifts = placement.shifts.as_deref().unwrap_or_default();
                assert!(
                    shifts.iter().all(|shift| shift.first_row > 0),
                    "{name} after {before}: a shift of its first band, {shifts:?}"
                );
                assert_eq!(
                    bands[0].0, placement.page as usize,
                    "{name} after {before}: its first line is not on the sheet it starts on"
                );
                // It goes to the next sheet exactly where it cannot start
                // under the block before it.
                let lead = table_lead(&measure, 20., 200., false);
                assert_eq!(
                    placement.page > 0,
                    before + lead > 200. + EPSILON,
                    "{name} after {before}"
                );
                let mut last = (0, f32::MIN);
                for (band, (page, top, bottom)) in bands.iter().enumerate() {
                    let below = if band < header_lines {
                        TABLE_PAD_Y + TABLE_HEADER_RULE
                    } else {
                        TABLE_PAD_Y
                    };
                    assert!(
                        *top >= TABLE_PAD_Y - EPSILON,
                        "{name} after {before}: band {band} starts above the text area of sheet {page}"
                    );
                    assert!(
                        bottom + below <= 200. + EPSILON,
                        "{name} after {before}: band {band} crosses the foot of sheet {page}"
                    );
                    assert!(
                        (*page, *top) > last,
                        "{name} after {before}: band {band} is not below the one before it"
                    );
                    last = (*page, *top);
                }
            }
        }
    }

    #[test]
    fn a_heading_keeps_with_what_the_table_below_it_needs_to_start() {
        // A heading of one line, then a table: wherever the heading falls,
        // the table starts on the heading's sheet, never leaving it alone
        // at the foot of the sheet before.
        let geometry = geometry(200.);
        let heading = Measure {
            keep_with_next: true,
            keep_together: true,
            ..paragraph(1)
        };
        let shapes = [
            // The header and the row after it fit on a sheet with the
            // heading, and go together, the row whole.
            ("a header and a short row", table(true, &[1, 3, 1, 1]), true),
            // They do not: the heading keeps with the header and the first
            // line of the row after it.
            (
                "a header and a row nearly a sheet tall",
                table(true, &[1, 7, 1]),
                false,
            ),
            ("a header taller than a sheet", table(true, &[12, 1]), false),
            ("a first row of three lines", table(false, &[3, 1]), true),
            (
                "a first row taller than a sheet",
                table(false, &[12, 1]),
                false,
            ),
        ];
        for (name, shape, whole) in &shapes {
            let bands = shape.1.as_ref().expect("bands");
            let header = shape.0.table.expect("a table").header;
            // The bands kept whole with the heading: the first row's, and
            // with a header row the next row's too.
            let kept = bands[0] + if header { bands[1] } else { 0 };
            for step in 1..800 {
                let before = step as f32 * 0.25;
                let placed =
                    place_blocks(&geometry, &[spacer(before), (heading, None), shape.clone()]);
                let heading_page = placed[1].1[0].0;
                let table = &placed[2].1;
                assert_eq!(
                    heading_page, table[0].0,
                    "{name} after {before}: the heading is left alone at the foot of sheet {heading_page}"
                );
                if *whole {
                    for (band, (page, _, _)) in table.iter().enumerate().take(kept as usize) {
                        assert_eq!(*page, heading_page, "{name} after {before}: band {band}");
                    }
                }
            }
        }
    }

    #[test]
    fn flow_stacks_boxes_with_group_gaps() {
        let item = Measure {
            group: Group::List,
            group_gap: 4.,
            ..paragraph(1)
        };
        let first = place_flow(None, &item, 48.);
        assert_eq!((first.top, first.end), (48., 68.));
        let previous = Previous {
            measure: &item,
            end: first.end,
            end_page: 0,
        };
        assert_eq!(place_flow(Some(previous), &item, 48.).top, 72.);
        assert_eq!(place_flow(Some(previous), &paragraph(1), 48.).top, 78.);
    }

    #[test]
    fn geometry_is_the_page_setup_and_nothing_else() {
        // A4 with one-inch margins, in points.
        let setup = PageSetup::default();
        let (page_width, page_height) = setup.page_size();
        let geometry = PageGeometry::new(&setup);
        assert_eq!(geometry.sheet_width, px(page_width));
        assert_eq!(geometry.sheet_height, px(page_height));
        assert_eq!(geometry.margin_left, px(setup.margins.left));
        assert_eq!(geometry.sheet_x(), px(-setup.margins.left));
        assert_eq!(
            geometry.content_width,
            px(page_width - setup.margins.left - setup.margins.right)
        );
        assert_eq!(
            geometry.content_height,
            px(page_height - setup.margins.top - setup.margins.bottom)
        );
    }
}
