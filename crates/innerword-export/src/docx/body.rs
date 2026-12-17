//! `word/document.xml`: paragraphs, runs, hyperlinks, comment anchors and
//! section properties.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use innerword_core::{
    Alignment, Block, BlockKind, Document, Image, ImageId, InlineAttrs, Margins, Orientation,
    Table, Typography,
};

use super::lang::Lang;
use super::numbering::{Allocator, Instance, Slot};
use super::styles::{
    BULLET_NUM_ID, CHECKED_COLOR, CODE_FILL, FAINT_COLOR, FIRST_DECIMAL_NUM_ID, MUTED_COLOR,
    RULE_COLOR, code_spacing, heading_spacing,
};
use super::xml::{DECLARATION, attr, text, uri};
use super::{Comment, DocxOptions, FIRST_REL, FOOTER_REL, Metrics, R_NS, W_NS, WP_NS, page_twips};
use crate::common::{
    first_comment_ranges, ordinals, part_needs_title, table_cells, thread_entries,
};
use crate::{ExportPart, ExportSource, ImageFileFormat};

/// A relationship of the document body that the text asks for: a
/// hyperlink's target or a picture. Both kinds take their ids from one
/// counter: the id of `rels[i]` is `rId{FIRST_REL + i}`.
pub(crate) enum Rel {
    /// A hyperlink to this address.
    Link(String),
    /// The picture `media[part]`.
    Image {
        /// Index into [`Body::media`].
        part: usize,
    },
}

/// One picture of the package: a part under `word/media`.
pub(crate) struct Media<'a> {
    /// The file name inside `word/media`: `image1.png`.
    pub name: String,
    pub format: ImageFileFormat,
    /// The file, as it is stored.
    pub bytes: Cow<'a, [u8]>,
}

/// Everything the package needs from the body.
pub(crate) struct Body<'a> {
    /// `word/document.xml`.
    pub document: String,
    /// The hyperlinks and pictures the text refers to; the relationship id
    /// of `rels[i]` is `rId{FIRST_REL + i}`.
    pub rels: Vec<Rel>,
    /// The pictures, one for each image however often it is used.
    pub media: Vec<Media<'a>>,
    /// The numbering instances of the numbered lists; `numbered[i]` has
    /// the id `FIRST_DECIMAL_NUM_ID + i`.
    pub numbered: Vec<Instance>,
    /// The comments, in id order.
    pub comments: Vec<Comment>,
}

/// One paragraph: its properties and its content (runs) as XML.
#[derive(Default)]
struct Para {
    style: Option<&'static str>,
    /// `(numId, ilvl)`.
    numbering: Option<(u32, u8)>,
    /// A bottom border: the divider.
    rule: bool,
    /// Tab stops: `(alignment, position in twips)`.
    tabs: Vec<(&'static str, i32)>,
    bidi: bool,
    /// Space before and after the paragraph in twips, where they differ
    /// from the style's.
    space_before: Option<i32>,
    space_after: Option<i32>,
    /// An exact line height in twips.
    line_exact: Option<i32>,
    /// A line height as a multiple of the font's own (`w:line` with the
    /// rule "auto"), where it differs from the style's.
    line_auto: Option<i32>,
    /// Left indent and hanging indent in twips.
    indent: Option<(i32, i32)>,
    align: Option<&'static str>,
    /// Size of the paragraph mark in half-points, for blocks with their
    /// own text size.
    mark_size: Option<u32>,
    /// Font of the paragraph mark, where it differs from the style's.
    mark_font: Option<String>,
    /// Starts on a new page.
    page_break: bool,
    /// Section properties, on the last paragraph of a section.
    section: Option<String>,
    content: String,
    /// A body element that is not a paragraph (a table), written as it is.
    /// Nothing else of the paragraph is used.
    raw: Option<String>,
}

impl Para {
    fn xml(&self) -> String {
        if let Some(raw) = &self.raw {
            return raw.clone();
        }
        // Children in schema order: pStyle, pageBreakBefore, numPr, pBdr,
        // tabs, bidi, spacing, ind, jc, rPr, sectPr.
        let mut p = String::new();
        if let Some(style) = self.style {
            p.push_str(&format!("<w:pStyle w:val=\"{style}\"/>"));
        }
        if self.page_break {
            p.push_str("<w:pageBreakBefore/>");
        }
        if let Some((num, level)) = self.numbering {
            p.push_str(&format!(
                "<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{num}\"/></w:numPr>"
            ));
        }
        if self.rule {
            p.push_str(&format!(
                "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"0\" w:color=\"{RULE_COLOR}\"/></w:pBdr>"
            ));
        }
        if !self.tabs.is_empty() {
            p.push_str("<w:tabs>");
            for (align, pos) in &self.tabs {
                p.push_str(&format!("<w:tab w:val=\"{align}\" w:pos=\"{pos}\"/>"));
            }
            p.push_str("</w:tabs>");
        }
        if self.bidi {
            p.push_str("<w:bidi/>");
        }
        if self.space_before.is_some()
            || self.space_after.is_some()
            || self.line_exact.is_some()
            || self.line_auto.is_some()
        {
            p.push_str("<w:spacing");
            if let Some(before) = self.space_before {
                p.push_str(&format!(" w:before=\"{before}\""));
            }
            if let Some(after) = self.space_after {
                p.push_str(&format!(" w:after=\"{after}\""));
            }
            if let Some(line) = self.line_exact {
                p.push_str(&format!(" w:line=\"{line}\" w:lineRule=\"exact\""));
            } else if let Some(line) = self.line_auto {
                p.push_str(&format!(" w:line=\"{line}\" w:lineRule=\"auto\""));
            }
            p.push_str("/>");
        }
        if let Some((left, hanging)) = self.indent {
            if hanging > 0 {
                p.push_str(&format!(
                    "<w:ind w:left=\"{left}\" w:hanging=\"{hanging}\"/>"
                ));
            } else {
                p.push_str(&format!("<w:ind w:left=\"{left}\"/>"));
            }
        }
        if let Some(align) = self.align {
            p.push_str(&format!("<w:jc w:val=\"{align}\"/>"));
        }
        if self.mark_size.is_some() || self.mark_font.is_some() {
            // The paragraph mark carries what the list marker is set in.
            let mark = RunProps {
                font: self.mark_font.clone(),
                size: self.mark_size,
                ..RunProps::default()
            };
            p.push_str(&mark.xml());
        }
        if let Some(section) = &self.section {
            p.push_str(section);
        }
        let mut out = String::from("<w:p>");
        if !p.is_empty() {
            out.push_str(&format!("<w:pPr>{p}</w:pPr>"));
        }
        out.push_str(&self.content);
        out.push_str("</w:p>");
        out
    }
}

/// Character formatting of one run.
#[derive(Clone, Default, PartialEq)]
struct RunProps {
    style: Option<&'static str>,
    font: Option<String>,
    bold: bool,
    italic: bool,
    strike: bool,
    no_proof: bool,
    color: Option<String>,
    /// Half-points.
    size: Option<u32>,
    underline: bool,
    /// Background fill, `RRGGBB`.
    shade: Option<String>,
    rtl: bool,
    /// The proofing language, where the styles do not carry it.
    lang: Option<Lang>,
}

impl RunProps {
    fn xml(&self) -> String {
        // Children in schema order.
        let mut p = String::new();
        if let Some(style) = self.style {
            p.push_str(&format!("<w:rStyle w:val=\"{style}\"/>"));
        }
        if let Some(font) = &self.font {
            let f = attr(font);
            p.push_str(&format!(
                "<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\"/>"
            ));
        }
        if self.bold {
            p.push_str("<w:b/><w:bCs/>");
        }
        if self.italic {
            p.push_str("<w:i/><w:iCs/>");
        }
        if self.strike {
            p.push_str("<w:strike/>");
        }
        if self.no_proof {
            p.push_str("<w:noProof/>");
        }
        if let Some(color) = &self.color {
            p.push_str(&format!("<w:color w:val=\"{color}\"/>"));
        }
        if let Some(size) = self.size {
            p.push_str(&format!(
                "<w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>"
            ));
        }
        if self.underline {
            p.push_str("<w:u w:val=\"single\"/>");
        }
        if let Some(fill) = &self.shade {
            p.push_str(&format!(
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>"
            ));
        }
        if self.rtl {
            p.push_str("<w:rtl/>");
        }
        if let Some(lang) = &self.lang {
            p.push_str(&lang.xml());
        }
        if p.is_empty() {
            String::new()
        } else {
            format!("<w:rPr>{p}</w:rPr>")
        }
    }
}

/// Whether the character belongs to a right-to-left script (Hebrew, Arabic,
/// Syriac, Thaana, N'Ko and the related presentation forms).
fn is_rtl(c: char) -> bool {
    matches!(u32::from(c), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

/// Whether the first strong character of `s` is right-to-left.
fn starts_rtl(s: &str) -> bool {
    s.chars().find(|c| c.is_alphabetic()).is_some_and(is_rtl)
}

/// Splits `s` into runs of one direction. Characters without a direction
/// (spaces, digits, punctuation) stay with the run before them.
fn direction_runs(s: &str) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut current: Option<bool> = None;
    for (i, c) in s.char_indices() {
        if !c.is_alphabetic() {
            continue;
        }
        let rtl = is_rtl(c);
        match current {
            Some(dir) if dir != rtl => {
                out.push((&s[start..i], dir));
                start = i;
                current = Some(rtl);
            }
            None => current = Some(rtl),
            _ => {}
        }
    }
    if start < s.len() {
        out.push((&s[start..], current.unwrap_or(false)));
    }
    out
}

/// Runs for `s` with the given formatting: line breaks become `<w:br/>`,
/// tabs `<w:tab/>`, and right-to-left stretches get their own runs.
fn text_runs(s: &str, props: &RunProps) -> String {
    let mut out = String::new();
    for (piece, rtl) in direction_runs(s) {
        let mut props = props.clone();
        props.rtl = rtl;
        out.push_str("<w:r>");
        out.push_str(&props.xml());
        let mut buf = String::new();
        let flush = |buf: &mut String, out: &mut String| {
            if !buf.is_empty() {
                out.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", text(buf)));
                buf.clear();
            }
        };
        for c in piece.chars() {
            match c {
                '\n' => {
                    flush(&mut buf, &mut out);
                    out.push_str("<w:br/>");
                }
                '\t' => {
                    flush(&mut buf, &mut out);
                    out.push_str("<w:tab/>");
                }
                c => buf.push(c),
            }
        }
        flush(&mut buf, &mut out);
        out.push_str("</w:r>");
    }
    out
}

/// A zero-width piece of XML at a byte offset of a block (a comment range
/// start or end).
struct Marker {
    offset: usize,
    /// Ends sort before starts at the same offset.
    end: bool,
    xml: String,
}

/// How many bytes of pictures one package holds at most. The archive has
/// no ZIP64 records: its offsets are 32 bits, so nothing can stand beyond
/// 4 GB, and a package that tried would be one no reader opens. This
/// leaves room for the text. A picture that would pass it is written as a
/// missing one (its description), so that the file is whole. (The library
/// stores a picture of 16 MB at most: this is more than 200 of the largest
/// in one export.)
pub(crate) const MAX_MEDIA_BYTES: u64 = 3_500_000_000;

/// English Metric Units, the unit of a drawing's size, per point.
const EMU_PER_POINT: f64 = 12_700.0;

const DRAWING_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PICTURE_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

/// The size an image is drawn at on a page whose text area is `column`
/// points wide and `text_height` points high, in EMU: its share of the
/// column wide, as high as its pixels say, and both smaller where it would
/// be higher than the text area (a width stored before the paper or the
/// margins changed). This is the size the page view draws it at.
fn image_extent(image: &Image, column: f32, text_height: f32) -> (i64, i64) {
    let aspect = f64::from(image.pixels.1.max(1)) / f64::from(image.pixels.0.max(1));
    let mut width = f64::from(image.width.thousandths()) / 1000.0 * f64::from(column.max(1.0));
    let mut height = width * aspect;
    let cap = f64::from(text_height.floor().max(1.0));
    if height > cap {
        height = cap;
        width = height / aspect;
    }
    let emu = |points: f64| ((points * EMU_PER_POINT).round() as i64).max(1);
    (emu(width), emu(height))
}

/// A run that holds a picture, in line with the text: the drawing Word
/// itself writes for "In Line with Text". `id` is unique among the
/// drawings of the document.
fn drawing_run(rel: &str, id: u32, file: &str, description: &str, (cx, cy): (i64, i64)) -> String {
    let descr = attr(description);
    let file = attr(file);
    format!(
        "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Picture {id}\" descr=\"{descr}\"/>\
         <wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a=\"{DRAWING_NS}\" noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
         <a:graphic xmlns:a=\"{DRAWING_NS}\"><a:graphicData uri=\"{PICTURE_NS}\">\
         <pic:pic xmlns:pic=\"{PICTURE_NS}\">\
         <pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"{file}\" descr=\"{descr}\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"{rel}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr>\
         </pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
    )
}

/// The tint of a table's header row: the theme's `table_header` on Paper
/// (`innerword-ui`, `theme/palette.rs`), as the border is its
/// `border_strong` (`RULE_COLOR`).
const TABLE_HEADER_FILL: &str = "F2EEE7";

/// What a table cell keeps clear of the grid, in twips: 6 points at the
/// sides and 4 above and below, as the editor draws it.
const CELL_MARGIN_SIDE: i32 = 120;
const CELL_MARGIN_END: i32 = 80;

/// The width of each column in twips, from the widths in thousandths of the
/// table's width: they add up to `total`, the remainder going to the last
/// column.
fn column_twips(widths: &[u16], total: i32) -> Vec<i32> {
    let sum: i32 = widths.iter().map(|w| i32::from(*w)).sum::<i32>().max(1);
    let mut out = Vec::with_capacity(widths.len());
    let mut done = 0i32;
    let mut taken = 0i32;
    for (i, w) in widths.iter().enumerate() {
        let column = if i + 1 == widths.len() {
            total - done
        } else {
            taken += i32::from(*w);
            let edge = (i64::from(total) * i64::from(taken) / i64::from(sum)) as i32;
            edge - done
        };
        done += column;
        out.push(column.max(1));
    }
    out
}

struct Builder<'a, 's> {
    /// Where the bytes of the images are.
    source: &'a ExportSource<'s>,
    options: &'a DocxOptions,
    metrics: &'a Metrics,
    /// The typography the styles are written from: the first document's.
    typography: Typography,
    /// The typography of the document being written, when it is not the
    /// one the styles carry: its paragraphs and runs then say so
    /// themselves, so that every document of a collection keeps its own
    /// text size, font, line height and spacing.
    local: Option<Typography>,
    /// The proofing language the styles are written with: the one every
    /// document of the export names, if they all name the same.
    language: Option<Lang>,
    /// The proofing language of the document being written, when the
    /// styles do not carry it: its runs then say so themselves.
    local_language: Option<Lang>,
    rels: Vec<Rel>,
    link_ids: HashMap<String, usize>,
    media: Vec<Media<'s>>,
    /// How many bytes of pictures the package may still take.
    media_room: u64,
    /// The relationship of every image met so far, by index into `rels`;
    /// `None` for one whose bytes the source does not have (or that the
    /// package has no room for).
    image_rels: HashMap<ImageId, Option<usize>>,
    /// How many drawings have been written: the id of the next is one more.
    drawings: u32,
    numbering: Allocator,
    comments: Vec<Comment>,
}

impl Builder<'_, '_> {
    fn link_rel(&mut self, url: &str) -> String {
        let target = uri(url);
        let index = match self.link_ids.get(&target) {
            Some(i) => *i,
            None => {
                self.rels.push(Rel::Link(target.clone()));
                self.link_ids.insert(target, self.rels.len() - 1);
                self.rels.len() - 1
            }
        };
        format!("rId{}", FIRST_REL + index)
    }

    /// The relationship id and the file name of the picture of `id`, which
    /// becomes a part of the package the first time it is asked for.
    /// `None` when the source does not have its bytes.
    fn image_rel(&mut self, id: ImageId) -> Option<(String, String)> {
        let index = match self.image_rels.get(&id) {
            Some(known) => *known,
            None => {
                let room = self.media_room;
                let fits = |data: &crate::ImageData<'_>| data.bytes.len() as u64 <= room;
                let index = self.source.image(id).filter(fits).map(|data| {
                    self.media_room -= data.bytes.len() as u64;
                    self.media.push(Media {
                        name: format!("image{}.{}", self.media.len() + 1, data.format.extension()),
                        format: data.format,
                        bytes: data.bytes,
                    });
                    self.rels.push(Rel::Image {
                        part: self.media.len() - 1,
                    });
                    self.rels.len() - 1
                });
                self.image_rels.insert(id, index);
                index
            }
        }?;
        let Rel::Image { part } = &self.rels[index] else {
            return None;
        };
        Some((
            format!("rId{}", FIRST_REL + index),
            self.media[*part].name.clone(),
        ))
    }

    /// The paragraph of an image: the picture in line, at the size it has
    /// on the page, or its description where the picture is missing.
    fn image_para(
        &mut self,
        image: &Image,
        alignment: Alignment,
        markers: &[Marker],
        (column, text_height): (f32, f32),
    ) -> Para {
        // The paragraph is a body paragraph in everything but its content.
        let stand_in = Block::paragraph("");
        let size = self.size(&stand_in);
        let mut para = Para {
            align: match alignment {
                Alignment::Center => Some("center"),
                Alignment::Right => Some("right"),
                Alignment::Left | Alignment::Justify => None,
            },
            ..self.para(stand_in.kind(), size)
        };
        // A comment range that begins on the image begins before it.
        for m in markers.iter().filter(|m| !m.end) {
            para.content.push_str(&m.xml);
        }
        match self.image_rel(image.id) {
            Some((rel, file)) => {
                self.drawings += 1;
                // A line is as high as the picture in it. Under a line
                // height that is a multiple (the style's), a reader would
                // add that multiple of the picture's height above it.
                para.line_auto = Some(240);
                para.content.push_str(&drawing_run(
                    &rel,
                    self.drawings,
                    &file,
                    &image.description,
                    image_extent(image, column, text_height),
                ));
            }
            None => {
                // The picture is not there: what it shows is said in its
                // place, in the colour of things that are not the text.
                let props = RunProps {
                    color: Some(MUTED_COLOR.to_string()),
                    ..self.run_props(&InlineAttrs::default(), size, &stand_in)
                };
                para.bidi = starts_rtl(&image.description);
                if para.bidi && alignment == Alignment::Right {
                    para.align = Some("left");
                }
                para.content
                    .push_str(&text_runs(&image.description, &props));
            }
        }
        for m in markers.iter().filter(|m| m.end) {
            para.content.push_str(&m.xml);
        }
        para
    }

    /// A table as a `w:tbl`: the grid, the borders, one `w:tr` a row (kept
    /// whole on a page when it fits) and one `w:tc` a cell, with one
    /// paragraph in the column's alignment. The first row of a table with a
    /// header is the header: tinted, with a double rule under it, and Word
    /// repeats it at the top of every page the table runs onto.
    fn table_xml(
        &mut self,
        block: &Block,
        table: &Table,
        markers: &[Marker],
        width: f32,
        page_break: bool,
    ) -> String {
        let size = self.size(block);
        let total = page_twips(width).max(table.columns() as i32);
        let columns = column_twips(&table.widths(), total);
        let border = |side: &str, value: &str, sz: u32| {
            format!(
                "<w:{side} w:val=\"{value}\" w:sz=\"{sz}\" w:space=\"0\" w:color=\"{RULE_COLOR}\"/>"
            )
        };
        let mut xml = String::from("<w:tbl><w:tblPr>");
        xml.push_str(&format!("<w:tblW w:w=\"{total}\" w:type=\"dxa\"/>"));
        xml.push_str("<w:tblBorders>");
        for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
            xml.push_str(&border(side, "single", 4));
        }
        xml.push_str("</w:tblBorders><w:tblLayout w:type=\"fixed\"/>");
        xml.push_str(&format!(
            "<w:tblCellMar><w:top w:w=\"{CELL_MARGIN_END}\" w:type=\"dxa\"/>\
             <w:left w:w=\"{CELL_MARGIN_SIDE}\" w:type=\"dxa\"/>\
             <w:bottom w:w=\"{CELL_MARGIN_END}\" w:type=\"dxa\"/>\
             <w:right w:w=\"{CELL_MARGIN_SIDE}\" w:type=\"dxa\"/></w:tblCellMar>"
        ));
        xml.push_str("</w:tblPr><w:tblGrid>");
        for width in &columns {
            xml.push_str(&format!("<w:gridCol w:w=\"{width}\"/>"));
        }
        xml.push_str("</w:tblGrid>");
        let header = table.header();
        for (cell, range, content) in table_cells(block) {
            if cell.column == 0 {
                if cell.row > 0 {
                    xml.push_str("</w:tr>");
                }
                xml.push_str(if header && cell.row == 0 {
                    "<w:tr><w:trPr><w:cantSplit/><w:tblHeader/></w:trPr>"
                } else {
                    "<w:tr><w:trPr><w:cantSplit/></w:trPr>"
                });
            }
            let mut pr = format!(
                "<w:tcW w:w=\"{}\" w:type=\"dxa\"/>",
                columns.get(cell.column).copied().unwrap_or(1)
            );
            // The rule under the header is two hairlines; the row below
            // says the same so that no reader takes the thinner one.
            if header && cell.row <= 1 {
                let side = if cell.row == 0 { "bottom" } else { "top" };
                pr.push_str(&format!(
                    "<w:tcBorders>{}</w:tcBorders>",
                    border(side, "double", 4)
                ));
            }
            if header && cell.row == 0 {
                pr.push_str(&format!(
                    "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{TABLE_HEADER_FILL}\"/>"
                ));
            }
            // The comment marks that fall in this cell, counted from its
            // start.
            let inside: Vec<Marker> = markers
                .iter()
                .filter(|m| range.start <= m.offset && m.offset <= range.end)
                .map(|m| Marker {
                    offset: m.offset - range.start,
                    end: m.end,
                    xml: m.xml.clone(),
                })
                .collect();
            let bidi = starts_rtl(content.text());
            let mut para = Para {
                bidi,
                page_break: page_break && cell.row == 0 && cell.column == 0,
                align: match (table.align(cell.column), bidi) {
                    (Alignment::Center, _) => Some("center"),
                    (Alignment::Right, false) => Some("right"),
                    (Alignment::Right, true) => Some("left"),
                    _ => None,
                },
                ..self.para(&BlockKind::Paragraph, size)
            };
            // The padding of the cell is the table's; the paragraph adds
            // none.
            para.space_before = Some(0);
            para.space_after = Some(0);
            para.content = self.runs(&content, &inside, size);
            xml.push_str(&format!("<w:tc><w:tcPr>{pr}</w:tcPr>{}</w:tc>", para.xml()));
        }
        xml.push_str("</w:tr></w:tbl>");
        xml
    }

    /// Registers the comments of `doc` and returns the range markers per
    /// block.
    fn comment_markers(&mut self, doc: &Document) -> BTreeMap<usize, Vec<Marker>> {
        let mut markers: BTreeMap<usize, Vec<Marker>> = BTreeMap::new();
        if !self.options.comments {
            return markers;
        }
        for (id, range) in first_comment_ranges(doc) {
            let Some(thread) = doc.comment(id) else {
                continue;
            };
            let root = self.comments.len() as u32;
            let mut starts = String::new();
            let mut ends = String::new();
            for (i, (author, body)) in thread_entries(thread).into_iter().enumerate() {
                let cid = root + i as u32;
                let date = if i == 0 {
                    thread.created_at
                } else {
                    thread.replies[i - 1].created_at
                };
                self.comments.push(Comment {
                    id: cid,
                    author: if author.is_empty() {
                        "Author".to_string()
                    } else {
                        author.to_string()
                    },
                    date,
                    body: body.to_string(),
                    parent: (i > 0).then_some(root),
                    resolved: thread.resolved,
                });
                starts.push_str(&format!("<w:commentRangeStart w:id=\"{cid}\"/>"));
                ends.push_str(&format!(
                    "<w:commentRangeEnd w:id=\"{cid}\"/><w:r><w:rPr><w:rStyle w:val=\"CommentReference\"/></w:rPr>\
                     <w:commentReference w:id=\"{cid}\"/></w:r>"
                ));
            }
            markers.entry(range.start.block).or_default().push(Marker {
                offset: range.start.offset,
                end: false,
                xml: starts,
            });
            markers.entry(range.end.block).or_default().push(Marker {
                offset: range.end.offset,
                end: true,
                xml: ends,
            });
        }
        for list in markers.values_mut() {
            list.sort_by_key(|m| (m.offset, !m.end));
        }
        markers
    }

    /// The formatting of a run with `attrs` in a block whose text size
    /// override is `size`.
    fn run_props(&self, attrs: &InlineAttrs, size: Option<u32>, block: &Block) -> RunProps {
        if block.kind().is_code() {
            // The Code style carries the formatting.
            return RunProps {
                size,
                ..RunProps::default()
            };
        }
        let local_font = self
            .local
            .as_ref()
            .filter(|t| t.body_font != self.typography.body_font)
            .map(|t| t.body_font.clone());
        let mut p = RunProps {
            bold: attrs.bold,
            italic: attrs.italic,
            strike: attrs.strikethrough,
            underline: attrs.underline,
            color: attrs
                .color
                .map(|c| c.to_hex().trim_start_matches('#').to_uppercase()),
            font: attrs
                .font
                .as_deref()
                .map(str::trim)
                .filter(|f| !super::xml::attr(f).trim().is_empty())
                .map(str::to_string)
                .or(local_font),
            shade: attrs.highlight.map(|h| {
                h.reference_rgb()
                    .to_hex()
                    .trim_start_matches('#')
                    .to_uppercase()
            }),
            size,
            lang: self.local_language.clone(),
            ..RunProps::default()
        };
        if attrs.code {
            p.font = Some(self.metrics.code_font.clone());
            p.no_proof = true;
            p.lang = None;
            if p.shade.is_none() {
                p.shade = Some(CODE_FILL.to_string());
            }
        }
        if matches!(block.kind(), BlockKind::TodoItem { checked: true }) {
            // A finished to-do is struck through and faint, as in the
            // editor, whatever colour its text has.
            p.strike = true;
            p.color = Some(FAINT_COLOR.to_string());
        }
        p
    }

    /// The runs of a block, with hyperlinks and comment markers.
    fn runs(&mut self, block: &Block, markers: &[Marker], size: Option<u32>) -> String {
        let code_block = block.kind().is_code();
        let mut out = String::new();
        let mut open_link: Option<String> = None;
        let mut next_marker = 0;
        for (range, span_text, attrs) in block.text_spans() {
            // Cut the span where markers fall inside it.
            let mut cuts = vec![range.start];
            cuts.extend(
                markers
                    .iter()
                    .map(|m| m.offset)
                    .filter(|o| *o > range.start && *o < range.end),
            );
            cuts.push(range.end);
            cuts.dedup();
            let link = if code_block {
                None
            } else {
                attrs
                    .link
                    .as_deref()
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
            };
            for w in cuts.windows(2) {
                let has_marker = markers.get(next_marker).is_some_and(|m| m.offset <= w[0]);
                // A hyperlink element ends where the target changes; markers
                // between two links go between the elements.
                if open_link.as_deref() != link {
                    if open_link.take().is_some() {
                        out.push_str("</w:hyperlink>");
                    }
                    while let Some(m) = markers.get(next_marker).filter(|m| m.offset <= w[0]) {
                        out.push_str(&m.xml);
                        next_marker += 1;
                    }
                    if let Some(url) = link {
                        out.push_str(&format!(
                            "<w:hyperlink r:id=\"{}\" w:history=\"1\">",
                            self.link_rel(url)
                        ));
                        open_link = Some(url.to_string());
                    }
                } else if has_marker {
                    while let Some(m) = markers.get(next_marker).filter(|m| m.offset <= w[0]) {
                        out.push_str(&m.xml);
                        next_marker += 1;
                    }
                }
                let mut props = self.run_props(attrs, size, block);
                if link.is_some() {
                    props.style = Some("Hyperlink");
                }
                let piece = &span_text[w[0] - range.start..w[1] - range.start];
                out.push_str(&text_runs(piece, &props));
            }
        }
        if open_link.is_some() {
            out.push_str("</w:hyperlink>");
        }
        for m in &markers[next_marker..] {
            out.push_str(&m.xml);
        }
        out
    }

    /// A paragraph with what a document with its own typography adds to
    /// the style of a block of `kind`: the size and font of the paragraph
    /// mark, the line height and the space around the paragraph. Nothing
    /// for a document that has the typography of the styles.
    fn para(&self, kind: &BlockKind, text_size: Option<u32>) -> Para {
        let mut para = Para {
            mark_size: text_size,
            ..Para::default()
        };
        let Some(t) = &self.local else {
            return para;
        };
        let m = self.metrics;
        para.mark_size = text_size.or(Some(m.half_points(t.size_for(kind))));
        if t.body_font != self.typography.body_font && !kind.is_code() {
            para.mark_font = Some(t.body_font.clone());
        }
        let body_line = m.line(&t.body_font, t.base_size, t.line_height);
        match kind {
            BlockKind::Heading { level } => {
                let (before, after) = heading_spacing(t, m, (*level).clamp(1, 6));
                para.space_before = Some(before);
                para.space_after = Some(after);
                para.line_auto = Some(m.heading_line(t, t.size_for(kind)));
            }
            BlockKind::CodeBlock { .. } => {
                let (line, after) = code_spacing(t, m);
                para.space_after = Some(after);
                para.line_auto = Some(line);
            }
            // A divider sets its own exact height.
            BlockKind::Divider => {}
            k if k.is_list_item() => {
                para.space_after = Some(m.list_gap(t));
                para.line_auto = Some(body_line);
            }
            _ => {
                para.space_after = Some(m.paragraph_gap(t));
                para.line_auto = Some(body_line);
            }
        }
        para
    }

    /// The text size of a run or a paragraph mark of `block` in
    /// half-points, where the style does not give it: the block's own
    /// size, or the size of its kind in a document with its own typography.
    fn size(&self, block: &Block) -> Option<u32> {
        match (block.text_size(), &self.local) {
            (Some(size), _) => Some(self.metrics.half_points(size)),
            (None, Some(t)) => Some(self.metrics.half_points(t.size_for(block.kind()))),
            (None, None) => None,
        }
    }

    /// The paragraphs of one document.
    /// `first` and `last` say where the part sits in the export: page
    /// breaks at the edge towards another part are dropped, because the
    /// section break between two parts already starts a new page and the
    /// two together would leave an empty one.
    fn document(
        &mut self,
        source: &ExportSource<'_>,
        part: &ExportPart<'_>,
        first: bool,
        last: bool,
    ) -> Vec<Para> {
        let doc = part.document;
        let is_break = |b: &Block| matches!(b.kind(), BlockKind::PageBreak);
        let blocks = doc.blocks();
        let skip_until = if first {
            0
        } else {
            blocks.iter().take_while(|b| is_break(b)).count()
        };
        let keep_until = if last {
            blocks.len()
        } else {
            blocks.len() - blocks.iter().rev().take_while(|b| is_break(b)).count()
        };
        let typography = doc.settings().typography.clone().sanitized();
        self.local = (typography != self.typography).then(|| typography.clone());
        self.local_language = Lang::of(doc).filter(|l| Some(l) != self.language.as_ref());
        let ordinals = ordinals(doc);
        let paragraph_gap = self.metrics.paragraph_gap(&typography);
        let quote_gap = self.metrics.quote_gap(&typography);
        let divider_half = self
            .metrics
            .twips((self.metrics.base_line(&typography) * 0.3).round());
        let heading = BlockKind::heading(1);
        let body = BlockKind::Paragraph;
        let markers = self.comment_markers(doc);
        let none: Vec<Marker> = Vec::new();
        let text_area = {
            let (width, height, margins) = page_geometry(doc);
            (
                width - margins.left - margins.right,
                height - margins.top - margins.bottom,
            )
        };
        let mut paras: Vec<Para> = Vec::new();
        if part_needs_title(source, part, self.options.part_titles) {
            let title = Block::with_text(heading.clone(), "");
            let props = self.run_props(&InlineAttrs::default(), self.size(&title), &title);
            paras.push(Para {
                style: Some("Heading1"),
                bidi: starts_rtl(&part.title),
                content: text_runs(&part.title, &props),
                ..self.para(&heading, None)
            });
        }
        let mut pending_break = false;

        for (index, block) in doc.blocks().iter().enumerate() {
            if index < skip_until || index >= keep_until {
                continue;
            }
            if matches!(block.kind(), BlockKind::PageBreak) {
                if pending_break {
                    // Two page breaks in a row: an empty page.
                    paras.push(Para {
                        page_break: true,
                        ..self.para(&body, None)
                    });
                }
                pending_break = true;
                continue;
            }
            let block_markers = markers.get(&index).unwrap_or(&none);
            if let BlockKind::Image(image) = block.kind() {
                let mut para = self.image_para(image, block.alignment(), block_markers, text_area);
                para.page_break = std::mem::take(&mut pending_break);
                paras.push(para);
                continue;
            }
            if let BlockKind::Table(table) = block.kind() {
                let raw = self.table_xml(
                    block,
                    table,
                    block_markers,
                    text_area.0,
                    std::mem::take(&mut pending_break),
                );
                // Two tables with nothing between them would be one table
                // to Word.
                if paras.last().is_some_and(|p| p.raw.is_some()) {
                    paras.push(self.para(&body, None));
                }
                paras.push(Para {
                    raw: Some(raw),
                    ..Para::default()
                });
                continue;
            }
            let level = block.indent().min(8);
            let size = self.size(block);
            let bidi = starts_rtl(block.text());
            let mut para = Para {
                bidi,
                page_break: std::mem::take(&mut pending_break),
                // In a right-to-left paragraph Word reads "left" as the
                // leading edge, which is the right.
                align: match (block.alignment(), bidi) {
                    (Alignment::Left, _) => None,
                    (Alignment::Center, _) => Some("center"),
                    (Alignment::Justify, _) => Some("both"),
                    (Alignment::Right, false) => Some("right"),
                    (Alignment::Right, true) => Some("left"),
                },
                ..self.para(block.kind(), size)
            };
            let indented = (level > 0).then(|| (self.metrics.indent(level), 0));
            // What follows on the same page: blocks of one group (list
            // items, quotes) sit closer together than paragraphs.
            let next = blocks
                .get(index + 1)
                .filter(|_| index + 1 < keep_until)
                .map(Block::kind);
            let next_in_list = next.is_some_and(BlockKind::is_list_item);
            let gutter = self.metrics.marker_gutter();
            let item_left = self.metrics.indent(level) + gutter;
            // A list marker written as text: a to-do's box, or the number
            // of a list item that has no numbering instance.
            // `(text, colour, set flush right before the text)`.
            let mut literal_marker: Option<(String, &str, bool)> = None;
            match block.kind() {
                BlockKind::Paragraph => para.indent = indented,
                BlockKind::Heading { level: n } => {
                    para.style = Some(
                        [
                            "Heading1", "Heading2", "Heading3", "Heading4", "Heading5", "Heading6",
                        ][(*n).clamp(1, 6) as usize - 1],
                    );
                    para.indent = indented;
                }
                BlockKind::Quote => {
                    para.style = Some("Quote");
                    // The style already keeps the text clear of the bar.
                    para.indent = (level > 0)
                        .then(|| (self.metrics.indent(level) + self.metrics.quote_gutter(), 0));
                    if matches!(next, Some(BlockKind::Quote)) {
                        para.space_after = Some(quote_gap);
                    }
                }
                BlockKind::CodeBlock { .. } => {
                    para.style = Some("Code");
                    // The style keeps the panel inside the column.
                    let (pad, _) = self.metrics.code_padding();
                    para.indent =
                        (level > 0).then(|| (self.metrics.indent(level) + pad * 20 + 10, 0));
                    para.bidi = false;
                    para.align = None;
                }
                BlockKind::Divider => {
                    // A short row with the rule in its middle.
                    para.rule = true;
                    para.indent = indented;
                    para.line_exact = Some(divider_half.max(20));
                    para.space_after = Some(divider_half + paragraph_gap);
                }
                BlockKind::BulletItem => {
                    para.style = Some("ListParagraph");
                    para.numbering = Some((BULLET_NUM_ID, level));
                }
                BlockKind::NumberedItem => {
                    para.style = Some("ListParagraph");
                    let ordinal = ordinals[index].unwrap_or(1);
                    let ordinal = u32::try_from(ordinal).unwrap_or(u32::MAX);
                    match self.numbering.item(level as usize, ordinal) {
                        Slot::Instance(i) => {
                            para.numbering = Some((FIRST_DECIMAL_NUM_ID + i as u32, level));
                        }
                        Slot::Literal => {
                            // No numbering instance left (see `numbering`):
                            // the number is text in the marker gutter.
                            // It ends where a real number ends: a right
                            // tab stop there, then the text's left edge.
                            para.indent = Some((item_left, gutter));
                            para.tabs = vec![
                                ("right", item_left - self.metrics.number_gap()),
                                ("left", item_left),
                            ];
                            literal_marker = Some((format!("{ordinal}."), MUTED_COLOR, true));
                        }
                    }
                }
                BlockKind::TodoItem { .. } => {
                    para.style = Some("ListParagraph");
                    para.indent = Some((item_left, gutter));
                }
                // (All three were written above.)
                BlockKind::PageBreak | BlockKind::Image(_) | BlockKind::Table(_) => {}
            }
            if block.kind().is_list_item() && !next_in_list {
                // The last item of a list is followed by a paragraph's
                // space.
                para.space_after = Some(paragraph_gap);
            }
            if let BlockKind::TodoItem { checked } = block.kind() {
                literal_marker = Some(if *checked {
                    ("\u{2611}".to_string(), CHECKED_COLOR, false)
                } else {
                    ("\u{2610}".to_string(), MUTED_COLOR, false)
                });
            }
            if let Some((marker, color, flush_right)) = literal_marker {
                let props = RunProps {
                    color: Some(color.to_string()),
                    // A ballot box or a number is not a word.
                    lang: None,
                    ..self.run_props(&InlineAttrs::default(), size, &Block::paragraph(""))
                };
                para.content.push_str(&format!(
                    "<w:r>{}{}<w:t>{marker}</w:t><w:tab/></w:r>",
                    props.xml(),
                    if flush_right { "<w:tab/>" } else { "" },
                ));
            }
            para.content
                .push_str(&self.runs(block, block_markers, size));
            paras.push(para);
        }
        if pending_break {
            // A page break with nothing after it.
            paras.push(Para {
                page_break: true,
                ..self.para(&body, None)
            });
        }
        if paras.last().is_some_and(|p| p.raw.is_some()) {
            // A table is never the last element of a section: the section
            // properties and the end of the body want a paragraph.
            paras.push(self.para(&body, None));
        }
        if paras.is_empty() {
            // A document without blocks is still a section.
            paras.push(self.para(&body, None));
        }
        paras
    }
}

/// The longest page side Word accepts, in points (22 inches).
const MAX_PAGE: f32 = 1584.0;

/// The smallest bottom margin that still shows a page number, in points.
const MIN_FOOTER_MARGIN: f32 = 23.0;

/// The page of `doc` as the section is written: `(width, height, margins)`
/// in points.
fn page_geometry(doc: &Document) -> (f32, f32, Margins) {
    let page = doc.settings().page.sanitized();
    let (w, h) = page.page_size();
    // Word's largest page is 22 inches each way; a larger one is cut to
    // that, and the margins with it so that an inch of text area is left.
    let (w, h) = (w.min(MAX_PAGE), h.min(MAX_PAGE));
    let mut m = page.margins;
    let fit = |a: &mut f32, b: &mut f32, room: f32| {
        let room = (room - 72.0).max(0.0);
        if *a + *b > room {
            let scale = room / (*a + *b);
            *a *= scale;
            *b *= scale;
        }
    };
    fit(&mut m.left, &mut m.right, w);
    fit(&mut m.top, &mut m.bottom, h);
    (w, h, m)
}

/// Section properties: page size, orientation, margins and the footer.
fn section_xml(doc: &Document, page_numbers: bool) -> String {
    let (w, h, m) = page_geometry(doc);
    let page = doc.settings().page.sanitized();
    let orient = match page.orientation {
        Orientation::Landscape => " w:orient=\"landscape\"",
        Orientation::Portrait => "",
    };
    // As in the page view, a bottom margin with no room for the number
    // has none.
    let footer = if page_numbers && m.bottom >= MIN_FOOTER_MARGIN {
        format!("<w:footerReference w:type=\"default\" r:id=\"{FOOTER_REL}\"/>")
    } else {
        String::new()
    };
    // The header and footer sit in the middle of their margin.
    let edge = |margin: f32| page_twips(margin / 2.0).clamp(0, 720);
    format!(
        "<w:sectPr>{footer}<w:type w:val=\"nextPage\"/><w:pgSz w:w=\"{}\" w:h=\"{}\"{orient}/>\
         <w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/></w:sectPr>",
        page_twips(w),
        page_twips(h),
        page_twips(m.top),
        page_twips(m.right),
        page_twips(m.bottom),
        page_twips(m.left),
        edge(m.top),
        edge(m.bottom),
    )
}

/// Builds the document body of `source`.
pub(crate) fn build<'s>(
    source: &ExportSource<'s>,
    options: &DocxOptions,
    metrics: &Metrics,
    language: Option<&Lang>,
) -> Body<'s> {
    build_with_room(source, options, metrics, language, MAX_MEDIA_BYTES)
}

/// [`build`] for a package that takes `media_room` bytes of pictures.
fn build_with_room<'s>(
    source: &ExportSource<'s>,
    options: &DocxOptions,
    metrics: &Metrics,
    language: Option<&Lang>,
    media_room: u64,
) -> Body<'s> {
    let mut builder = Builder {
        source,
        options,
        metrics,
        typography: source
            .parts()
            .first()
            .map(|p| p.document.settings().typography.clone().sanitized())
            .unwrap_or_default(),
        local: None,
        language: language.cloned(),
        local_language: None,
        rels: Vec::new(),
        link_ids: HashMap::new(),
        media: Vec::new(),
        media_room,
        image_rels: HashMap::new(),
        drawings: 0,
        numbering: Allocator::new(),
        comments: Vec::new(),
    };
    let mut xml = String::from(DECLARATION);
    xml.push_str(&format!(
        "<w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" xmlns:wp=\"{WP_NS}\"><w:body>"
    ));
    let parts = source.parts();
    let mut last_section = None;
    for (i, part) in parts.iter().enumerate() {
        let mut paras = builder.document(source, part, i == 0, i + 1 == parts.len());
        let section = section_xml(part.document, options.page_numbers);
        // As in the page view, nothing stands above the first line of a
        // page: a heading or a code block that opens the document or
        // follows a page break gets no space before. (Readers drop that
        // space where a page ends by itself, but not at the start of a
        // document or a section, or after a page break.)
        for (i, para) in paras.iter_mut().enumerate() {
            if (i == 0 || para.page_break)
                && para
                    .style
                    .is_some_and(|s| s.starts_with("Heading") || s == "Code")
            {
                para.space_before = Some(0);
            }
        }
        if i + 1 < parts.len() {
            // Every document but the last ends its section in its last
            // paragraph; the next one starts on a new page.
            if let Some(last) = paras.last_mut() {
                last.section = Some(section);
            }
        } else {
            last_section = Some(section);
        }
        for para in &paras {
            xml.push_str(&para.xml());
        }
    }
    match last_section {
        Some(section) => xml.push_str(&section),
        None => {
            // An empty collection is still a valid, empty document.
            xml.push_str("<w:p/>");
            xml.push_str(&section_xml(&Document::new(), options.page_numbers));
        }
    }
    xml.push_str("</w:body></w:document>");
    Body {
        document: xml,
        rels: builder.rels,
        media: builder.media,
        numbered: builder.numbering.into_instances(),
        comments: builder.comments,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions() {
        assert_eq!(direction_runs("hello world"), vec![("hello world", false)]);
        assert_eq!(direction_runs("שלום עולם"), vec![("שלום עולם", true)]);
        assert_eq!(
            direction_runs("say שלום, world!"),
            vec![("say ", false), ("שלום, ", true), ("world!", false)]
        );
        assert_eq!(direction_runs("123 !?"), vec![("123 !?", false)]);
        assert_eq!(direction_runs(""), Vec::<(&str, bool)>::new());
        assert!(starts_rtl("  123 مرحبا world"));
        assert!(!starts_rtl("hello שלום"));
        assert!(!starts_rtl("123"));
    }

    #[test]
    fn run_text() {
        let plain = RunProps::default();
        assert_eq!(
            text_runs("a<b", &plain),
            "<w:r><w:t xml:space=\"preserve\">a&lt;b</w:t></w:r>"
        );
        assert_eq!(
            text_runs("a\n\tb", &plain),
            "<w:r><w:t xml:space=\"preserve\">a</w:t><w:br/><w:tab/><w:t xml:space=\"preserve\">b</w:t></w:r>"
        );
        assert_eq!(text_runs("", &plain), "");
        let bold = RunProps {
            bold: true,
            ..RunProps::default()
        };
        assert_eq!(
            text_runs("אב", &bold),
            "<w:r><w:rPr><w:b/><w:bCs/><w:rtl/></w:rPr><w:t xml:space=\"preserve\">אב</w:t></w:r>"
        );
    }

    #[test]
    fn run_property_order() {
        let p = RunProps {
            style: Some("Hyperlink"),
            font: Some("A \"B\"".into()),
            bold: true,
            italic: true,
            strike: true,
            no_proof: true,
            color: Some("FF0000".into()),
            size: Some(34),
            underline: true,
            shade: Some("FFF176".into()),
            rtl: true,
            lang: Lang::from_identifier("en_GB"),
        };
        assert_eq!(
            p.xml(),
            "<w:rPr><w:rStyle w:val=\"Hyperlink\"/><w:rFonts w:ascii=\"A &quot;B&quot;\" w:hAnsi=\"A &quot;B&quot;\" w:cs=\"A &quot;B&quot;\"/>\
             <w:b/><w:bCs/><w:i/><w:iCs/><w:strike/><w:noProof/><w:color w:val=\"FF0000\"/><w:sz w:val=\"34\"/><w:szCs w:val=\"34\"/>\
             <w:u w:val=\"single\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFF176\"/><w:rtl/><w:lang w:val=\"en-GB\"/></w:rPr>"
        );
        assert_eq!(RunProps::default().xml(), "");
    }

    #[test]
    fn extents() {
        let image = |pixels: (u32, u32), thousandths: u16| innerword_core::Image {
            width: innerword_core::ImageWidth::new(thousandths),
            ..innerword_core::Image::new(ImageId::from_bytes([1; 16]), pixels, 72)
        };
        // Half of a column of 400 points, twice as wide as high.
        assert_eq!(
            image_extent(&image((1000, 500), 500), 400.0, 600.0),
            (200 * 12_700, 100 * 12_700)
        );
        // Higher than the text area: as high as its whole points.
        assert_eq!(
            image_extent(&image((500, 1000), 1000), 400.0, 600.9),
            (300 * 12_700, 600 * 12_700)
        );
        // Never nothing, whatever the page.
        assert_eq!(image_extent(&image((1, 1), 50), 0.0, 0.0), (635, 635));
        let (width, height) = image_extent(&image((100_000, 1), 50), 400.0, 600.0);
        assert_eq!((width, height), (20 * 12_700, 3));
    }

    /// A package has room for so many bytes of pictures; one more is
    /// written as a missing picture, and the next small one fits again.
    #[test]
    fn a_package_takes_no_more_pictures_than_its_archive_can_hold() {
        struct Three;
        impl crate::ImageSource for Three {
            fn image(&self, id: ImageId) -> Option<crate::ImageData<'_>> {
                let size = match id.as_bytes()[0] {
                    1 => 100,
                    2 => 151,
                    _ => 150,
                };
                Some(crate::ImageData {
                    bytes: Cow::Owned(vec![7; size]),
                    format: ImageFileFormat::Png,
                })
            }
        }
        let block = |n: u8| {
            let mut image = innerword_core::Image::new(ImageId::from_bytes([n; 16]), (10, 10), 72);
            image.description = format!("picture {n}");
            Block::image(image)
        };
        // The second would pass the room, the third fills it exactly, and
        // the first again is the part that is there already.
        let doc = Document::from_blocks(vec![block(1), block(2), block(3), block(1), block(2)]);
        let source = ExportSource::single("T", &doc).with_images(&Three);
        let options = DocxOptions::default();
        let metrics = Metrics::new(&options);
        let body = build_with_room(&source, &options, &metrics, None, 250);
        let sizes: Vec<usize> = body.media.iter().map(|m| m.bytes.len()).collect();
        assert_eq!(sizes, [100, 150]);
        assert_eq!(body.document.matches("<w:drawing>").count(), 3);
        assert_eq!(body.document.matches(">picture 2</w:t>").count(), 2);
        assert_eq!(body.rels.len(), 2);
        // With the room a package has, all of them are pictures.
        let body = build(&source, &options, &metrics, None);
        assert_eq!(body.media.len(), 3);
        assert_eq!(body.document.matches("<w:drawing>").count(), 5);
    }
}
