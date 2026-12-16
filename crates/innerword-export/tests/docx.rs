//! DOCX export tests: the package is unzipped with an independent ZIP
//! reader, every part is parsed with an XML parser, and the required parts,
//! relationships and document structure are checked.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use innerword_core::{
    Alignment, Block, BlockKind, Document, DocumentSettings, EditorState, Highlight, Image,
    ImageId, ImageWidth, InlineAttrs, InlineStyle, Margins, Orientation, PageSetup, PaperSize,
    Position, Rgb, Selection, SpellingLanguage, Typography,
};
use innerword_export::docx::parts;
use innerword_export::{
    DocxOptions, ExportSource, ImageData, ImageFileFormat, ImageSource, PartTitles, to_docx,
};
use roxmltree::Node;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const CONTENT_TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
const W15: &str = "http://schemas.microsoft.com/office/word/2012/wordml";

// ----- reading the package ----------------------------------------------------------------

/// The parts of a package: the XML parts, name to text, and the pictures
/// under `word/media`, name to bytes. Also checks the archive itself: CRCs
/// (the reader verifies them), no duplicate names, the pictures held as
/// they are and written after every XML part.
fn unzip(bytes: &[u8]) -> Package {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a valid ZIP archive");
    let mut parts = BTreeMap::new();
    let mut media = BTreeMap::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).expect("a readable entry");
        let name = file.name().to_string();
        if name.starts_with(parts::MEDIA_DIR) {
            assert_eq!(
                file.compression(),
                zip::CompressionMethod::Stored,
                "{name} is compressed again"
            );
            assert_eq!(file.compressed_size(), file.size(), "{name}");
            let mut content = Vec::new();
            file.read_to_end(&mut content)
                .expect("content with a valid CRC");
            assert!(
                media.insert(name.clone(), content).is_none(),
                "duplicate part {name}"
            );
            continue;
        }
        assert!(media.is_empty(), "{name} is written after a picture");
        let mut content = String::new();
        file.read_to_string(&mut content)
            .expect("UTF-8 content with a valid CRC");
        assert!(
            parts.insert(name.clone(), content).is_none(),
            "duplicate part {name}"
        );
    }
    Package { parts, media }
}

struct Package {
    parts: BTreeMap<String, String>,
    /// The pictures: `word/media/image1.png` to its bytes.
    media: BTreeMap<String, Vec<u8>>,
}

impl Package {
    fn new(source: &ExportSource<'_>, options: &DocxOptions) -> Package {
        let bytes = to_docx(source, options);
        let package = unzip(&bytes);
        package.check();
        package
    }

    fn of(doc: &Document) -> Package {
        Package::new(&ExportSource::single("Test", doc), &DocxOptions::default())
    }

    fn part(&self, name: &str) -> &str {
        self.parts
            .get(name)
            .unwrap_or_else(|| panic!("missing part {name}"))
    }

    fn has(&self, name: &str) -> bool {
        self.parts.contains_key(name) || self.media.contains_key(name)
    }

    /// The `Default` entries of the content types: extension to type.
    fn default_types(&self) -> BTreeMap<String, String> {
        let types = roxmltree::Document::parse(self.part(parts::CONTENT_TYPES)).unwrap();
        types
            .root_element()
            .children()
            .filter(|n| n.has_tag_name((CONTENT_TYPES, "Default")))
            .map(|n| {
                (
                    n.attribute("Extension").unwrap().to_string(),
                    n.attribute("ContentType").unwrap().to_string(),
                )
            })
            .collect()
    }

    /// `Id -> (Type, Target, external)` of a relationships part.
    fn rels(&self, name: &str) -> BTreeMap<String, (String, String, bool)> {
        let doc = roxmltree::Document::parse(self.part(name)).unwrap();
        doc.root_element()
            .children()
            .filter(|n| {
                n.has_tag_name((
                    "http://schemas.openxmlformats.org/package/2006/relationships",
                    "Relationship",
                ))
            })
            .map(|n| {
                (
                    n.attribute("Id").unwrap().to_string(),
                    (
                        n.attribute("Type").unwrap().to_string(),
                        n.attribute("Target").unwrap().to_string(),
                        n.attribute("TargetMode") == Some("External"),
                    ),
                )
            })
            .collect()
    }

    /// Everything that must hold for any package this crate writes.
    fn check(&self) {
        // Every part is well-formed XML with a declaration.
        for (name, xml) in &self.parts {
            assert!(
                xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\""),
                "{name} has no declaration"
            );
            roxmltree::Document::parse(xml)
                .unwrap_or_else(|e| panic!("{name} is not well-formed: {e}\n{xml}"));
        }
        // Required parts.
        for name in [
            parts::CONTENT_TYPES,
            parts::ROOT_RELS,
            parts::CORE,
            parts::APP,
            parts::DOCUMENT,
            parts::DOCUMENT_RELS,
            parts::STYLES,
            parts::NUMBERING,
            parts::SETTINGS,
        ] {
            assert!(self.has(name), "missing {name}");
        }
        // The content types name every part, and only parts that exist.
        let types = roxmltree::Document::parse(self.part(parts::CONTENT_TYPES)).unwrap();
        let overrides: BTreeSet<String> = types
            .root_element()
            .children()
            .filter(|n| {
                n.has_tag_name((
                    "http://schemas.openxmlformats.org/package/2006/content-types",
                    "Override",
                ))
            })
            .map(|n| {
                n.attribute("PartName")
                    .unwrap()
                    .trim_start_matches('/')
                    .to_string()
            })
            .collect();
        for name in self.parts.keys() {
            if name != parts::CONTENT_TYPES && !name.ends_with(".rels") {
                assert!(overrides.contains(name), "no content type for {name}");
            }
        }
        for name in &overrides {
            assert!(self.has(name), "content type for missing part {name}");
        }
        // A picture has its content type by its extension, and no extension
        // is named that no picture has.
        let defaults = self.default_types();
        let mut used: BTreeSet<&str> = BTreeSet::from(["rels", "xml"]);
        for name in self.media.keys() {
            let extension = name.rsplit('.').next().unwrap();
            let expected = match extension {
                "png" => "image/png",
                "jpg" => "image/jpeg",
                "gif" => "image/gif",
                other => panic!("a picture with the extension {other}"),
            };
            assert_eq!(
                defaults.get(extension).map(String::as_str),
                Some(expected),
                "the content type of {name}"
            );
            assert!(!overrides.contains(name), "{name} has two content types");
            used.insert(extension);
        }
        for extension in defaults.keys() {
            assert!(
                used.contains(extension.as_str()),
                "a content type for .{extension}, which no part has"
            );
        }
        // Relationship targets exist.
        for (_, (_, target, external)) in self.rels(parts::ROOT_RELS) {
            assert!(
                !external && self.has(&target),
                "root relationship to missing {target}"
            );
        }
        let rels = self.rels(parts::DOCUMENT_RELS);
        for (_, target, external) in rels.values() {
            if !external {
                assert!(
                    self.has(&format!("word/{target}")),
                    "relationship to missing word/{target}"
                );
            }
        }
        let kinds: BTreeSet<&str> = rels
            .values()
            .map(|(t, _, _)| t.rsplit('/').next().unwrap())
            .collect();
        for kind in ["styles", "numbering", "settings"] {
            assert!(kinds.contains(kind), "no {kind} relationship");
        }
        // Every r:id, style, numbering instance and comment the document
        // refers to exists.
        let document = roxmltree::Document::parse(self.part(parts::DOCUMENT)).unwrap();
        let styles = roxmltree::Document::parse(self.part(parts::STYLES)).unwrap();
        let style_ids: BTreeSet<&str> = styles
            .descendants()
            .filter(|n| n.has_tag_name((W, "style")))
            .filter_map(|n| n.attribute((W, "styleId")))
            .collect();
        let numbering = roxmltree::Document::parse(self.part(parts::NUMBERING)).unwrap();
        let num_ids: BTreeSet<&str> = numbering
            .descendants()
            .filter(|n| n.has_tag_name((W, "num")))
            .filter_map(|n| n.attribute((W, "numId")))
            .collect();
        let abstract_ids: BTreeSet<&str> = numbering
            .descendants()
            .filter(|n| n.has_tag_name((W, "abstractNum")))
            .filter_map(|n| n.attribute((W, "abstractNumId")))
            .collect();
        for n in numbering
            .descendants()
            .filter(|n| n.has_tag_name((W, "abstractNumId")))
        {
            assert!(abstract_ids.contains(n.attribute((W, "val")).unwrap()));
        }
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        let mut refs = Vec::new();
        let mut drawing_ids: BTreeSet<&str> = BTreeSet::new();
        let mut embedded: BTreeSet<String> = BTreeSet::new();
        for n in document.descendants() {
            if let Some(id) = n.attribute((R, "id")) {
                assert!(rels.contains_key(id), "dangling relationship {id}");
            }
            // A picture is embedded through a relationship to a part of
            // the package, and every drawing has an id of its own.
            if let Some(id) = n.attribute((R, "embed")) {
                let (kind, target, external) = rels
                    .get(id)
                    .unwrap_or_else(|| panic!("dangling relationship {id}"));
                assert!(kind.ends_with("/image") && !external, "{id} is no picture");
                assert!(self.media.contains_key(&format!("word/{target}")));
                embedded.insert(format!("word/{target}"));
            }
            if n.has_tag_name((WP, "docPr")) {
                let id = n.attribute("id").unwrap();
                assert!(id.parse::<u32>().unwrap() > 0);
                assert!(drawing_ids.insert(id), "two drawings with the id {id}");
            }
            if n.has_tag_name((W, "drawing")) {
                assert!(
                    n.parent().unwrap().has_tag_name((W, "r")),
                    "a drawing outside a run"
                );
            }
            if n.has_tag_name((W, "pStyle")) || n.has_tag_name((W, "rStyle")) {
                let id = n.attribute((W, "val")).unwrap();
                assert!(style_ids.contains(id), "unknown style {id}");
            }
            if n.has_tag_name((W, "numId")) {
                let id = n.attribute((W, "val")).unwrap();
                assert!(num_ids.contains(id), "unknown numbering {id}");
            }
            let id = || n.attribute((W, "id")).unwrap().to_string();
            if n.has_tag_name((W, "commentRangeStart")) {
                starts.push(id());
            } else if n.has_tag_name((W, "commentRangeEnd")) {
                ends.push(id());
            } else if n.has_tag_name((W, "commentReference")) {
                refs.push(id());
            }
        }
        // No picture is in the package that the text does not show.
        let held: BTreeSet<String> = self.media.keys().cloned().collect();
        assert_eq!(embedded, held, "pictures embedded and pictures held");
        for (kind, target, _) in rels.values() {
            assert_eq!(
                kind.ends_with("/image"),
                target.starts_with("media/"),
                "{target}"
            );
        }
        // Styles refer to styles that exist.
        for n in styles
            .descendants()
            .filter(|n| n.has_tag_name((W, "basedOn")) || n.has_tag_name((W, "next")))
        {
            assert!(style_ids.contains(n.attribute((W, "val")).unwrap()));
        }
        // Comments: each one has exactly one start, end and reference, in
        // that order, and an entry in both comment parts.
        let comment_ids: Vec<String> = if self.has(parts::COMMENTS) {
            let comments = roxmltree::Document::parse(self.part(parts::COMMENTS)).unwrap();
            let ids: Vec<String> = comments
                .descendants()
                .filter(|n| n.has_tag_name((W, "comment")))
                .map(|n| n.attribute((W, "id")).unwrap().to_string())
                .collect();
            let para_ids: BTreeSet<String> = comments
                .descendants()
                .filter_map(|n| n.attribute((W14, "paraId")))
                .map(str::to_string)
                .collect();
            assert_eq!(para_ids.len(), ids.len(), "one paragraph id per comment");
            let extended = roxmltree::Document::parse(self.part(parts::COMMENTS_EXTENDED)).unwrap();
            let ex: Vec<Node> = extended
                .descendants()
                .filter(|n| n.has_tag_name((W15, "commentEx")))
                .collect();
            assert_eq!(ex.len(), ids.len());
            for e in ex {
                assert!(para_ids.contains(e.attribute((W15, "paraId")).unwrap()));
                if let Some(parent) = e.attribute((W15, "paraIdParent")) {
                    assert!(para_ids.contains(parent));
                }
            }
            assert!(kinds.contains("comments") && kinds.contains("commentsExtended"));
            ids
        } else {
            Vec::new()
        };
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        assert_eq!(sorted(starts.clone()), sorted(comment_ids.clone()));
        assert_eq!(sorted(ends.clone()), sorted(comment_ids.clone()));
        assert_eq!(sorted(refs), sorted(comment_ids));
        let xml = self.part(parts::DOCUMENT);
        for id in &starts {
            let s = xml
                .find(&format!("<w:commentRangeStart w:id=\"{id}\"/>"))
                .unwrap();
            let e = xml
                .find(&format!("<w:commentRangeEnd w:id=\"{id}\"/>"))
                .unwrap();
            assert!(s < e, "comment {id} ends before it starts");
        }
        // The body ends with section properties, and every paragraph and
        // run holds only elements that may be there.
        let body = document
            .descendants()
            .find(|n| n.has_tag_name((W, "body")))
            .unwrap();
        assert!(
            body.last_element_child()
                .unwrap()
                .has_tag_name((W, "sectPr"))
        );
        for p in body.children().filter(Node::is_element) {
            assert!(
                p.has_tag_name((W, "p"))
                    || p.has_tag_name((W, "tbl"))
                    || p.has_tag_name((W, "sectPr")),
                "unexpected {:?} in body",
                p.tag_name()
            );
            if p.has_tag_name((W, "tbl")) {
                check_table(p);
            }
        }
        // Word wants a paragraph after a table, the last thing before the
        // section's properties included, and between two tables.
        let elements: Vec<Node<'_, '_>> = body.children().filter(Node::is_element).collect();
        for pair in elements.windows(2) {
            if pair[0].has_tag_name((W, "tbl")) {
                assert!(
                    pair[1].has_tag_name((W, "p")),
                    "a table is followed by a paragraph"
                );
            }
        }
        // No character XML forbids, anywhere.
        for (name, xml) in &self.parts {
            assert!(
                xml.chars().all(|c| matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)),
                "{name} has a forbidden character"
            );
        }
    }

    fn paragraphs(&self) -> Vec<P> {
        let rels = self.rels(parts::DOCUMENT_RELS);
        let document = roxmltree::Document::parse(self.part(parts::DOCUMENT)).unwrap();
        let body = document
            .descendants()
            .find(|n| n.has_tag_name((W, "body")))
            .unwrap();
        body.children()
            .filter(|n| n.has_tag_name((W, "p")))
            .map(|p| P::read(p, &rels))
            .collect()
    }

    /// The numbering part: per `w:num`, its definition and start
    /// overrides; per `w:abstractNum`, whether it is a bullet list.
    fn numbering(&self) -> Numbering {
        let xml = roxmltree::Document::parse(self.part(parts::NUMBERING)).unwrap();
        let mut out = Numbering::default();
        for n in xml.root_element().children().filter(Node::is_element) {
            if n.has_tag_name((W, "abstractNum")) {
                let id: u32 = n.attribute((W, "abstractNumId")).unwrap().parse().unwrap();
                let bullet = n
                    .children()
                    .filter(|l| l.has_tag_name((W, "lvl")))
                    .all(|l| val(l, "numFmt") == Some("bullet"));
                assert!(
                    out.bullet.insert(id, bullet).is_none(),
                    "duplicate definition"
                );
            } else if n.has_tag_name((W, "num")) {
                let id: u32 = n.attribute((W, "numId")).unwrap().parse().unwrap();
                let definition: u32 = val(n, "abstractNumId").unwrap().parse().unwrap();
                let mut starts = BTreeMap::new();
                for o in n.children().filter(|o| o.has_tag_name((W, "lvlOverride"))) {
                    let level: u32 = o.attribute((W, "ilvl")).unwrap().parse().unwrap();
                    let start: u32 = val(o, "startOverride").unwrap().parse().unwrap();
                    assert!(starts.insert(level, start).is_none());
                }
                assert!(
                    out.nums.insert(id, (definition, starts)).is_none(),
                    "duplicate instance"
                );
            }
        }
        out
    }

    /// The number every paragraph shows in front of its text, as `reader`
    /// counts: `None` for paragraphs without a number. A number written
    /// as text ("12." and a tab in a hanging indent) counts too.
    fn shown_numbers(&self, reader: Reader) -> Vec<Option<u32>> {
        let numbering = self.numbering();
        // Counters per list, where a list is a definition or an instance.
        let mut counters: BTreeMap<u32, [Option<u32>; 9]> = BTreeMap::new();
        let mut used: BTreeSet<(u32, u32)> = BTreeSet::new();
        self.paragraphs()
            .iter()
            .map(|p| {
                let Some((num, level)) = p.num else {
                    let first = p.runs.first().map(|r| r.text.as_str()).unwrap_or("");
                    return first
                        .strip_suffix(".\t")
                        .and_then(|n| n.strip_prefix('\t'))
                        .filter(|_| p.hanging.is_some())
                        .and_then(|n| n.parse().ok());
                };
                let (definition, starts) = &numbering.nums[&num];
                if numbering.bullet[definition] {
                    return None;
                }
                let first_use = used.insert((num, level));
                let (list, start) = match reader {
                    Reader::Word => (*definition, starts.get(&level).copied()),
                    Reader::LibreOffice => (num, starts.get(&level).copied()),
                    Reader::QuickLook => (*definition, None),
                };
                let c = counters.entry(list).or_default();
                let l = level as usize;
                let shown = match (start, c[l]) {
                    // Word restarts at the override where the instance
                    // first uses the level.
                    (Some(start), _) if first_use && reader == Reader::Word => start,
                    (_, Some(n)) => n + 1,
                    (start, None) => start.unwrap_or(1),
                };
                c[l] = Some(shown);
                for deeper in c.iter_mut().skip(l + 1) {
                    *deeper = None;
                }
                Some(shown)
            })
            .collect()
    }

    /// The `w:sectPr` elements in document order.
    fn sections(&self) -> Vec<Section> {
        let document = roxmltree::Document::parse(self.part(parts::DOCUMENT)).unwrap();
        document
            .descendants()
            .filter(|n| n.has_tag_name((W, "sectPr")))
            .map(|s| {
                let size = child(s, "pgSz").unwrap();
                let mar = child(s, "pgMar").unwrap();
                let num = |n: Node, a: &str| n.attribute((W, a)).unwrap().parse::<i32>().unwrap();
                (
                    num(size, "w"),
                    num(size, "h"),
                    size.attribute((W, "orient"))
                        .unwrap_or("portrait")
                        .to_string(),
                    num(mar, "top"),
                    num(mar, "right"),
                    num(mar, "bottom"),
                    num(mar, "left"),
                    child(s, "footerReference").is_some(),
                )
            })
            .collect()
    }
}

/// `word/numbering.xml` as the tests see it.
#[derive(Default)]
struct Numbering {
    /// Definition id to "is a bullet list".
    bullet: BTreeMap<u32, bool>,
    /// Instance id to its definition and its start override per level.
    nums: BTreeMap<u32, (u32, BTreeMap<u32, u32>)>,
}

/// How a reader counts list items. Word keeps one set of counters per
/// definition and restarts a level where an instance with a start override
/// first uses it. LibreOffice keeps every instance apart. Quick Look counts
/// per definition and ignores overrides. In all three an item restarts the
/// levels below it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Reader {
    Word,
    LibreOffice,
    QuickLook,
}

/// What the document says every block shows: the ordinal of numbered
/// items.
fn ordinals(doc: &Document) -> Vec<Option<u32>> {
    doc.numbered_ordinals(0..doc.block_count())
        .into_iter()
        .map(|n| n.map(|n| n as u32))
        .collect()
}

/// A section: `(width, height, orientation, top, right, bottom, left, has a footer)`, lengths in twips.
type Section = (i32, i32, String, i32, i32, i32, i32, bool);

/// A table in the order the schema has it: properties, grid, rows of cells,
/// each cell its properties and then at least one paragraph, the last of
/// its children.
fn check_table(tbl: Node<'_, '_>) {
    let names: Vec<&str> = tbl
        .children()
        .filter(|n| n.is_element())
        .map(|n| n.tag_name().name())
        .collect();
    assert_eq!(names[..2], ["tblPr", "tblGrid"]);
    assert!(
        names[2..].iter().all(|n| *n == "tr") && names.len() > 2,
        "{names:?}"
    );
    let columns = child(tbl, "tblGrid")
        .unwrap()
        .children()
        .filter(|n| n.has_tag_name((W, "gridCol")))
        .count();
    for row in tbl.children().filter(|n| n.has_tag_name((W, "tr"))) {
        let cells: Vec<Node<'_, '_>> = row
            .children()
            .filter(|n| n.has_tag_name((W, "tc")))
            .collect();
        assert_eq!(cells.len(), columns, "a cell for every column of the grid");
        for cell in cells {
            let kids: Vec<&str> = cell
                .children()
                .filter(|n| n.is_element())
                .map(|n| n.tag_name().name())
                .collect();
            assert_eq!(kids[0], "tcPr");
            assert_eq!(*kids.last().unwrap(), "p");
        }
    }
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name((W, name)))
}

fn val<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(n, name).and_then(|c| c.attribute((W, "val")))
}

/// A run as the tests see it.
#[derive(Debug, Default, Clone, PartialEq)]
struct Run {
    text: String,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    rtl: bool,
    color: Option<String>,
    font: Option<String>,
    size: Option<u32>,
    shade: Option<String>,
    style: Option<String>,
    link: Option<String>,
    /// The picture the run holds.
    picture: Option<Picture>,
}

/// A picture in line with the text, as the tests see it.
#[derive(Debug, Default, Clone, PartialEq)]
struct Picture {
    /// The id of the relationship it is embedded through.
    rel: String,
    /// The part it shows, as the relationship names it: `media/image1.png`.
    target: String,
    /// Width and height in EMU (`wp:extent`).
    extent: (i64, i64),
    /// The alternative text (`descr` of `wp:docPr`).
    description: String,
    /// The id of the drawing.
    id: u32,
}

impl Picture {
    fn read(drawing: Node, rels: &BTreeMap<String, (String, String, bool)>) -> Picture {
        let find = |ns: &'static str, name: &'static str| {
            drawing
                .descendants()
                .find(|n| n.has_tag_name((ns, name)))
                .unwrap_or_else(|| panic!("a drawing without {name}"))
        };
        let inline = find(WP, "inline");
        assert!(
            drawing.children().filter(Node::is_element).eq([inline]),
            "a drawing holds one inline picture"
        );
        let size = |n: Node| -> (i64, i64) {
            (
                n.attribute("cx").unwrap().parse().unwrap(),
                n.attribute("cy").unwrap().parse().unwrap(),
            )
        };
        let extent = size(find(WP, "extent"));
        // The picture itself is as large as the room it is given.
        assert_eq!(size(find(A, "ext")), extent);
        assert!(extent.0 > 0 && extent.1 > 0);
        let properties = find(WP, "docPr");
        let description = properties.attribute("descr").unwrap().to_string();
        assert_eq!(find(PIC, "cNvPr").attribute("descr"), Some(&*description));
        assert_eq!(
            find(A, "graphicFrameLocks").attribute("noChangeAspect"),
            Some("1")
        );
        assert_eq!(find(A, "graphicData").attribute("uri"), Some(PIC));
        let rel = find(A, "blip").attribute((R, "embed")).unwrap().to_string();
        Picture {
            target: rels[&rel].1.clone(),
            rel,
            extent,
            description,
            id: properties.attribute("id").unwrap().parse().unwrap(),
        }
    }
}

/// A paragraph as the tests see it.
#[derive(Debug, Default, Clone, PartialEq)]
struct P {
    style: String,
    num: Option<(u32, u32)>,
    left: Option<i32>,
    hanging: Option<i32>,
    align: Option<String>,
    bidi: bool,
    rule: bool,
    section: bool,
    /// Starts on a new page (`w:pageBreakBefore`).
    page_break: bool,
    /// `w:spacing w:before` and `w:after` of the paragraph itself.
    before: Option<i32>,
    after: Option<i32>,
    /// `w:spacing w:line` when the rule is "exact".
    line_exact: Option<i32>,
    /// `w:spacing w:line` when the rule is "auto".
    line_auto: Option<i32>,
    /// Tab stops: `(alignment, position)`.
    tabs: Vec<(String, i32)>,
    runs: Vec<Run>,
}

impl P {
    fn read(p: Node, rels: &BTreeMap<String, (String, String, bool)>) -> P {
        let mut out = P::default();
        if let Some(ppr) = child(p, "pPr") {
            out.style = val(ppr, "pStyle").unwrap_or("").to_string();
            if let Some(num) = child(ppr, "numPr") {
                out.num = Some((
                    val(num, "numId").unwrap().parse().unwrap(),
                    val(num, "ilvl").unwrap().parse().unwrap(),
                ));
            }
            if let Some(ind) = child(ppr, "ind") {
                out.left = ind.attribute((W, "left")).map(|v| v.parse().unwrap());
                out.hanging = ind.attribute((W, "hanging")).map(|v| v.parse().unwrap());
            }
            out.align = val(ppr, "jc").map(str::to_string);
            out.bidi = child(ppr, "bidi").is_some();
            out.rule = child(ppr, "pBdr").is_some_and(|b| child(b, "bottom").is_some());
            out.section = child(ppr, "sectPr").is_some();
            out.page_break = child(ppr, "pageBreakBefore").is_some();
            if let Some(spacing) = child(ppr, "spacing") {
                out.before = spacing.attribute((W, "before")).map(|v| v.parse().unwrap());
                out.after = spacing.attribute((W, "after")).map(|v| v.parse().unwrap());
                if spacing.attribute((W, "lineRule")) == Some("exact") {
                    out.line_exact = spacing.attribute((W, "line")).map(|v| v.parse().unwrap());
                }
                if spacing.attribute((W, "lineRule")) == Some("auto") {
                    out.line_auto = spacing.attribute((W, "line")).map(|v| v.parse().unwrap());
                }
            }
            if let Some(tabs) = child(ppr, "tabs") {
                out.tabs = tabs
                    .children()
                    .filter(Node::is_element)
                    .map(|t| {
                        (
                            t.attribute((W, "val")).unwrap().to_string(),
                            t.attribute((W, "pos")).unwrap().parse().unwrap(),
                        )
                    })
                    .collect();
            }
        }
        let read_run = |r: Node, link: Option<String>| {
            let mut run = Run {
                link,
                ..Run::default()
            };
            for c in r.children().filter(Node::is_element) {
                match c.tag_name().name() {
                    "rPr" => {
                        run.bold = child(c, "b").is_some();
                        assert_eq!(
                            run.bold,
                            child(c, "bCs").is_some(),
                            "bold needs its complex-script twin"
                        );
                        run.italic = child(c, "i").is_some();
                        run.underline = child(c, "u").is_some();
                        run.strike = child(c, "strike").is_some();
                        run.rtl = child(c, "rtl").is_some();
                        run.color = val(c, "color").map(str::to_string);
                        run.font = child(c, "rFonts")
                            .and_then(|f| f.attribute((W, "ascii")))
                            .map(str::to_string);
                        run.size = val(c, "sz").map(|v| v.parse().unwrap());
                        assert_eq!(run.size, val(c, "szCs").map(|v| v.parse().unwrap()));
                        run.shade = child(c, "shd")
                            .and_then(|f| f.attribute((W, "fill")))
                            .map(str::to_string);
                        run.style = val(c, "rStyle").map(str::to_string);
                    }
                    "t" => {
                        let t = c.text().unwrap_or("");
                        if c.attribute(("http://www.w3.org/XML/1998/namespace", "space"))
                            != Some("preserve")
                        {
                            assert_eq!(t, t.trim(), "whitespace needs xml:space");
                        }
                        run.text.push_str(t);
                    }
                    "br" if c.attribute((W, "type")) == Some("page") => {
                        panic!("a page break is a paragraph property, not a run")
                    }
                    "br" => run.text.push('\n'),
                    "tab" => run.text.push('\t'),
                    "drawing" => {
                        assert!(run.picture.is_none(), "two pictures in one run");
                        run.picture = Some(Picture::read(c, rels));
                    }
                    "commentReference" => {}
                    other => panic!("unexpected <w:{other}> in a run"),
                }
            }
            run
        };
        for c in p.children().filter(Node::is_element) {
            match c.tag_name().name() {
                "pPr" | "commentRangeStart" | "commentRangeEnd" => {}
                "r" => out.runs.push(read_run(c, None)),
                "hyperlink" => {
                    let target = rels[c.attribute((R, "id")).unwrap()].1.clone();
                    for r in c.children().filter(Node::is_element) {
                        match r.tag_name().name() {
                            "r" => out.runs.push(read_run(r, Some(target.clone()))),
                            "commentRangeStart" | "commentRangeEnd" => {}
                            other => panic!("unexpected <w:{other}> in a hyperlink"),
                        }
                    }
                }
                other => panic!("unexpected <w:{other}> in a paragraph"),
            }
        }
        out
    }

    fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

fn paragraphs(blocks: Vec<Block>) -> Vec<P> {
    Package::of(&Document::from_blocks(blocks)).paragraphs()
}

fn plain() -> InlineAttrs {
    InlineAttrs::default()
}

fn link(url: &str) -> InlineAttrs {
    InlineAttrs {
        link: Some(url.to_string()),
        ..plain()
    }
}

// ----- the package ------------------------------------------------------------------------

#[test]
fn package_parts_and_order() {
    let doc = Document::from_blocks(vec![Block::paragraph("Hello")]);
    let bytes = to_docx(&ExportSource::single("T", &doc), &DocxOptions::default());
    assert_eq!(&bytes[..4], b"PK\x03\x04");
    // The first entry is the content types, as packages conventionally start.
    assert_eq!(
        &bytes[30..30 + parts::CONTENT_TYPES.len()],
        parts::CONTENT_TYPES.as_bytes()
    );
    let package = unzip(&bytes);
    package.check();
    assert!(package.media.is_empty());
    let names: Vec<&str> = package.parts.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        vec![
            "[Content_Types].xml",
            "_rels/.rels",
            "docProps/app.xml",
            "docProps/core.xml",
            "word/_rels/document.xml.rels",
            "word/document.xml",
            "word/footer1.xml",
            "word/numbering.xml",
            "word/settings.xml",
            "word/styles.xml",
        ]
    );
    // Without the footer the part, its content type and its relationship go.
    let o = DocxOptions {
        page_numbers: false,
        ..Default::default()
    };
    let package = Package::new(&ExportSource::single("T", &doc), &o);
    assert!(!package.has(parts::FOOTER));
    assert!(!package.part(parts::CONTENT_TYPES).contains("footer"));
    assert!(!package.part(parts::DOCUMENT_RELS).contains("footer"));
    assert!(!package.part(parts::DOCUMENT).contains("footerReference"));
}

#[test]
fn output_is_deterministic() {
    let doc = Document::from_blocks(vec![
        Block::paragraph("Same"),
        Block::with_text(BlockKind::NumberedItem, "x"),
    ]);
    let o = DocxOptions {
        created: 1_794_391_505_000,
        modified: 1_794_391_505_000,
        ..Default::default()
    };
    let source = ExportSource::single("T", &doc);
    assert_eq!(to_docx(&source, &o), to_docx(&source, &o));
}

#[test]
fn core_properties() {
    let doc = Document::new();
    let o = DocxOptions {
        author: " Ada <Lovelace> & Co ".into(),
        created: 0,
        modified: 1_794_391_505_999,
        ..Default::default()
    };
    let package = Package::new(
        &ExportSource::single("Fish & <Chips>\u{0} \"quoted\"", &doc),
        &o,
    );
    let core = roxmltree::Document::parse(package.part(parts::CORE)).unwrap();
    let get = |name: &str| {
        core.descendants()
            .find(|n| n.tag_name().name() == name)
            .and_then(|n| n.text())
            .unwrap_or("")
            .to_string()
    };
    assert_eq!(get("title"), "Fish & <Chips> \"quoted\"");
    assert_eq!(get("creator"), "Ada <Lovelace> & Co");
    assert_eq!(get("lastModifiedBy"), "Ada <Lovelace> & Co");
    assert_eq!(get("created"), "1970-01-01T00:00:00Z");
    assert_eq!(get("modified"), "2026-11-11T10:05:05Z");
    assert!(
        package
            .part(parts::APP)
            .contains("<Application>Inner Word</Application>")
    );
    assert!(package.part(parts::SETTINGS).contains("compatibilityMode"));
}

#[test]
fn styles_follow_the_typography() {
    let settings = DocumentSettings {
        typography: Typography {
            body_font: "Iowan \"Old\" Style".into(),
            base_size: 12.0,
            line_height: 1.5,
            paragraph_spacing: 6.0,
        },
        ..Default::default()
    };
    let doc = Document::from_blocks(vec![Block::paragraph("x")]).with_settings(settings);
    let package = Package::of(&doc);
    let styles = roxmltree::Document::parse(package.part(parts::STYLES)).unwrap();
    let style = |id: &str| {
        styles
            .descendants()
            .find(|n| n.has_tag_name((W, "style")) && n.attribute((W, "styleId")) == Some(id))
            .unwrap_or_else(|| panic!("no style {id}"))
    };
    let normal = style("Normal");
    assert_eq!(normal.attribute((W, "default")), Some("1"));
    let rpr = child(normal, "rPr").unwrap();
    assert_eq!(
        child(rpr, "rFonts").unwrap().attribute((W, "ascii")),
        Some("Iowan \"Old\" Style")
    );
    assert_eq!(val(rpr, "sz"), Some("24"));
    let spacing = child(child(normal, "pPr").unwrap(), "spacing").unwrap();
    assert_eq!(spacing.attribute((W, "after")), Some("120"));
    assert_eq!(spacing.attribute((W, "line")), Some("300"));
    assert_eq!(spacing.attribute((W, "lineRule")), Some("auto"));
    // Headings: built-in names, outline levels, the typography's sizes.
    let t = &doc.settings().typography;
    for level in 1..=6u8 {
        let h = style(&format!("Heading{level}"));
        assert_eq!(val(h, "name"), Some(format!("heading {level}").as_str()));
        assert_eq!(val(h, "basedOn"), Some("Normal"));
        let size = (t.size_for(&BlockKind::heading(level)) * 2.0) as u32;
        assert_eq!(
            val(child(h, "rPr").unwrap(), "sz"),
            Some(size.to_string().as_str())
        );
        assert_eq!(
            val(child(h, "pPr").unwrap(), "outlineLvl"),
            Some((level - 1).to_string().as_str())
        );
    }
    assert_eq!(val(style("Heading1"), "name"), Some("heading 1"));
    for id in [
        "Quote",
        "Code",
        "ListParagraph",
        "Hyperlink",
        "Footer",
        "CommentReference",
        "CommentText",
    ] {
        style(id);
    }
    let code = child(style("Code"), "rPr").unwrap();
    assert_eq!(
        child(code, "rFonts").unwrap().attribute((W, "ascii")),
        Some("Menlo")
    );
    assert_eq!(val(code, "sz"), Some("22"));
    assert!(child(child(style("Code"), "pPr").unwrap(), "shd").is_some());
    assert_eq!(style("Hyperlink").attribute((W, "type")), Some("character"));
}

#[test]
fn text_scale_scales_text_but_not_the_page() {
    let doc = Document::from_blocks(vec![Block::paragraph("x").with_text_size(Some(34.0))]);
    let o = DocxOptions {
        text_scale: 12.0 / 17.0,
        ..Default::default()
    };
    let package = Package::new(&ExportSource::single("T", &doc), &o);
    assert!(package.part(parts::STYLES).contains("<w:sz w:val=\"24\"/>"));
    assert_eq!(package.paragraphs()[0].runs[0].size, Some(48));
    assert_eq!(package.sections()[0].0, 11906);
}

// ----- blocks -----------------------------------------------------------------------------

#[test]
fn headings_paragraphs_quotes_and_code() {
    let ps = paragraphs(vec![
        Block::with_text(BlockKind::heading(1), "One"),
        Block::with_text(BlockKind::heading(6), "Six"),
        Block::paragraph("Body"),
        Block::paragraph(""),
        Block::with_text(BlockKind::Quote, "Wise\nwords"),
        Block::with_text(
            BlockKind::CodeBlock {
                language: Some("rust".into()),
            },
            "fn main() {\n\tlet x  =  1;\n}\n",
        ),
    ]);
    let styles: Vec<&str> = ps.iter().map(|p| p.style.as_str()).collect();
    assert_eq!(
        styles,
        vec!["Heading1", "Heading6", "", "", "Quote", "Code"]
    );
    assert_eq!(ps[0].text(), "One");
    assert_eq!(ps[2].text(), "Body");
    // Empty paragraphs are kept: they are the writer's spacing.
    assert!(ps[3].runs.is_empty());
    assert_eq!(ps[4].text(), "Wise\nwords");
    // Code keeps every space, tab and line break, in one paragraph.
    assert_eq!(ps[5].text(), "fn main() {\n\tlet x  =  1;\n}\n");
    assert!(ps[5].runs.iter().all(|r| r.font.is_none() && !r.bold));
}

#[test]
fn lists_use_numbering_with_levels() {
    let ps = paragraphs(vec![
        Block::with_text(BlockKind::BulletItem, "a"),
        Block::with_text(BlockKind::BulletItem, "b").with_indent(1),
        Block::with_text(BlockKind::BulletItem, "c").with_indent(8),
        Block::with_text(BlockKind::NumberedItem, "one"),
        Block::with_text(BlockKind::NumberedItem, "two"),
        Block::with_text(BlockKind::NumberedItem, "nested one").with_indent(1),
        Block::with_text(BlockKind::NumberedItem, "nested two").with_indent(1),
        Block::with_text(BlockKind::NumberedItem, "three"),
        Block::with_text(BlockKind::NumberedItem, "nested again").with_indent(1),
    ]);
    assert!(ps.iter().all(|p| p.style == "ListParagraph"));
    assert_eq!(ps[0].num, Some((1, 0)));
    assert_eq!(ps[1].num, Some((1, 1)));
    assert_eq!(ps[2].num, Some((1, 8)));
    // One numbering instance for the whole numbered list: readers restart
    // a nested level after an item of the outer one.
    assert_eq!(ps[3].num, Some((2, 0)));
    assert_eq!(ps[4].num, Some((2, 0)));
    assert_eq!(ps[5].num, Some((2, 1)));
    assert_eq!(ps[6].num, Some((2, 1)));
    assert_eq!(ps[7].num, Some((2, 0)));
    assert_eq!(ps[8].num, Some((2, 1)));
}

#[test]
fn numbering_restarts_for_each_separate_list() {
    let doc = Document::from_blocks(vec![
        Block::with_text(BlockKind::NumberedItem, "1"),
        Block::with_text(BlockKind::NumberedItem, "2"),
        Block::paragraph("between"),
        Block::with_text(BlockKind::NumberedItem, "1 again"),
        Block::with_text(BlockKind::NumberedItem, "nested").with_indent(1),
        Block::with_text(BlockKind::BulletItem, "bullet at the nested level").with_indent(1),
        Block::with_text(BlockKind::NumberedItem, "nested, restarted").with_indent(1),
        Block::paragraph("child paragraph").with_indent(1),
        Block::with_text(BlockKind::NumberedItem, "2 again"),
    ]);
    // What the document says the numbers are.
    let expected = vec![
        Some(1),
        Some(2),
        None,
        Some(1),
        Some(1),
        None,
        Some(1),
        None,
        Some(2),
    ];
    assert_eq!(ordinals(&doc), expected);
    let package = Package::of(&doc);
    let ps = package.paragraphs();
    let nums: Vec<Option<(u32, u32)>> = ps.iter().map(|p| p.num).collect();
    // Instance 1 is the bullets. The second list restarts in instance 3
    // and its nested list rides along; the nested list after the bullet
    // has nothing that restarts it and takes instance 4.
    assert_eq!(
        nums,
        vec![
            Some((2, 0)),
            Some((2, 0)),
            None,
            Some((3, 0)),
            Some((3, 1)),
            Some((1, 1)),
            Some((4, 1)),
            None,
            Some((3, 0))
        ]
    );
    for reader in [Reader::Word, Reader::LibreOffice, Reader::QuickLook] {
        assert_eq!(package.shown_numbers(reader), expected, "{reader:?}");
    }
    let numbering = package.numbering();
    assert_eq!(numbering.nums.len(), 4);
    // The bullet instance has no overrides; every numbered instance
    // restarts all nine levels at 1.
    assert!(numbering.nums[&1].1.is_empty());
    for id in 2..=4 {
        let (_, starts) = &numbering.nums[&id];
        assert_eq!(starts.len(), 9);
        assert!(starts.values().all(|s| *s == 1));
    }
    let xml = roxmltree::Document::parse(package.part(parts::NUMBERING)).unwrap();
    let abstracts: Vec<Node> = xml
        .descendants()
        .filter(|n| n.has_tag_name((W, "abstractNum")))
        .collect();
    assert_eq!(abstracts.len(), 4);
    for (i, a) in abstracts.iter().enumerate() {
        let format = if i == 0 { "bullet" } else { "decimal" };
        let levels: Vec<Node> = a
            .children()
            .filter(|n| n.has_tag_name((W, "lvl")))
            .collect();
        assert_eq!(levels.len(), 9);
        assert!(
            levels
                .iter()
                .all(|l| val(*l, "numFmt") == Some(format) && val(*l, "start") == Some("1"))
        );
        // Deeper levels are indented further.
        let lefts: Vec<i32> = levels
            .iter()
            .map(|l| {
                child(child(*l, "pPr").unwrap(), "ind")
                    .unwrap()
                    .attribute((W, "left"))
                    .unwrap()
                    .parse()
                    .unwrap()
            })
            .collect();
        assert!(lefts.windows(2).all(|w| w[1] > w[0]));
    }
    assert_eq!(
        val(
            abstracts[1]
                .children()
                .find(|n| n.has_tag_name((W, "lvl")))
                .unwrap(),
            "lvlText"
        ),
        Some("%1.")
    );
    // All definitions come before all instances, as the schema requires.
    let xml = package.part(parts::NUMBERING);
    assert!(xml.rfind("<w:abstractNum ").unwrap() < xml.find("<w:num ").unwrap());
    // The paragraph nested in the list is indented one level (24 pt).
    assert_eq!(ps[7].left, Some(480));
}

/// A document of `lists` separate two-item numbered lists.
fn many_lists(lists: usize) -> Document {
    let mut blocks = Vec::new();
    for i in 0..lists {
        blocks.push(Block::paragraph(&format!("List {i}")));
        blocks.push(Block::with_text(BlockKind::NumberedItem, "first"));
        blocks.push(Block::with_text(BlockKind::NumberedItem, "nested").with_indent(1));
        blocks.push(Block::with_text(BlockKind::NumberedItem, "second"));
    }
    Document::from_blocks(blocks)
}

#[test]
fn list_definitions_and_instances_stay_inside_words_limits() {
    // Word addresses 2,046 numbering instances. However many lists a
    // document has, the export writes at most 1,001 instances (one for
    // the bullets) over at most 129 definitions.
    for (lists, instances, definitions) in [
        (1, 2, 2),
        (127, 128, 128),
        (128, 129, 129),
        (129, 130, 129),
        (1000, 1001, 129),
        (2500, 1001, 129),
    ] {
        let doc = many_lists(lists);
        let package = Package::of(&doc);
        package.check();
        let numbering = package.numbering();
        assert_eq!(numbering.nums.len(), instances, "{lists} lists");
        assert_eq!(numbering.bullet.len(), definitions, "{lists} lists");
        // Every reader that honours start overrides shows the document's
        // numbers, also past the limit, where the numbers are text.
        let expected = ordinals(&doc);
        assert_eq!(package.shown_numbers(Reader::Word), expected);
        assert_eq!(package.shown_numbers(Reader::LibreOffice), expected);
        // Quick Look ignores overrides; it is right while every list has
        // a definition of its own.
        assert_eq!(
            package.shown_numbers(Reader::QuickLook) == expected,
            lists <= 128,
            "{lists} lists"
        );
        let ps = package.paragraphs();
        let literal = ps
            .iter()
            .filter(|p| p.num.is_none() && p.style == "ListParagraph")
            .count();
        assert_eq!(literal, lists.saturating_sub(1000) * 3, "{lists} lists");
        if lists > 1000 {
            // A list past the limit: the number is text in the gutter of
            // a hanging indent, at the indent of a real list item.
            let p = &ps[ps.len() - 3..];
            // The number ends at a right tab stop 7 pt before the text,
            // as a real list number does.
            assert_eq!(p[0].text(), "\t1.\tfirst");
            assert_eq!((p[0].left, p[0].hanging), (Some(520), Some(520)));
            assert_eq!(
                p[0].tabs,
                vec![("right".to_string(), 380), ("left".to_string(), 520)]
            );
            assert_eq!(p[0].runs[0].color.as_deref(), Some("6B645B"));
            assert_eq!(p[1].text(), "\t1.\tnested");
            assert_eq!((p[1].left, p[1].hanging), (Some(1000), Some(520)));
            assert_eq!(
                p[1].tabs,
                vec![("right".to_string(), 860), ("left".to_string(), 1000)]
            );
            assert_eq!(p[2].text(), "\t2.\tsecond");
        }
    }
}

#[test]
fn random_lists_show_the_documents_numbers_in_every_reader() {
    let seeds: u64 = std::env::var("INNERWORD_EXPORT_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(400)
        .min(20_000);
    for seed in 1..=seeds {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let depth = 1 + rng.below(5);
        let len = 1 + rng.below(80);
        let mut indent = 0usize;
        let blocks: Vec<Block> = (0..len)
            .map(|i| {
                // Mostly small steps in depth, as real lists have.
                indent = match rng.below(6) {
                    0 => rng.below(depth),
                    1 => (indent + 1).min(depth - 1),
                    2 => indent.saturating_sub(1),
                    _ => indent,
                };
                let kind = match rng.below(10) {
                    0 => BlockKind::BulletItem,
                    1 => BlockKind::Paragraph,
                    2 if rng.chance(30) => BlockKind::TodoItem { checked: false },
                    3 if rng.chance(20) => BlockKind::heading(2),
                    _ => BlockKind::NumberedItem,
                };
                Block::with_text(kind, &format!("block {i}")).with_indent(indent as u8)
            })
            .collect();
        let doc = Document::from_blocks(blocks);
        let package = Package::of(&doc);
        let expected = ordinals(&doc);
        for reader in [Reader::Word, Reader::LibreOffice, Reader::QuickLook] {
            assert_eq!(
                package.shown_numbers(reader),
                expected,
                "seed {seed}, {reader:?}"
            );
        }
        // Never more instances than numbered items start at 1.
        let restarts = expected.iter().filter(|n| **n == Some(1)).count();
        assert!(
            package.numbering().nums.len() <= restarts + 1,
            "seed {seed}"
        );
    }
}

#[test]
fn numbering_continues_correctly_across_the_parts_of_a_collection() {
    let chapter = || {
        Document::from_blocks(vec![
            Block::with_text(BlockKind::heading(1), "Chapter"),
            Block::with_text(BlockKind::NumberedItem, "a"),
            Block::with_text(BlockKind::NumberedItem, "b").with_indent(1),
            Block::with_text(BlockKind::NumberedItem, "c"),
        ])
    };
    let (one, two) = (chapter(), chapter());
    let source = ExportSource::collection("Book", [("Chapter", &one), ("Chapter", &two)]);
    let package = Package::new(&source, &DocxOptions::default());
    package.check();
    let expected = [None, Some(1), Some(1), Some(2)].repeat(2);
    for reader in [Reader::Word, Reader::LibreOffice, Reader::QuickLook] {
        assert_eq!(package.shown_numbers(reader), expected, "{reader:?}");
    }
    assert_eq!(package.numbering().nums.len(), 3);
}

#[test]
fn todos_have_ballot_boxes() {
    let ps = paragraphs(vec![
        Block::with_text(BlockKind::TodoItem { checked: false }, "open"),
        Block::with_text(BlockKind::TodoItem { checked: true }, "done").with_indent(1),
        Block::new(BlockKind::TodoItem { checked: false }),
    ]);
    assert_eq!(ps[0].text(), "\u{2610}\topen");
    assert_eq!(ps[1].text(), "\u{2611}\tdone");
    assert_eq!(ps[2].text(), "\u{2610}\t");
    assert_eq!(ps[0].style, "ListParagraph");
    assert_eq!(ps[0].num, None);
    // Like list items: 26 pt for the marker, 24 pt more per level.
    assert_eq!((ps[0].left, ps[0].hanging), (Some(520), Some(520)));
    assert_eq!((ps[1].left, ps[1].hanging), (Some(1000), Some(520)));
    // As in the editor: an open box is muted; a finished to-do has an
    // accent box and faint, struck text.
    assert_eq!(ps[0].runs[0].color.as_deref(), Some("6B645B"));
    assert!(!ps[0].runs[1].strike && ps[0].runs[1].color.is_none());
    assert_eq!(ps[1].runs[0].color.as_deref(), Some("B0503A"));
    assert!(!ps[1].runs[0].strike);
    assert!(ps[1].runs[1].strike);
    assert_eq!(ps[1].runs[1].color.as_deref(), Some("A0988D"));
}

/// The spacing, indents and colours of the app's page view (see
/// `crates/innerword-editor/src/layout/style.rs`), for the default
/// typography: 17 pt Charter, line height 1.6 (a 27 pt line), 12 pt
/// between paragraphs.
#[test]
fn spacing_and_colours_follow_the_page_view() {
    let doc = Document::from_blocks(vec![
        Block::with_text(BlockKind::BulletItem, "a"),
        Block::with_text(BlockKind::NumberedItem, "b").with_indent(1),
        Block::with_text(BlockKind::TodoItem { checked: false }, "c"),
        Block::paragraph("after the list"),
        Block::with_text(BlockKind::Quote, "q1"),
        Block::with_text(BlockKind::Quote, "q2"),
        Block::new(BlockKind::Divider),
        Block::with_text(BlockKind::code(), "code").with_indent(1),
        Block::with_text(BlockKind::BulletItem, "last block"),
    ]);
    let package = Package::of(&doc);
    package.check();
    let ps = package.paragraphs();
    // Neighbouring list items of any kind keep the style's small gap; the
    // last one is followed by a paragraph's space.
    assert_eq!(ps[0].after, None);
    assert_eq!(ps[1].after, None);
    assert_eq!(ps[2].after, Some(240));
    assert_eq!(ps[8].after, Some(240));
    // Two quotes in a row are half a paragraph's space apart.
    assert_eq!(ps[4].after, Some(120));
    assert_eq!(ps[5].after, None);
    // The divider is a row of 0.6 lines (16 pt) with the rule in its
    // middle: 8 pt above the rule, 8 pt and a paragraph's space below.
    assert!(ps[6].rule);
    assert_eq!(ps[6].line_exact, Some(160));
    assert_eq!(ps[6].after, Some(160 + 240));
    // An indented code block: one level, plus the room its panel needs
    // to stay inside the column (14 pt padding and the border).
    assert_eq!(ps[7].left, Some(480 + 290));

    let styles = roxmltree::Document::parse(package.part(parts::STYLES)).unwrap();
    let style = |id: &str| {
        styles
            .descendants()
            .find(|n| n.has_tag_name((W, "style")) && n.attribute((W, "styleId")) == Some(id))
            .unwrap()
    };
    let spacing = |id: &str, name: &str| -> Option<i32> {
        child(child(style(id), "pPr")?, "spacing")?
            .attribute((W, name))
            .map(|v| v.parse().unwrap())
    };
    // Body: a 27 pt line of 17 pt Charter, whose own line is 1.2202 times
    // its size: 27 / (17 * 1.2202) * 240.
    assert_eq!(spacing("Normal", "line"), Some(312));
    assert_eq!(spacing("Normal", "after"), Some(240));
    // Headings: space above and below in body lines (0.9 and 0.5 of 27 pt
    // for level 1, 0.6 and 0.3 from level 4), and a line of at most 1.3.
    assert_eq!(spacing("Heading1", "before"), Some(480));
    assert_eq!(spacing("Heading1", "after"), Some(280));
    assert_eq!(spacing("Heading1", "line"), Some(255));
    assert_eq!(spacing("Heading2", "before"), Some(480));
    assert_eq!(spacing("Heading2", "after"), Some(180));
    assert_eq!(spacing("Heading3", "before"), Some(400));
    assert_eq!(spacing("Heading3", "after"), Some(160));
    assert_eq!(spacing("Heading6", "before"), Some(320));
    assert_eq!(spacing("Heading6", "after"), Some(160));
    // List items: a third of the paragraph spacing.
    assert_eq!(spacing("ListParagraph", "after"), Some(80));
    // Quote: muted text; a 3 pt bar that starts 1 pt in, text at 20 pt.
    let quote = style("Quote");
    assert_eq!(val(child(quote, "rPr").unwrap(), "color"), Some("6B645B"));
    let quote_ppr = child(quote, "pPr").unwrap();
    let bar = child(child(quote_ppr, "pBdr").unwrap(), "left").unwrap();
    assert_eq!(bar.attribute((W, "sz")), Some("24"));
    assert_eq!(bar.attribute((W, "space")), Some("16"));
    assert_eq!(bar.attribute((W, "color")), Some("CDC5B8"));
    assert_eq!(
        child(quote_ppr, "ind").unwrap().attribute((W, "left")),
        Some("400")
    );
    // Code: a panel in the hover colour with 14 pt padding at the sides
    // and 10 pt above and below, 4 pt clear of its neighbours, kept
    // inside the column; 15 pt Menlo on a 24 pt line.
    let code_ppr = child(style("Code"), "pPr").unwrap();
    let borders = child(code_ppr, "pBdr").unwrap();
    for (side, space) in [
        ("top", "10"),
        ("left", "14"),
        ("bottom", "10"),
        ("right", "14"),
    ] {
        let b = child(borders, side).unwrap();
        assert_eq!(b.attribute((W, "space")), Some(space), "{side}");
        assert_eq!(b.attribute((W, "color")), Some("EEEAE3"), "{side}");
    }
    assert_eq!(
        child(code_ppr, "shd").unwrap().attribute((W, "fill")),
        Some("EEEAE3")
    );
    let ind = child(code_ppr, "ind").unwrap();
    assert_eq!(ind.attribute((W, "left")), Some("290"));
    assert_eq!(ind.attribute((W, "right")), Some("290"));
    assert_eq!(spacing("Code", "before"), Some(80));
    assert_eq!(spacing("Code", "after"), Some(320));
    assert_eq!(spacing("Code", "line"), Some(330));
    // Links are in the accent colour, the page number is small and faint.
    assert_eq!(
        val(child(style("Hyperlink"), "rPr").unwrap(), "color"),
        Some("B0503A")
    );
    let footer = child(style("Footer"), "rPr").unwrap();
    assert_eq!(val(footer, "color"), Some("A0988D"));
    assert_eq!(val(footer, "sz"), Some("22"));

    // List markers: bullets centred in the 26 pt gutter, numbers flush
    // right 7 pt before the text, both muted.
    let numbering = roxmltree::Document::parse(package.part(parts::NUMBERING)).unwrap();
    let levels: Vec<Node> = numbering
        .descendants()
        .filter(|n| n.has_tag_name((W, "lvl")))
        .collect();
    assert_eq!(levels.len(), 18);
    for (i, l) in levels.iter().enumerate() {
        let bullet = i < 9;
        let level = (i % 9) as i32;
        assert_eq!(
            val(*l, "lvlJc"),
            Some(if bullet { "center" } else { "right" })
        );
        let ind = child(child(*l, "pPr").unwrap(), "ind").unwrap();
        assert_eq!(
            ind.attribute((W, "left")),
            Some((520 + 480 * level).to_string().as_str())
        );
        assert_eq!(
            ind.attribute((W, "hanging")),
            Some(if bullet { "260" } else { "140" })
        );
        assert_eq!(val(child(*l, "rPr").unwrap(), "color"), Some("6B645B"));
    }
}

#[test]
fn space_before_and_after_add_up_and_nothing_stands_above_the_first_line() {
    // The editor adds the space after a block and the space before the
    // next one. Word and LibreOffice only do that with this setting.
    let doc = Document::from_blocks(vec![
        Block::with_text(BlockKind::heading(1), "Title"),
        Block::paragraph("text"),
        Block::with_text(BlockKind::heading(2), "Section"),
        Block::new(BlockKind::PageBreak),
        Block::with_text(BlockKind::heading(2), "After a break"),
    ]);
    let package = Package::of(&doc);
    package.check();
    let settings = roxmltree::Document::parse(package.part(parts::SETTINGS)).unwrap();
    let compat = settings
        .descendants()
        .find(|n| n.has_tag_name((W, "compat")))
        .unwrap();
    assert!(child(compat, "doNotUseHTMLParagraphAutoSpacing").is_some());
    // The heading that opens the document has no space above it, nor has
    // the one after the page break; other headings keep the style's.
    let ps = package.paragraphs();
    assert_eq!(ps[0].before, Some(0));
    assert_eq!(ps[1].before, None);
    assert_eq!(ps[2].before, None);
    assert_eq!((ps[3].page_break, ps[3].before), (true, Some(0)));
    // So does a code block, and the first heading of every part of a
    // collection, including a title written for it.
    let code = Document::from_blocks(vec![Block::with_text(BlockKind::code(), "x")]);
    assert_eq!(Package::of(&code).paragraphs()[0].before, Some(0));
    let plain = Document::from_blocks(vec![Block::paragraph("x")]);
    assert_eq!(Package::of(&plain).paragraphs()[0].before, None);
    let source = ExportSource::collection("Book", [("One", &doc), ("Two", &plain)]);
    let options = DocxOptions {
        part_titles: PartTitles::Always,
        ..Default::default()
    };
    let ps = Package::new(&source, &options).paragraphs();
    let firsts: Vec<(String, Option<i32>)> = ps
        .iter()
        .filter(|p| p.text() == "One" || p.text() == "Two" || p.text() == "Title")
        .map(|p| (p.text(), p.before))
        .collect();
    assert_eq!(
        firsts,
        vec![
            ("One".to_string(), Some(0)),
            ("Title".to_string(), None),
            ("Two".to_string(), Some(0))
        ]
    );
}

#[test]
fn a_bottom_margin_too_small_for_the_page_number_has_none() {
    let with_bottom = |bottom: f32| {
        let settings = DocumentSettings {
            page: PageSetup {
                margins: Margins {
                    top: 72.0,
                    right: 72.0,
                    bottom,
                    left: 72.0,
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let doc = Document::from_blocks(vec![Block::paragraph("x")]).with_settings(settings);
        let package = Package::of(&doc);
        package.check();
        package.sections()[0].7
    };
    assert!(with_bottom(72.0));
    assert!(with_bottom(23.0));
    assert!(!with_bottom(22.0));
}

#[test]
fn dividers_and_page_breaks() {
    let ps = paragraphs(vec![
        Block::new(BlockKind::Divider),
        Block::paragraph("one"),
        Block::new(BlockKind::PageBreak),
        Block::paragraph("two"),
        Block::new(BlockKind::PageBreak),
        Block::new(BlockKind::PageBreak),
        Block::with_text(BlockKind::heading(1), "three"),
        Block::new(BlockKind::Divider),
        Block::new(BlockKind::PageBreak),
    ]);
    assert_eq!(ps.len(), 7);
    assert!(ps[0].rule && ps[0].runs.is_empty());
    assert!(!ps[1].rule);
    // The page break is a property of the next paragraph.
    assert!(ps[2].page_break && ps[2].text() == "two");
    // Two in a row: an empty page.
    assert!(ps[3].page_break && ps[3].text().is_empty());
    assert!(ps[4].page_break && ps[4].style == "Heading1");
    assert!(ps[5].rule);
    // A trailing page break stands alone.
    assert!(ps[6].page_break && ps[6].runs.is_empty());
    // Void blocks only.
    let ps = paragraphs(vec![Block::new(BlockKind::PageBreak)]);
    assert_eq!(ps.len(), 1);
    assert!(ps[0].page_break);
}

#[test]
fn alignment_and_indent() {
    let ps = paragraphs(vec![
        Block::paragraph("left"),
        Block::paragraph("center").with_alignment(Alignment::Center),
        Block::paragraph("right").with_alignment(Alignment::Right),
        Block::paragraph("justify").with_alignment(Alignment::Justify),
        Block::paragraph("in").with_indent(2),
        Block::with_text(BlockKind::Quote, "quote in").with_indent(1),
        Block::with_text(BlockKind::heading(2), "centred heading")
            .with_alignment(Alignment::Center),
    ]);
    let aligns: Vec<Option<&str>> = ps.iter().map(|p| p.align.as_deref()).collect();
    assert_eq!(
        aligns,
        vec![
            None,
            Some("center"),
            Some("right"),
            Some("both"),
            None,
            None,
            Some("center")
        ]
    );
    assert_eq!(ps[4].left, Some(960));
    assert_eq!(ps[5].left, Some(880));
    assert_eq!(ps[0].left, None);
}

// ----- runs -------------------------------------------------------------------------------

#[test]
fn run_formatting() {
    let style = |s: InlineStyle| plain().with(s);
    let ps = paragraphs(vec![
        Block::new(BlockKind::Paragraph)
            .with_span("plain ", plain())
            .with_span("bold", style(InlineStyle::Bold))
            .with_span("italic", style(InlineStyle::Italic))
            .with_span("under", style(InlineStyle::Underline))
            .with_span("strike", style(InlineStyle::Strikethrough))
            .with_span("code", style(InlineStyle::Code))
            .with_span(
                "marked",
                InlineAttrs {
                    highlight: Some(Highlight::Yellow),
                    ..plain()
                },
            )
            .with_span(
                "red",
                InlineAttrs {
                    color: Some(Rgb::new(0xcc, 0x33, 0x00)),
                    ..plain()
                },
            )
            .with_span(
                "font",
                InlineAttrs {
                    font: Some("Georgia".into()),
                    ..plain()
                },
            ),
    ]);
    let r = &ps[0].runs;
    assert_eq!(r.len(), 9);
    assert_eq!(
        r[0],
        Run {
            text: "plain ".into(),
            ..Run::default()
        }
    );
    assert!(r[1].bold && !r[1].italic);
    assert!(r[2].italic);
    assert!(r[3].underline);
    assert!(r[4].strike);
    assert_eq!(r[5].font.as_deref(), Some("Menlo"));
    assert_eq!(r[5].shade.as_deref(), Some("EEEAE3"));
    assert_eq!(r[6].shade.as_deref(), Some("FFF176"));
    assert_eq!(r[7].color.as_deref(), Some("CC3300"));
    assert_eq!(r[8].font.as_deref(), Some("Georgia"));
    assert!(r.iter().all(|r| r.size.is_none()));
}

#[test]
fn every_attribute_at_once() {
    let all = InlineAttrs {
        bold: true,
        italic: true,
        underline: true,
        strikethrough: true,
        code: true,
        highlight: Some(Highlight::Purple),
        color: Some(Rgb::new(1, 2, 3)),
        font: Some("Charter".into()),
        link: Some("https://example.com/all".into()),
        ..plain()
    };
    let ps = paragraphs(vec![
        Block::new(BlockKind::heading(2))
            .with_span("every\nthing", all)
            .with_text_size(Some(20.0))
            .with_alignment(Alignment::Right)
            .with_indent(1),
    ]);
    assert_eq!(ps[0].style, "Heading2");
    assert_eq!(ps[0].align.as_deref(), Some("right"));
    assert_eq!(ps[0].left, Some(480));
    assert_eq!(
        ps[0].runs,
        vec![Run {
            text: "every\nthing".into(),
            bold: true,
            italic: true,
            underline: true,
            strike: true,
            rtl: false,
            color: Some("010203".into()),
            // Inline code wins the font; the highlight wins the shading.
            font: Some("Menlo".into()),
            size: Some(40),
            shade: Some("D9C5F0".into()),
            style: Some("Hyperlink".into()),
            link: Some("https://example.com/all".into()),
            picture: None,
        }]
    );
}

#[test]
fn block_text_size_is_on_every_run() {
    let ps = paragraphs(vec![
        Block::paragraph("big ")
            .with_span("bold", plain().with(InlineStyle::Bold))
            .with_text_size(Some(24.0)),
        Block::paragraph("normal"),
        Block::with_text(BlockKind::TodoItem { checked: false }, "small")
            .with_text_size(Some(10.0)),
    ]);
    assert!(ps[0].runs.iter().all(|r| r.size == Some(48)));
    assert!(ps[1].runs.iter().all(|r| r.size.is_none()));
    assert!(ps[2].runs.iter().all(|r| r.size == Some(20)));
}

#[test]
fn hyperlinks_go_through_relationships() {
    let package = Package::of(&Document::from_blocks(vec![
        Block::paragraph("See ")
            .with_span("this ", link("https://example.com/a?b=1&c=2"))
            .with_span(
                "bold part",
                InlineAttrs {
                    bold: true,
                    ..link("https://example.com/a?b=1&c=2")
                },
            )
            .with_span(" and ", plain())
            .with_span("that", link("my file <1>.txt"))
            .with_span("again", link("https://example.com/a?b=1&c=2"))
            .with_span("blank", link("   ")),
    ]));
    let ps = package.paragraphs();
    let links: Vec<Option<&str>> = ps[0].runs.iter().map(|r| r.link.as_deref()).collect();
    assert_eq!(
        links,
        vec![
            None,
            Some("https://example.com/a?b=1&c=2"),
            Some("https://example.com/a?b=1&c=2"),
            None,
            Some("my%20file%20%3C1%3E.txt"),
            Some("https://example.com/a?b=1&c=2"),
            None,
        ]
    );
    assert!(ps[0].runs[1].style.as_deref() == Some("Hyperlink") && ps[0].runs[2].bold);
    // One relationship per distinct target, all external.
    let rels = package.rels(parts::DOCUMENT_RELS);
    let hyper: Vec<_> = rels
        .values()
        .filter(|(t, _, _)| t.ends_with("/hyperlink"))
        .collect();
    assert_eq!(hyper.len(), 2);
    assert!(hyper.iter().all(|(_, _, external)| *external));
    // The two runs of the first link share one hyperlink element.
    assert_eq!(
        package
            .part(parts::DOCUMENT)
            .matches("<w:hyperlink ")
            .count(),
        3
    );
}

#[test]
fn right_to_left_text() {
    let ps = paragraphs(vec![
        Block::paragraph("שלום עולם"),
        Block::paragraph("Latin with עברית inside"),
        Block::paragraph("مرحبا").with_alignment(Alignment::Right),
        Block::paragraph("English").with_alignment(Alignment::Right),
    ]);
    assert!(ps[0].bidi && ps[0].runs.iter().all(|r| r.rtl));
    assert!(!ps[1].bidi);
    let dirs: Vec<(&str, bool)> = ps[1]
        .runs
        .iter()
        .map(|r| (r.text.as_str(), r.rtl))
        .collect();
    assert_eq!(
        dirs,
        vec![("Latin with ", false), ("עברית ", true), ("inside", false)]
    );
    // "Right" in a right-to-left paragraph is its leading edge.
    assert!(ps[2].bidi && ps[2].align.as_deref() == Some("left"));
    assert!(!ps[3].bidi && ps[3].align.as_deref() == Some("right"));
}

#[test]
fn hostile_text_is_escaped_and_cleaned() {
    let s = "<w:t>&amp; \"quotes\" 'single' ]]> <!-- --> 👨‍👩‍👧 \u{fffe}\u{ffff}*md* `x`";
    let ps = paragraphs(vec![
        Block::paragraph(s),
        Block::with_text(BlockKind::code(), "</w:t></w:r></w:p> & <script>"),
        Block::new(BlockKind::Paragraph).with_span(
            "x",
            InlineAttrs {
                font: Some("A\"<&>'B".into()),
                ..link("https://x.test/?q=\"<a>\"&r='b'")
            },
        ),
    ]);
    assert_eq!(
        ps[0].text(),
        "<w:t>&amp; \"quotes\" 'single' ]]> <!-- --> 👨‍👩‍👧 *md* `x`"
    );
    assert_eq!(ps[1].text(), "</w:t></w:r></w:p> & <script>");
    assert_eq!(ps[2].runs[0].font.as_deref(), Some("A\"<&>'B"));
    assert_eq!(
        ps[2].runs[0].link.as_deref(),
        Some("https://x.test/?q=%22%3Ca%3E%22&r='b'")
    );
}

#[test]
fn empty_documents() {
    let ps = Package::of(&Document::new()).paragraphs();
    assert_eq!(ps, vec![P::default()]);
    let package = Package::new(
        &ExportSource::collection("Empty", Vec::<(String, &Document)>::new()),
        &DocxOptions::default(),
    );
    assert_eq!(package.paragraphs().len(), 1);
    assert_eq!(package.sections().len(), 1);
}

// ----- page setup -------------------------------------------------------------------------

#[test]
fn section_properties_carry_the_page_setup() {
    // The default: A4 portrait with one-inch margins.
    let package = Package::of(&Document::from_blocks(vec![Block::paragraph("x")]));
    assert_eq!(
        package.sections(),
        vec![(
            11906,
            16838,
            "portrait".to_string(),
            1440,
            1440,
            1440,
            1440,
            true
        )]
    );

    let settings = DocumentSettings {
        page: PageSetup {
            paper: PaperSize::UsLetter,
            orientation: Orientation::Landscape,
            margins: Margins {
                top: 36.0,
                right: 54.0,
                bottom: 90.0,
                left: 108.0,
            },
        },
        ..Default::default()
    };
    let doc = Document::from_blocks(vec![Block::paragraph("x")]).with_settings(settings);
    let o = DocxOptions {
        page_numbers: false,
        ..Default::default()
    };
    let package = Package::new(&ExportSource::single("T", &doc), &o);
    assert_eq!(
        package.sections(),
        vec![(
            15840,
            12240,
            "landscape".to_string(),
            720,
            1080,
            1800,
            2160,
            false
        )]
    );

    let custom = DocumentSettings {
        page: PageSetup {
            paper: PaperSize::Custom {
                width: 360.0,
                height: 576.0,
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let doc = Document::from_blocks(vec![Block::paragraph("x")]).with_settings(custom);
    assert_eq!(Package::of(&doc).sections()[0].0, 7200);
    assert_eq!(Package::of(&doc).sections()[0].1, 11520);
}

#[test]
fn page_number_footer() {
    let package = Package::of(&Document::from_blocks(vec![Block::paragraph("x")]));
    let footer = package.part(parts::FOOTER);
    assert!(footer.contains("<w:instrText xml:space=\"preserve\"> PAGE </w:instrText>"));
    assert!(footer.contains("<w:jc w:val=\"center\"/>"));
    let rels = package.rels(parts::DOCUMENT_RELS);
    assert!(
        rels.values()
            .any(|(t, target, _)| t.ends_with("/footer") && target == "footer1.xml")
    );
}

// ----- collections ------------------------------------------------------------------------

/// What a reader resolves for every paragraph of the body: its text, then
/// space before, space after, line and line rule, the font and size of the
/// paragraph mark, and the font and size of every run. Direct formatting
/// wins over the paragraph style, which wins over the style it is based on.
fn resolved_look(package: &Package) -> Vec<(String, Vec<String>)> {
    let styles = roxmltree::Document::parse(package.part(parts::STYLES)).unwrap();
    let document = roxmltree::Document::parse(package.part(parts::DOCUMENT)).unwrap();
    let style = |id: &str| {
        styles
            .descendants()
            .find(|n| n.has_tag_name((W, "style")) && n.attribute((W, "styleId")) == Some(id))
            .unwrap_or_else(|| panic!("no style {id}"))
    };
    // The chain of property holders of a paragraph: itself, its style, the
    // styles that one is based on.
    let chain = |p: Node<'_, '_>| {
        let mut ids = Vec::new();
        let mut id = child(p, "pPr")
            .and_then(|ppr| val(ppr, "pStyle"))
            .unwrap_or("Normal")
            .to_string();
        loop {
            ids.push(id.clone());
            match val(style(&id), "basedOn") {
                Some(base) => id = base.to_string(),
                None => break,
            }
        }
        ids
    };
    let spacing = |p: Node<'_, '_>, ids: &[String], name: &str| {
        child(p, "pPr")
            .into_iter()
            .chain(ids.iter().filter_map(|id| child(style(id), "pPr")))
            .find_map(|ppr| child(ppr, "spacing")?.attribute((W, name)))
            .unwrap_or("-")
            .to_string()
    };
    let run_look = |rpr: Option<Node<'_, '_>>, ids: &[String]| {
        let holders: Vec<Node<'_, '_>> = rpr
            .into_iter()
            .chain(ids.iter().filter_map(|id| child(style(id), "rPr")))
            .collect();
        let font = holders
            .iter()
            .find_map(|h| child(*h, "rFonts")?.attribute((W, "ascii")))
            .unwrap();
        let size = holders.iter().find_map(|h| val(*h, "sz")).unwrap();
        format!("{font} {size}")
    };
    let body = document
        .descendants()
        .find(|n| n.has_tag_name((W, "body")))
        .unwrap();
    body.children()
        .filter(|n| n.has_tag_name((W, "p")))
        .map(|p| {
            let ids = chain(p);
            let mut look: Vec<String> = ["before", "after", "line", "lineRule"]
                .iter()
                .map(|name| format!("{name} {}", spacing(p, &ids, name)))
                .collect();
            look.push(format!(
                "mark {}",
                run_look(child(p, "pPr").and_then(|ppr| child(ppr, "rPr")), &ids)
            ));
            let mut text = String::new();
            for r in p.descendants().filter(|n| n.has_tag_name((W, "r"))) {
                let t: String = r
                    .children()
                    .filter(|n| n.has_tag_name((W, "t")))
                    .filter_map(|n| n.text())
                    .collect();
                // The comment reference mark has a size of its own.
                if child(r, "commentReference").is_some() {
                    continue;
                }
                look.push(format!("{t:?} {}", run_look(child(r, "rPr"), &ids)));
                text.push_str(&t);
            }
            (text, look)
        })
        .collect()
}

#[test]
fn every_document_of_a_collection_keeps_its_own_typography() {
    let every_kind = |name: &str| {
        Document::from_blocks(vec![
            Block::with_text(BlockKind::heading(1), name),
            Block::paragraph("Body text"),
            Block::paragraph("Larger").with_text_size(Some(30.0)),
            Block::with_text(BlockKind::heading(2), "Two"),
            Block::with_text(BlockKind::heading(3), "Three").with_text_size(Some(40.0)),
            Block::with_text(BlockKind::heading(6), "Six"),
            Block::with_text(BlockKind::BulletItem, "bullet"),
            Block::with_text(BlockKind::BulletItem, "bullet").with_indent(1),
            Block::with_text(BlockKind::NumberedItem, "number"),
            Block::with_text(BlockKind::NumberedItem, "number"),
            Block::with_text(BlockKind::todo(), "open"),
            Block::with_text(BlockKind::TodoItem { checked: true }, "done"),
            Block::with_text(BlockKind::Quote, "quote"),
            Block::with_text(BlockKind::Quote, "quote"),
            Block::with_text(BlockKind::code(), "code();\nmore();"),
            Block::new(BlockKind::Divider),
            Block::paragraph(""),
            Block::new(BlockKind::PageBreak),
            Block::new(BlockKind::PageBreak),
            Block::paragraph("See ")
                .with_span("the site", link("https://example.com"))
                .with_span(" and ", plain())
                .with_span(
                    "code",
                    InlineAttrs {
                        code: true,
                        ..plain()
                    },
                )
                .with_span(
                    " in Futura",
                    InlineAttrs {
                        font: Some("Futura".into()),
                        bold: true,
                        ..plain()
                    },
                ),
            Block::paragraph("Centred").with_alignment(Alignment::Center),
        ])
    };
    let own = DocumentSettings {
        typography: Typography {
            body_font: "Georgia".into(),
            base_size: 19.0,
            line_height: 1.7,
            paragraph_spacing: 14.0,
        },
        page: PageSetup {
            paper: PaperSize::UsLetter,
            ..Default::default()
        },
        ..Default::default()
    };
    let one = every_kind("Chapter One");
    let two = every_kind("Chapter Two").with_settings(own.clone());
    let three = every_kind("Chapter Three");
    let empty = Document::new().with_settings(own);
    let o = DocxOptions::default();

    let alone = |title: &str, doc: &Document| {
        resolved_look(&Package::new(&ExportSource::single(title, doc), &o))
    };
    let book = Package::new(
        &ExportSource::collection(
            "Book",
            [
                ("Chapter One", &one),
                ("Chapter Two", &two),
                ("Chapter Three", &three),
            ],
        ),
        &o,
    );
    let looks = resolved_look(&book);
    let (first, second, third) = (
        alone("Chapter One", &one),
        alone("Chapter Two", &two),
        alone("Chapter Three", &three),
    );
    let n = first.len();
    assert_eq!(looks.len(), 3 * n);
    // Every chapter looks in the book as it does exported by itself.
    for (i, (in_book, by_itself)) in looks
        .iter()
        .zip(first.iter().chain(&second).chain(&third))
        .enumerate()
    {
        assert_eq!(in_book, by_itself, "paragraph {i}");
    }
    // The second chapter really is different: 19 pt Georgia.
    assert!(
        second[1]
            .1
            .contains(&"\"Body text\" Georgia 38".to_string())
    );
    assert!(first[1].1.contains(&"\"Body text\" Charter 34".to_string()));
    assert_ne!(first[1].1, second[1].1);
    // Its paper is its own too, as before.
    let widths: Vec<i32> = book.sections().iter().map(|s| s.0).collect();
    assert_eq!(widths, vec![11906, 12240, 11906]);
    // Its headings are still the built-in heading styles.
    let ps = book.paragraphs();
    assert_eq!(ps[n].style, "Heading1");
    assert_eq!(ps[n + 3].style, "Heading2");

    // Documents with the typography of the styles carry nothing of their
    // own, whatever their place.
    let document = book.part(parts::DOCUMENT);
    // (Every paragraph of the second chapter but the divider, whose height
    // is exact.)
    assert_eq!(document.matches("w:lineRule=\"auto\"").count(), n - 1);
    let uniform = Package::new(
        &ExportSource::collection("Book", [("Chapter One", &one), ("Chapter Three", &three)]),
        &o,
    );
    assert!(
        !uniform
            .part(parts::DOCUMENT)
            .contains("w:lineRule=\"auto\"")
    );
    assert!(!uniform.part(parts::DOCUMENT).contains("Georgia"));

    // A title written above a chapter, and the one paragraph of an empty
    // document, follow that document's typography as well.
    let titled = Document::from_blocks(vec![Block::paragraph("No heading here")])
        .with_settings(two.settings().clone());
    let book = Package::new(
        &ExportSource::collection(
            "Book",
            [
                ("Chapter One", &one),
                ("Second", &titled),
                ("Third", &empty),
            ],
        ),
        &o,
    );
    let looks = resolved_look(&book);
    assert_eq!(looks.len(), n + 4);
    assert_eq!(looks[n].0, "Second");
    assert!(looks[n].1.contains(&"\"Second\" Georgia 76".to_string()));
    assert_eq!(
        looks[n + 1].1,
        second[1].1[..5]
            .iter()
            .cloned()
            .chain(["\"No heading here\" Georgia 38".to_string()])
            .collect::<Vec<_>>()
    );
    assert_eq!(looks[n + 2].0, "Third");
    assert_eq!(looks[n + 3].1[..5], second[1].1[..5]);
}

#[test]
fn collections_are_sections_on_new_pages() {
    let landscape = DocumentSettings {
        page: PageSetup {
            orientation: Orientation::Landscape,
            ..Default::default()
        },
        ..Default::default()
    };
    let one = Document::from_blocks(vec![
        Block::with_text(BlockKind::heading(1), "Chapter One"),
        Block::with_text(BlockKind::NumberedItem, "a"),
    ]);
    let two = Document::from_blocks(vec![
        Block::paragraph("Second body"),
        Block::with_text(BlockKind::NumberedItem, "b"),
    ])
    .with_settings(landscape);
    let three = Document::new();
    let source = ExportSource::collection(
        "The Book",
        [("Chapter One", &one), ("Chapter Two", &two), ("", &three)],
    );
    let package = Package::new(&source, &DocxOptions::default());
    let ps = package.paragraphs();
    let texts: Vec<String> = ps.iter().map(P::text).collect();
    // The second and third documents do not open with their titles, so they get them.
    assert_eq!(
        texts,
        vec![
            "Chapter One",
            "a",
            "Chapter Two",
            "Second body",
            "b",
            "Untitled",
            ""
        ]
    );
    assert_eq!(ps[2].style, "Heading1");
    assert_eq!(ps[5].style, "Heading1");
    // A section ends in the last paragraph of each document but the last.
    let ends: Vec<bool> = ps.iter().map(|p| p.section).collect();
    assert_eq!(ends, vec![false, true, false, false, true, false, false]);
    let sections = package.sections();
    assert_eq!(sections.len(), 3);
    assert_eq!((sections[0].0, sections[0].2.as_str()), (11906, "portrait"));
    assert_eq!(
        (sections[1].0, sections[1].2.as_str()),
        (16838, "landscape")
    );
    assert!(
        package
            .part(parts::DOCUMENT)
            .matches("<w:type w:val=\"nextPage\"/>")
            .count()
            == 3
    );
    // Numbering starts again in each document.
    assert_eq!(ps[1].num, Some((2, 0)));
    assert_eq!(ps[4].num, Some((3, 0)));
    // The title of the whole is the document title.
    assert!(
        package
            .part(parts::CORE)
            .contains("<dc:title>The Book</dc:title>")
    );

    let o = DocxOptions {
        part_titles: PartTitles::Never,
        ..Default::default()
    };
    let texts: Vec<String> = Package::new(&source, &o)
        .paragraphs()
        .iter()
        .map(P::text)
        .collect();
    assert_eq!(texts, vec!["Chapter One", "a", "Second body", "b", ""]);
}

// ----- comments ---------------------------------------------------------------------------

fn commented() -> Document {
    let mut ed = EditorState::new(Document::from_blocks(vec![
        Block::paragraph("The quick brown fox."),
        Block::new(BlockKind::Divider),
        Block::paragraph("Second ")
            .with_span("linked", link("https://example.com"))
            .with_span(" paragraph", plain()),
        Block::with_text(BlockKind::code(), "let x = 1;"),
        Block::paragraph("Deleted soon"),
    ]));
    // A thread inside one paragraph, with a reply, resolved.
    ed.set_selection(Selection::new(Position::new(0, 4), Position::new(0, 9)));
    let first = ed
        .add_comment(
            "Is it <really> quick?\nSecond & line.",
            "Ada Lovelace",
            1_794_391_505_000,
        )
        .unwrap();
    ed.add_reply(first, "Yes.", "Ben", 1_794_391_506_000)
        .unwrap();
    ed.resolve_comment(first);
    // A thread across blocks, starting and ending inside a link's paragraph.
    ed.set_selection(Selection::new(Position::new(0, 16), Position::new(2, 10)));
    ed.add_comment("Spans blocks", "", 5).unwrap();
    // A thread in a code block.
    ed.set_selection(Selection::new(Position::new(3, 4), Position::new(3, 5)));
    ed.add_comment("Rename", "Ada Lovelace", 6).unwrap();
    // An orphaned thread: its text is deleted.
    ed.set_selection(Selection::new(Position::new(4, 0), Position::new(4, 7)));
    let orphan = ed.add_comment("Orphan", "Ada", 7).unwrap();
    ed.delete_selection();
    assert!(ed.document().is_orphaned(orphan));
    ed.into_document()
}

#[test]
fn comments_are_word_comments_with_replies() {
    let doc = commented();
    let package = Package::of(&doc);
    assert!(package.has(parts::COMMENTS) && package.has(parts::COMMENTS_EXTENDED));
    assert!(
        package.part(parts::CONTENT_TYPES).contains("comments+xml")
            && package
                .part(parts::CONTENT_TYPES)
                .contains("commentsExtended+xml")
    );

    let comments = roxmltree::Document::parse(package.part(parts::COMMENTS)).unwrap();
    let list: Vec<Node> = comments
        .descendants()
        .filter(|n| n.has_tag_name((W, "comment")))
        .collect();
    // Three anchored threads, one with a reply; the orphan is left out.
    assert_eq!(list.len(), 4);
    let attr = |n: Node, a: &str| n.attribute((W, a)).unwrap().to_string();
    let body = |n: Node| -> String {
        n.descendants()
            .filter(|d| d.has_tag_name((W, "t")) || d.has_tag_name((W, "br")))
            .map(|d| {
                if d.has_tag_name((W, "br")) {
                    "\n"
                } else {
                    d.text().unwrap_or("")
                }
            })
            .collect()
    };
    assert_eq!(attr(list[0], "author"), "Ada Lovelace");
    assert_eq!(attr(list[0], "initials"), "AL");
    assert_eq!(attr(list[0], "date"), "2026-11-11T10:05:05Z");
    assert_eq!(body(list[0]), "Is it <really> quick?\nSecond & line.");
    assert_eq!(
        (attr(list[1], "author"), body(list[1])),
        ("Ben".to_string(), "Yes.".to_string())
    );
    assert_eq!(attr(list[1], "date"), "2026-11-11T10:05:06Z");
    assert_eq!(
        (attr(list[2], "author"), body(list[2])),
        ("Author".to_string(), "Spans blocks".to_string())
    );
    assert_eq!(body(list[3]), "Rename");
    assert!(list.iter().all(|c| {
        c.descendants()
            .any(|d| d.has_tag_name((W, "annotationRef")))
    }));

    // Threading and resolved state.
    let extended = roxmltree::Document::parse(package.part(parts::COMMENTS_EXTENDED)).unwrap();
    let ex: Vec<(Option<&str>, &str)> = extended
        .descendants()
        .filter(|n| n.has_tag_name((W15, "commentEx")))
        .map(|n| {
            (
                n.attribute((W15, "paraIdParent")),
                n.attribute((W15, "done")).unwrap(),
            )
        })
        .collect();
    let para_id = |n: Node| {
        n.descendants()
            .find_map(|d| d.attribute((W14, "paraId")))
            .unwrap()
            .to_string()
    };
    assert_eq!(ex[0], (None, "1"));
    assert_eq!(ex[1], (Some(para_id(list[0]).as_str()), "1"));
    assert_eq!(ex[2], (None, "0"));
    assert_eq!(ex[3], (None, "0"));

    // The anchors sit exactly around the commented text.
    let xml = package.part(parts::DOCUMENT);
    assert!(xml.contains(
        "<w:r><w:t xml:space=\"preserve\">The </w:t></w:r><w:commentRangeStart w:id=\"0\"/><w:commentRangeStart w:id=\"1\"/>\
         <w:r><w:t xml:space=\"preserve\">quick</w:t></w:r><w:commentRangeEnd w:id=\"0\"/>"
    ));
    assert!(xml.contains("<w:commentRangeStart w:id=\"3\"/><w:r><w:t xml:space=\"preserve\">x</w:t></w:r><w:commentRangeEnd w:id=\"3\"/>"));
    // The text is unchanged by the anchors.
    let texts: Vec<String> = package.paragraphs().iter().map(P::text).collect();
    assert_eq!(
        texts,
        vec![
            "The quick brown fox.",
            "",
            "Second linked paragraph",
            "let x = 1;",
            " soon"
        ]
    );
    // The thread across blocks starts in the first paragraph and ends inside the third, in the link.
    let s = xml.find("<w:commentRangeStart w:id=\"2\"/>").unwrap();
    let e = xml.find("<w:commentRangeEnd w:id=\"2\"/>").unwrap();
    assert!(xml[s..e].contains("</w:p><w:p>") && xml[s..e].contains("<w:hyperlink "));
}

#[test]
fn comments_can_be_left_out() {
    let doc = commented();
    let o = DocxOptions {
        comments: false,
        ..Default::default()
    };
    let package = Package::new(&ExportSource::single("T", &doc), &o);
    assert!(!package.has(parts::COMMENTS) && !package.has(parts::COMMENTS_EXTENDED));
    assert!(!package.part(parts::DOCUMENT).contains("comment"));
    assert!(!package.part(parts::CONTENT_TYPES).contains("comments"));
    assert!(!package.part(parts::DOCUMENT_RELS).contains("comments"));
    // A document without comments has no comment parts either.
    assert!(!Package::of(&Document::from_blocks(vec![Block::paragraph("x")])).has(parts::COMMENTS));
}

// ----- random documents -------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

const PIECES: &[&str] = &[
    "word",
    " ",
    " two words ",
    "\n",
    "\t",
    "<",
    ">",
    "&",
    "\"",
    "'",
    "]]>",
    "<!--",
    "&amp;",
    "&#0;",
    "</w:t>",
    "😀",
    "👨‍👩‍👧",
    "שלום",
    "مرحبا",
    "日本語",
    "é",
    "\u{a0}",
    "\u{200b}",
    "\u{202e}",
    "\u{feff}",
    "*",
    "`",
    "1.",
    "☐",
];

#[test]
fn random_documents_are_valid_packages_and_keep_their_text() {
    let seeds: u64 = std::env::var("INNERWORD_EXPORT_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(400);
    for seed in 1..=seeds.min(5000) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut blocks = Vec::new();
        for _ in 0..(1 + rng.below(10)) {
            let kind = match rng.below(12) {
                0..=3 => BlockKind::Paragraph,
                4 => BlockKind::heading(1 + rng.below(6) as u8),
                5 => BlockKind::BulletItem,
                6 => BlockKind::NumberedItem,
                7 => BlockKind::TodoItem {
                    checked: rng.chance(50),
                },
                8 => BlockKind::Quote,
                9 => BlockKind::code(),
                10 => BlockKind::Divider,
                _ => BlockKind::PageBreak,
            };
            let mut block = Block::new(kind).with_indent(rng.below(9) as u8);
            for _ in 0..rng.below(5) {
                let text: String = (0..1 + rng.below(4))
                    .map(|_| PIECES[rng.below(PIECES.len())])
                    .collect();
                let mut a = plain();
                a.bold = rng.chance(30);
                a.italic = rng.chance(30);
                a.code = rng.chance(15);
                a.underline = rng.chance(15);
                if rng.chance(20) {
                    a.link = Some(
                        [
                            "https://example.com",
                            "a b<c>",
                            "#x",
                            "mailto:a@b.c",
                            "%zz \"q\"",
                        ][rng.below(5)]
                        .to_string(),
                    );
                }
                if rng.chance(15) {
                    a.highlight = Some(Highlight::ALL[rng.below(6)]);
                }
                if rng.chance(15) {
                    a.font = Some("F<o>\"n\"&t".to_string());
                }
                block = block.with_span(&text, a);
            }
            if rng.chance(20) {
                block = block.with_text_size(Some(8.0 + rng.below(40) as f32));
            }
            blocks.push(block);
        }
        let mut ed = EditorState::new(Document::from_blocks(blocks));
        for _ in 0..rng.below(4) {
            let count = ed.document().block_count();
            let pick = |rng: &mut Rng, ed: &EditorState| {
                let b = rng.below(count);
                let len = ed.document().blocks()[b].len();
                ed.document()
                    .clamp_position(Position::new(b, rng.below(len + 1)))
            };
            let (a, b) = (pick(&mut rng, &ed), pick(&mut rng, &ed));
            ed.set_selection(Selection::new(a, b));
            if let Some(id) = ed.add_comment("body <&> \u{1}", "A & \"B\"", seed as i64) {
                if rng.chance(50) {
                    ed.add_reply(id, "reply\nline", "", 2);
                }
                if rng.chance(30) {
                    ed.resolve_comment(id);
                }
            }
        }
        let doc = ed.into_document();
        let package = Package::new(
            &ExportSource::single("T <&>", &doc),
            &DocxOptions::default(),
        );
        // The text of every block comes back from the runs.
        let ps = package.paragraphs();
        let mut ps = ps.iter().peekable();
        let mut pending_break = false;
        for block in doc.blocks() {
            if matches!(block.kind(), BlockKind::PageBreak) {
                if pending_break {
                    assert!(ps.next().unwrap().page_break, "seed {seed}");
                }
                pending_break = true;
                continue;
            }
            let p = ps
                .next()
                .unwrap_or_else(|| panic!("seed {seed}: a paragraph is missing"));
            let mut text = p.text();
            assert_eq!(p.page_break, pending_break, "seed {seed}");
            pending_break = false;
            if let BlockKind::TodoItem { checked } = block.kind() {
                let mark = if *checked { "\u{2611}\t" } else { "\u{2610}\t" };
                text = text
                    .strip_prefix(mark)
                    .unwrap_or_else(|| panic!("seed {seed}: no ballot box"))
                    .to_string();
            }
            assert_eq!(text, block.text(), "seed {seed}");
        }
        if pending_break {
            assert!(ps.next().unwrap().page_break, "seed {seed}");
        }
        assert!(ps.next().is_none(), "seed {seed}: extra paragraphs");
    }
}

// ----- second, independent generator (review pass) ----------------------------------------

const ADV_PIECES: &[&str] = &[
    "word",
    " ",
    "  ",
    " two words ",
    "\n",
    "\n\n",
    "\t",
    "<",
    ">",
    "&",
    "\"",
    "'",
    "]]>",
    "<!--",
    "-->",
    "&amp;",
    "&#0;",
    "&#x1;",
    "</w:t>",
    "</w:p>",
    "<w:br/>",
    "<?xml?>",
    "😀",
    "👨‍👩‍👧",
    "🇳🇱",
    "שלום",
    "مرحبا",
    "日本語",
    "é",
    "e\u{301}",
    "\u{a0}",
    "\u{200b}",
    "\u{200d}",
    "\u{202e}",
    "\u{feff}",
    "\u{2028}",
    "\u{2029}",
    "\u{85}",
    "\u{7f}",
    "\u{9f}",
    "\u{fffd}",
    "\u{fffc}",
    "\u{e000}",
    "\u{10ffff}",
    "\u{1f}",
    "\u{b}",
    "\u{c}",
    "\u{0}",
    "\u{1}",
    "\u{8}",
    "\u{fffe}",
    "\u{ffff}",
    "*",
    "`",
    "1.",
    "☐",
    "☑",
    "123",
    "׳",
    "\u{5d0}1\u{5d1}",
    "a\u{5d0}b",
    ".",
    "!",
    "-",
];

const ADV_LINKS: &[&str] = &[
    "https://example.com",
    "https://example.com/a b",
    "a b<c>",
    "#x",
    "mailto:a@b.c",
    "%zz \"q\"",
    "%",
    "http://",
    "http://[::1]/",
    "http://[bad",
    "]",
    "[",
    "::",
    "http://exa mple.com/ü?q=ö&x=<>",
    "\\\\server\\share",
    "file:///C:/a b.txt",
    "tel:+1 555",
    "javascript:alert('x')",
    "https://日本.jp/パス",
    "https://x.y/😀",
    "x\u{0}y",
    "x\u{1}\u{fffe}y",
    "  padded  ",
    "a\nb",
    "a\tb",
    "?",
    "#",
    "##",
    "a#b#c",
    "{x}",
    "a|b",
    "a^b",
    "http://user:pw@host:99999/",
    "http://x.y/%",
    "http://x.y/%2",
    "http://x.y/%2G",
    "//x.y/z",
    "/",
];

fn adv_document(rng: &mut Rng) -> Document {
    let mut blocks = Vec::new();
    for _ in 0..rng.below(14) {
        let kind = match rng.below(14) {
            0..=3 => BlockKind::Paragraph,
            4 => BlockKind::heading(1 + rng.below(6) as u8),
            5 | 6 => BlockKind::BulletItem,
            7 | 8 => BlockKind::NumberedItem,
            9 => BlockKind::TodoItem {
                checked: rng.chance(50),
            },
            10 => BlockKind::Quote,
            11 => BlockKind::CodeBlock {
                language: rng.chance(50).then(|| "ru\"st<&>".to_string()),
            },
            12 => BlockKind::Divider,
            _ => BlockKind::PageBreak,
        };
        let mut block = Block::new(kind).with_indent(rng.below(9) as u8);
        for _ in 0..rng.below(6) {
            let text: String = (0..1 + rng.below(4))
                .map(|_| ADV_PIECES[rng.below(ADV_PIECES.len())])
                .collect();
            let mut a = plain();
            if rng.chance(60) {
                a.bold = rng.chance(30);
                a.italic = rng.chance(30);
                a.code = rng.chance(15);
                a.underline = rng.chance(15);
                a.strikethrough = rng.chance(15);
                if rng.chance(25) {
                    a.link = Some(ADV_LINKS[rng.below(ADV_LINKS.len())].to_string());
                }
                if rng.chance(15) {
                    a.highlight = Some(Highlight::ALL[rng.below(6)]);
                }
                if rng.chance(15) {
                    a.color = Some(Rgb::new(rng.below(256) as u8, 0, 255));
                }
                if rng.chance(15) {
                    a.font = Some(
                        [
                            "F<o>\"n\"&t",
                            "",
                            " ",
                            "Menlo",
                            "a\u{0}b\nc",
                            "日本 Font",
                            "x;y",
                        ][rng.below(7)]
                        .to_string(),
                    );
                }
            }
            block = block.with_span(&text, a);
        }
        if rng.chance(20) {
            block = block.with_text_size(Some(
                [1.0, 6.0, 8.5, 17.0, 33.3, 144.0, 1.0e9, -3.0, f32::NAN][rng.below(9)],
            ));
        }
        if rng.chance(30) {
            block = block.with_alignment(
                [
                    Alignment::Left,
                    Alignment::Center,
                    Alignment::Right,
                    Alignment::Justify,
                ][rng.below(4)],
            );
        }
        blocks.push(block);
    }
    let mut settings = DocumentSettings::default();
    if rng.chance(50) {
        settings.page = PageSetup {
            paper: [
                PaperSize::A4,
                PaperSize::UsLetter,
                PaperSize::Custom {
                    width: 1.0,
                    height: 1.0e9,
                },
                PaperSize::Custom {
                    width: f32::NAN,
                    height: -5.0,
                },
                PaperSize::Custom {
                    width: 300.0,
                    height: 400.5,
                },
            ][rng.below(5)],
            orientation: if rng.chance(50) {
                Orientation::Landscape
            } else {
                Orientation::Portrait
            },
            margins: [
                Margins::uniform(72.0),
                Margins::uniform(0.0),
                Margins::uniform(1.0e6),
                Margins::uniform(-10.0),
                Margins {
                    top: 10.5,
                    right: 20.25,
                    bottom: f32::NAN,
                    left: f32::INFINITY,
                },
            ][rng.below(5)],
        };
        settings.typography = Typography {
            body_font: ["Charter", "", "A \"B\" <C> & D", "x\u{0}y"][rng.below(4)].to_string(),
            base_size: [17.0, 1.0, 400.0, f32::NAN, 12.5][rng.below(5)],
            line_height: [1.6, 0.0, 9.0, f32::NAN, 1.15][rng.below(5)],
            paragraph_spacing: [12.0, 0.0, 1.0e6, -4.0, f32::NAN][rng.below(5)],
        };
    }
    let mut ed = EditorState::new(Document::from_blocks(blocks).with_settings(settings));
    for _ in 0..rng.below(6) {
        let count = ed.document().block_count();
        let pick = |rng: &mut Rng, ed: &EditorState| {
            let b = rng.below(count);
            let len = ed.document().blocks()[b].len();
            ed.document()
                .clamp_position(Position::new(b, rng.below(len + 1)))
        };
        let (a, b) = (pick(rng, &ed), pick(rng, &ed));
        ed.set_selection(Selection::new(a, b));
        let body = [
            "body <&> \u{1}",
            "",
            "a\n\nb\tc",
            "]]> </w:t> 😀 שלום",
            "\u{fffe}",
        ][rng.below(5)];
        let author = ["A & \"B\"", "", "  ", "x\ny", "<a>\u{0}"][rng.below(5)];
        if let Some(id) = ed.add_comment(
            body,
            author,
            [0, -1, i64::MAX, i64::MIN, 1_794_391_505_000][rng.below(5)],
        ) {
            for _ in 0..rng.below(3) {
                ed.add_reply(id, "reply\nline", author, 2);
            }
            if rng.chance(30) {
                ed.resolve_comment(id);
            }
        }
    }
    ed.into_document()
}

/// The characters of `s` that XML can hold, as the exporter writes them.
fn xml_text(s: &str) -> String {
    s.chars()
        .filter(|c| matches!(c, '\t' | '\n' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..))
        .collect()
}

/// Hostile documents, settings, options and collections: every package
/// passes the structural checks and keeps the text of every block. With
/// `INNERWORD_EXPORT_DUMP_DIR` set, the packages are also written there (as
/// `<seed>.docx` and the expected text as `<seed>.txt`) for checks with
/// external tools.
#[test]
fn adversarial_packages_are_valid_and_keep_their_text() {
    let seeds: u64 = std::env::var("INNERWORD_EXPORT_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300);
    let dump = std::env::var("INNERWORD_EXPORT_DUMP_DIR").ok();
    for seed in 1..=seeds.min(20_000) {
        let mut rng = Rng(seed.wrapping_mul(0xC2B2_AE3D_27D4_EB4F) | 1);
        let docs: Vec<Document> = (0..if rng.chance(30) { rng.below(4) } else { 1 })
            .map(|_| adv_document(&mut rng))
            .collect();
        let single = docs.len() == 1 && rng.chance(70);
        let source = if single {
            ExportSource::single("T <&> \u{1}", &docs[0])
        } else {
            ExportSource::collection(
                "Book\u{0}",
                docs.iter()
                    .enumerate()
                    .map(|(i, d)| (format!("Part {i} <&>"), d)),
            )
        };
        let options = DocxOptions {
            comments: rng.chance(80),
            page_numbers: rng.chance(60),
            author: ["", "Ada <&> \"L\"", "x\u{0}\ny"][rng.below(3)].to_string(),
            created: [0, -1, i64::MAX, i64::MIN, 1_794_391_505_000][rng.below(5)],
            modified: [0, 1_794_391_505_000, i64::MAX][rng.below(3)],
            text_scale: [1.0, 12.0 / 17.0, 0.0, -1.0, 1.0e9, f32::NAN][rng.below(6)],
            code_font: ["Menlo", "", "A \"B\" <C>"][rng.below(3)].to_string(),
            part_titles: [
                PartTitles::Never,
                PartTitles::WhenMissing,
                PartTitles::Always,
            ][rng.below(3)],
        };
        // (A source can name a place for image bytes, which the compiler
        // cannot know to be unchanged by a panic. This one has none.)
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let package = Package::new(&source, &options);
            let ps = package.paragraphs();
            let mut ps = ps.iter().peekable();
            let mut expected_text = String::new();
            let count = source.parts().len();
            for (index, part) in source.parts().iter().enumerate() {
                let doc = part.document;
                // Page breaks at the edge towards another part are dropped.
                let is_break = |b: &Block| matches!(b.kind(), BlockKind::PageBreak);
                let blocks = doc.blocks();
                let from = if index == 0 {
                    0
                } else {
                    blocks.iter().take_while(|b| is_break(b)).count()
                };
                let to = if index + 1 == count {
                    blocks.len()
                } else {
                    blocks.len() - blocks.iter().rev().take_while(|b| is_break(b)).count()
                };
                let blocks = if from < to {
                    &blocks[from..to]
                } else {
                    &blocks[..0]
                };
                let titled = !single
                    && match options.part_titles {
                        PartTitles::Never => false,
                        PartTitles::Always => true,
                        // The title "Part N <&>" never occurs in the text.
                        PartTitles::WhenMissing => true,
                    };
                if titled {
                    let p = ps.next().expect("a title paragraph");
                    assert_eq!(p.style, "Heading1");
                    assert_eq!(p.text(), part.title);
                    expected_text.push_str(&p.text());
                    expected_text.push('\n');
                }
                let mut pending_break = false;
                for block in blocks {
                    if matches!(block.kind(), BlockKind::PageBreak) {
                        if pending_break {
                            assert!(ps.next().unwrap().page_break);
                        }
                        pending_break = true;
                        continue;
                    }
                    let p = ps.next().expect("a paragraph for every block");
                    let mut text = p.text();
                    assert_eq!(p.page_break, pending_break);
                    pending_break = false;
                    if let BlockKind::TodoItem { checked } = block.kind() {
                        let mark = if *checked { "\u{2611}\t" } else { "\u{2610}\t" };
                        text = text.strip_prefix(mark).expect("a ballot box").to_string();
                    }
                    assert_eq!(text, xml_text(block.text()));
                    expected_text.push_str(&text);
                    expected_text.push('\n');
                }
                if pending_break {
                    assert!(ps.next().unwrap().page_break);
                }
                if blocks.is_empty() && !titled {
                    // A part with nothing in it is one empty paragraph.
                    assert_eq!(ps.next().expect("an empty paragraph").text(), "");
                }
            }
            if source.parts().is_empty() {
                ps.next();
            }
            assert!(ps.next().is_none(), "extra paragraphs");
            expected_text
        }));
        match result {
            Ok(text) => {
                if let Some(dir) = &dump {
                    let bytes = to_docx(&source, &options);
                    std::fs::write(format!("{dir}/{seed}.docx"), bytes).unwrap();
                    std::fs::write(format!("{dir}/{seed}.txt"), text).unwrap();
                }
            }
            Err(e) => {
                eprintln!("seed {seed} failed");
                std::panic::resume_unwind(e);
            }
        }
    }
}

// ----- images -----------------------------------------------------------------------------

const HARBOUR: &str = "3f2a9c1b5d6e7f80a1b2c3d4e5f60718";

/// An image id made for a test: `first` in hex, then zeros up to 32
/// digits.
fn image_id(first: &str) -> ImageId {
    ImageId::parse(&format!("{first:0<32}")).expect("hex digits")
}

/// An image of `pixels` at 144 to the inch, `percent` of the column wide.
fn image(first: &str, pixels: (u32, u32), percent: u16, description: &str) -> Image {
    Image {
        width: ImageWidth::from_percent(percent),
        description: description.to_string(),
        ..Image::new(image_id(first), pixels, 144)
    }
}

/// The stored images of a test: what a library would hold.
#[derive(Default)]
struct Pictures(BTreeMap<ImageId, (Vec<u8>, ImageFileFormat)>);

impl Pictures {
    fn with(mut self, first: &str, format: ImageFileFormat, bytes: &[u8]) -> Pictures {
        self.0.insert(image_id(first), (bytes.to_vec(), format));
        self
    }
}

impl ImageSource for Pictures {
    fn image(&self, id: ImageId) -> Option<ImageData<'_>> {
        self.0.get(&id).map(|(bytes, format)| ImageData {
            bytes: Cow::Borrowed(bytes),
            format: *format,
        })
    }
}

/// Bytes that stand for a picture file and that DEFLATE would make much
/// smaller: a package that compressed them again would show.
fn picture_bytes(signature: &[u8]) -> Vec<u8> {
    let mut bytes = signature.to_vec();
    bytes.extend(std::iter::repeat_n(0u8, 6000));
    bytes.extend_from_slice(b"the end of the picture");
    bytes
}

fn package_with(doc: &Document, pictures: &Pictures) -> Package {
    Package::new(
        &ExportSource::single("Test", doc).with_images(pictures),
        &DocxOptions::default(),
    )
}

/// The size in EMU of something `width` points wide with the proportions
/// of `pixels`.
fn emu(width: f64, pixels: (u32, u32)) -> (i64, i64) {
    let height = width * f64::from(pixels.1) / f64::from(pixels.0);
    (
        (width * 12_700.0).round() as i64,
        (height * 12_700.0).round() as i64,
    )
}

#[test]
fn an_image_is_a_picture_of_the_package_in_a_paragraph_of_its_own() {
    let png = picture_bytes(b"\x89PNG\r\n\x1a\n");
    let pictures = Pictures::default().with(HARBOUR, ImageFileFormat::Png, &png);
    let doc = Document::from_blocks(vec![
        Block::paragraph("Before."),
        Block::image(image(HARBOUR, (1600, 1067), 50, "The harbour at dusk"))
            .with_alignment(Alignment::Center),
        Block::paragraph("After."),
    ]);
    let package = package_with(&doc, &pictures);

    // The part holds the stored file, byte for byte, and is not compressed
    // again (`unzip` checks that for every picture).
    assert_eq!(
        package.media.keys().collect::<Vec<_>>(),
        ["word/media/image1.png"]
    );
    assert_eq!(package.media["word/media/image1.png"], png);
    // The whole package is larger than the picture, which it would not be
    // had the 6000 zeros been deflated.
    let bytes = to_docx(
        &ExportSource::single("Test", &doc).with_images(&pictures),
        &DocxOptions::default(),
    );
    assert!(bytes.len() > png.len());

    // Its content type goes by its extension, its relationship is an
    // image relationship inside the package.
    assert_eq!(
        package.default_types().get("png").map(String::as_str),
        Some("image/png")
    );
    let rels = package.rels(parts::DOCUMENT_RELS);
    assert_eq!(
        rels["rId7"],
        (
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image".to_string(),
            "media/image1.png".to_string(),
            false
        )
    );

    let ps = package.paragraphs();
    assert_eq!(ps.len(), 3);
    assert_eq!(ps[0].text(), "Before.");
    assert_eq!(ps[2].text(), "After.");
    let p = &ps[1];
    assert_eq!(p.style, "");
    assert_eq!(p.align.as_deref(), Some("center"));
    assert_eq!(
        (p.left, p.bidi, p.rule, p.page_break),
        (None, false, false, false)
    );
    // A line as high as the picture: single spacing, where the style's
    // multiple would put that multiple of the picture's height above it.
    assert_eq!(p.line_auto, Some(240));
    // The space after it is the style's: a paragraph's.
    assert_eq!((p.before, p.after), (None, None));
    assert_eq!(p.runs.len(), 1);
    assert_eq!(p.text(), "");
    let picture = p.runs[0].picture.as_ref().expect("a picture");
    assert_eq!(picture.rel, "rId7");
    assert_eq!(picture.target, "media/image1.png");
    assert_eq!(picture.description, "The harbour at dusk");
    assert_eq!(picture.id, 1);
    // Half of the text column of an A4 page with one-inch margins
    // (451.276 points), and as high as 1600 × 1067 pixels say.
    let column = f64::from(PageSetup::default().content_size().0);
    assert!((column - 451.276).abs() < 0.001);
    assert_eq!(picture.extent, emu(column / 2.0, (1600, 1067)));
    assert!(
        (picture.extent.0 - 2_865_603).abs() <= 2,
        "{:?}",
        picture.extent
    );
    assert!(
        (picture.extent.1 - 1_910_999).abs() <= 2,
        "{:?}",
        picture.extent
    );
    // The namespace of the drawing is declared on the document.
    assert!(
        package
            .part(parts::DOCUMENT)
            .contains(&format!("xmlns:wp=\"{WP}\""))
    );

    // A document without an image has no picture, no content type for one
    // and the parts it always had.
    let plain = Package::of(&Document::from_blocks(vec![Block::paragraph("Text")]));
    assert!(plain.media.is_empty());
    assert_eq!(
        plain.default_types().keys().collect::<Vec<_>>(),
        ["rels", "xml"]
    );
    assert!(!plain.part(parts::DOCUMENT).contains("<w:drawing>"));
}

#[test]
fn the_width_of_an_image_is_its_share_of_the_column_of_its_page() {
    let pictures = Pictures::default().with(HARBOUR, ImageFileFormat::Png, b"png");
    let extent_on = |page: PageSetup, percent: u16, pixels: (u32, u32)| {
        let doc = Document::from_blocks(vec![Block::image(image(HARBOUR, pixels, percent, ""))])
            .with_settings(DocumentSettings {
                page,
                ..DocumentSettings::default()
            });
        let ps = package_with(&doc, &pictures).paragraphs();
        ps[0].runs[0].picture.clone().expect("a picture").extent
    };
    let a4 = PageSetup::default();
    let column = f64::from(a4.content_size().0);
    for percent in [5, 10, 25, 33, 50, 62, 75, 100] {
        assert_eq!(
            extent_on(a4, percent, (1600, 1067)),
            emu(column * f64::from(percent) / 100.0, (1600, 1067)),
            "{percent} %"
        );
    }
    // Left and right aligned, the whole column: 451.276 points.
    assert_eq!(extent_on(a4, 100, (2000, 1000)).0, 5_731_205);
    // US Letter with margins of one inch has a column of 468 points.
    let letter = PageSetup {
        paper: PaperSize::UsLetter,
        ..PageSetup::default()
    };
    assert_eq!(
        extent_on(letter, 50, (1000, 500)),
        (234 * 12_700, 117 * 12_700)
    );
    // Landscape: 792 - 144 = 648.
    let landscape = PageSetup {
        orientation: Orientation::Landscape,
        ..letter
    };
    assert_eq!(
        extent_on(landscape, 25, (1000, 500)),
        (162 * 12_700, 81 * 12_700)
    );
    // Narrow margins widen the column, and the picture with it.
    let narrow = PageSetup {
        margins: Margins::uniform(36.0),
        ..letter
    };
    assert_eq!(
        extent_on(narrow, 50, (1000, 500)),
        (270 * 12_700, 135 * 12_700)
    );

    // The scale of the text is not the scale of the page: a picture stays
    // its share of the column.
    let doc = Document::from_blocks(vec![Block::image(image(HARBOUR, (1000, 500), 50, ""))]);
    let scaled = Package::new(
        &ExportSource::single("T", &doc).with_images(&pictures),
        &DocxOptions {
            text_scale: 12.0 / 17.0,
            ..DocxOptions::default()
        },
    );
    assert_eq!(
        scaled.paragraphs()[0].runs[0]
            .picture
            .clone()
            .unwrap()
            .extent,
        emu(column / 2.0, (1000, 500))
    );
}

#[test]
fn an_image_is_never_higher_than_the_text_area_of_its_page() {
    // A phone screenshot stored as wide as the column (a width from before
    // the paper was changed: the editor never stores one that does not fit).
    let phone = (1170, 2532);
    let pictures = Pictures::default().with(HARBOUR, ImageFileFormat::Png, b"png");
    let extent_on = |page: PageSetup, percent: u16| {
        let doc = Document::from_blocks(vec![Block::image(image(HARBOUR, phone, percent, ""))])
            .with_settings(DocumentSettings {
                page,
                ..DocumentSettings::default()
            });
        let ps = package_with(&doc, &pictures).paragraphs();
        ps[0].runs[0].picture.clone().expect("a picture").extent
    };
    // A4: the text area is 697.89 points high; the picture is 697, the
    // whole points the page view gives it, and as narrow as that makes it.
    let a4 = PageSetup::default();
    let (width, height) = extent_on(a4, 100);
    assert_eq!(height, 697 * 12_700);
    assert_eq!(
        width,
        (697.0 * 1170.0 / 2532.0 * 12_700.0_f64).round() as i64
    );
    assert!(f64::from(a4.content_size().1) * 12_700.0 >= height as f64);
    // US Letter: 648 points, to the digit.
    let letter = PageSetup {
        paper: PaperSize::UsLetter,
        ..PageSetup::default()
    };
    let (width, height) = extent_on(letter, 100);
    assert_eq!(height, 648 * 12_700);
    assert_eq!(
        width,
        (648.0 * 1170.0 / 2532.0 * 12_700.0_f64).round() as i64
    );
    // The widest it can be stored at on A4 (`Image::max_width`) needs no
    // cut: its height is under the text area by less than a thousandth of
    // the column.
    let stored = Image::new(image_id(HARBOUR), phone, 144).max_width(&a4);
    assert_eq!(stored.thousandths(), 713);
    let (width, height) = extent_on(a4, 71);
    assert_eq!(
        (width, height),
        emu(f64::from(a4.content_size().0) * 0.71, phone)
    );
    assert!(height < 697 * 12_700);
    // A picture that is wide and low is not touched by any of this.
    let doc = Document::from_blocks(vec![Block::image(image(HARBOUR, (4000, 10), 100, ""))]);
    let ps = package_with(&doc, &pictures).paragraphs();
    let (width, height) = ps[0].runs[0].picture.clone().unwrap().extent;
    assert_eq!(width, 5_731_205);
    assert_eq!(
        height,
        (451.276_f64 * 10.0 / 4000.0 * 12_700.0).round() as i64
    );
}

#[test]
fn links_and_images_take_their_relationships_from_one_counter() {
    let jpeg = picture_bytes(b"\xff\xd8\xff\xe0");
    let gif = picture_bytes(b"GIF89a");
    let png = picture_bytes(b"\x89PNG\r\n\x1a\n");
    let pictures = Pictures::default()
        .with(HARBOUR, ImageFileFormat::Jpeg, &jpeg)
        .with("00ff", ImageFileFormat::Gif, &gif)
        .with("abcd", ImageFileFormat::Png, &png);
    let doc = Document::from_blocks(vec![
        Block::paragraph("See ").with_span("the site", link("https://example.com/a")),
        Block::image(image(HARBOUR, (800, 600), 100, "First")),
        Block::paragraph("And ").with_span("another", link("https://example.com/b")),
        Block::image(image("00ff", (10, 10), 10, "Second")).with_alignment(Alignment::Right),
        // The first picture again, at another width: the same part.
        Block::image(image(HARBOUR, (800, 600), 25, "First again")),
        Block::paragraph("Back to ").with_span("the site", link("https://example.com/a")),
        Block::image(image("abcd", (10, 10), 10, "Third")),
    ]);
    let package = package_with(&doc, &pictures);
    let rels = package.rels(parts::DOCUMENT_RELS);
    let asked: Vec<(&str, &str, bool)> = ["rId7", "rId8", "rId9", "rId10", "rId11"]
        .iter()
        .map(|id| {
            let (kind, target, external) = &rels[*id];
            (kind.rsplit('/').next().unwrap(), target.as_str(), *external)
        })
        .collect();
    assert_eq!(
        asked,
        [
            ("hyperlink", "https://example.com/a", true),
            ("image", "media/image1.jpg", false),
            ("hyperlink", "https://example.com/b", true),
            ("image", "media/image2.gif", false),
            ("image", "media/image3.png", false),
        ]
    );
    // Nothing else was added: the fixed parts have the ids below 7.
    assert_eq!(rels.len(), 4 + 5);
    assert!(!rels.contains_key("rId12"));

    // One part for each picture, however often it is used.
    assert_eq!(
        package.media.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "word/media/image1.jpg",
            "word/media/image2.gif",
            "word/media/image3.png"
        ]
    );
    assert_eq!(package.media["word/media/image1.jpg"], jpeg);
    assert_eq!(package.media["word/media/image2.gif"], gif);
    assert_eq!(package.media["word/media/image3.png"], png);
    let types = package.default_types();
    assert_eq!(types["jpg"], "image/jpeg");
    assert_eq!(types["gif"], "image/gif");
    assert_eq!(types["png"], "image/png");

    let ps = package.paragraphs();
    assert_eq!(ps[0].runs[1].link.as_deref(), Some("https://example.com/a"));
    assert_eq!(ps[5].runs[1].link.as_deref(), Some("https://example.com/a"));
    let drawn: Vec<Picture> = ps
        .iter()
        .filter_map(|p| p.runs.first().and_then(|r| r.picture.clone()))
        .collect();
    let seen: Vec<(u32, &str, &str, &str)> = drawn
        .iter()
        .map(|p| {
            (
                p.id,
                p.rel.as_str(),
                p.target.as_str(),
                p.description.as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (1, "rId8", "media/image1.jpg", "First"),
            (2, "rId10", "media/image2.gif", "Second"),
            (3, "rId8", "media/image1.jpg", "First again"),
            (4, "rId11", "media/image3.png", "Third"),
        ]
    );
    // The two uses of one picture have their own sizes.
    assert_eq!(drawn[0].extent.0, 5_731_205);
    assert_eq!(
        drawn[2].extent,
        emu(451.276_000_976_562_5 * 0.25, (800, 600))
    );
    assert_eq!(ps[3].align.as_deref(), Some("right"));
    assert_eq!(ps[1].align, None);

    // The same bytes every time.
    let source = ExportSource::single("Test", &doc).with_images(&pictures);
    assert_eq!(
        to_docx(&source, &DocxOptions::default()),
        to_docx(&source, &DocxOptions::default())
    );
}

#[test]
fn the_description_of_an_image_is_its_alternative_text() {
    let pictures = Pictures::default().with(HARBOUR, ImageFileFormat::Png, b"png");
    for description in [
        "",
        "A \"quoted\" <tag> & an entity &amp;",
        "tab\tinside",
        "日本語の説明, שלום, émile, 👩‍👩‍👧",
        "]]> --> <!--",
    ] {
        let doc = Document::from_blocks(vec![Block::image(image(
            HARBOUR,
            (10, 10),
            50,
            description,
        ))]);
        let kept = doc.blocks()[0].as_image().unwrap().description.clone();
        let ps = package_with(&doc, &pictures).paragraphs();
        // A tab cannot stand in an attribute as it is; it is a space there.
        assert_eq!(
            ps[0].runs[0].picture.clone().unwrap().description,
            kept.replace('\t', " "),
            "{description:?}"
        );
    }
}

#[test]
fn an_image_whose_bytes_are_missing_is_its_description() {
    let doc = Document::from_blocks(vec![
        Block::paragraph("Before."),
        Block::image(image(HARBOUR, (800, 600), 50, "The harbour at dusk"))
            .with_alignment(Alignment::Center),
        // Not described either: an empty paragraph keeps its place.
        Block::image(image("00ff", (800, 600), 50, "")),
        Block::image(image("abcd", (800, 600), 50, "A file of no bytes")),
        Block::paragraph("After."),
    ]);
    // A library that has none of them (one as a file of nothing), and a
    // source that was given no library at all.
    let empty = Pictures::default().with("abcd", ImageFileFormat::Png, b"");
    let with_empty_library = package_with(&doc, &empty);
    let without_library = Package::of(&doc);
    for package in [&with_empty_library, &without_library] {
        assert!(package.media.is_empty());
        assert_eq!(
            package.default_types().keys().collect::<Vec<_>>(),
            ["rels", "xml"]
        );
        assert!(
            package
                .rels(parts::DOCUMENT_RELS)
                .values()
                .all(|(kind, _, _)| !kind.ends_with("/image"))
        );
        assert!(!package.part(parts::DOCUMENT).contains("<w:drawing>"));
        let ps = package.paragraphs();
        assert_eq!(ps.len(), 5);
        assert_eq!(ps[1].text(), "The harbour at dusk");
        assert_eq!(ps[1].align.as_deref(), Some("center"));
        // In the colour of what is not the text itself.
        assert_eq!(ps[1].runs.len(), 1);
        assert_eq!(ps[1].runs[0].color.as_deref(), Some("6B645B"));
        assert_eq!(ps[1].line_auto, None);
        assert_eq!((ps[2].text().as_str(), ps[2].runs.len()), ("", 0));
        assert_eq!(ps[3].text(), "A file of no bytes");
        assert_eq!(ps[4].text(), "After.");
    }
    assert_eq!(
        with_empty_library.part(parts::DOCUMENT),
        without_library.part(parts::DOCUMENT)
    );
    // One image there and one missing: the one that is there is image1.
    let some = Pictures::default().with("00ff", ImageFileFormat::Gif, b"GIF89a");
    let package = package_with(&doc, &some);
    assert_eq!(
        package.media.keys().collect::<Vec<_>>(),
        ["word/media/image1.gif"]
    );
    let ps = package.paragraphs();
    assert_eq!(ps[1].text(), "The harbour at dusk");
    assert_eq!(ps[2].runs[0].picture.as_ref().unwrap().id, 1);
}

#[test]
fn images_in_a_collection_and_after_a_page_break() {
    let pictures = Pictures::default()
        .with(HARBOUR, ImageFileFormat::Png, b"harbour")
        .with("00ff", ImageFileFormat::Jpeg, b"other");
    let one = Document::from_blocks(vec![
        Block::paragraph("One."),
        Block::new(BlockKind::PageBreak),
        Block::image(image(HARBOUR, (1000, 500), 50, "In one")),
    ]);
    // The second document has its own paper and its own typography.
    let two = Document::from_blocks(vec![
        Block::image(image(HARBOUR, (1000, 500), 50, "In two")),
        Block::image(image("00ff", (1000, 500), 100, "Only in two")),
        Block::image(image("abcd", (1000, 500), 100, "Missing in two")),
    ])
    .with_settings(DocumentSettings {
        page: PageSetup {
            paper: PaperSize::UsLetter,
            orientation: Orientation::Landscape,
            ..PageSetup::default()
        },
        typography: Typography {
            base_size: 12.0,
            paragraph_spacing: 6.0,
            ..Typography::default()
        },
        ..DocumentSettings::default()
    });
    let source =
        ExportSource::collection("Book", [("One", &one), ("Two", &two)]).with_images(&pictures);
    let options = DocxOptions {
        part_titles: PartTitles::Never,
        ..DocxOptions::default()
    };
    let package = Package::new(&source, &options);
    assert_eq!(
        package.media.keys().collect::<Vec<_>>(),
        ["word/media/image1.png", "word/media/image2.jpg"]
    );
    let ps = package.paragraphs();
    assert_eq!(ps.len(), 5);
    // The image after the page break starts the new page itself, and ends
    // the section of the first document.
    assert!(ps[1].page_break && ps[1].section);
    let first = ps[1].runs[0].picture.clone().unwrap();
    assert_eq!(first.extent, emu(451.276_000_976_562_5 / 2.0, (1000, 500)));
    // In the second document the same share is a share of its own column
    // (648 points), and the paragraph carries that document's spacing.
    let second = ps[2].runs[0].picture.clone().unwrap();
    assert_eq!(second.extent, (324 * 12_700, 162 * 12_700));
    assert_eq!((second.rel.as_str(), first.rel.as_str()), ("rId7", "rId7"));
    assert_eq!(ps[2].after, Some(120));
    assert_eq!(ps[2].line_auto, Some(240));
    let third = ps[3].runs[0].picture.clone().unwrap();
    assert_eq!(third.extent, (648 * 12_700, 324 * 12_700));
    assert_eq!(third.target, "media/image2.jpg");
    assert_eq!([first.id, second.id, third.id], [1, 2, 3]);
    // The missing one is text in that document's size.
    assert_eq!(ps[4].text(), "Missing in two");
    assert_eq!(ps[4].runs[0].size, Some(24));
    assert_eq!(ps[4].runs[0].color.as_deref(), Some("6B645B"));
}

#[test]
fn documents_of_every_kind_of_block_with_images_are_valid_packages() {
    let pictures = Pictures::default()
        .with(HARBOUR, ImageFileFormat::Png, &picture_bytes(b"\x89PNG"))
        .with("00ff", ImageFileFormat::Jpeg, &picture_bytes(b"\xff\xd8"));
    for seed in 1..=300u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut blocks = Vec::new();
        for _ in 0..1 + rng.below(12) {
            if rng.chance(35) {
                let id = [HARBOUR, "00ff", "abcd"][rng.below(3)];
                let pixels = (1 + rng.below(4000) as u32, 1 + rng.below(4000) as u32);
                let percent = 5 + rng.below(96) as u16;
                let description = ADV_PIECES[rng.below(ADV_PIECES.len())];
                let alignment =
                    [Alignment::Left, Alignment::Center, Alignment::Right][rng.below(3)];
                blocks.push(
                    Block::image(image(id, pixels, percent, description)).with_alignment(alignment),
                );
            } else {
                blocks.extend(adv_document(&mut rng).blocks().iter().take(2).cloned());
            }
        }
        let images = blocks.iter().filter(|b| b.kind().is_image()).count();
        let there = blocks
            .iter()
            .filter_map(Block::as_image)
            .filter(|i| i.id != image_id("abcd"))
            .count();
        let doc = Document::from_blocks(blocks);
        // `Package::new` checks everything that must hold for a package.
        let package = package_with(&doc, &pictures);
        let ps = package.paragraphs();
        let pictures: Vec<&Picture> = ps
            .iter()
            .flat_map(|p| p.runs.iter().filter_map(|r| r.picture.as_ref()))
            .collect();
        assert_eq!(pictures.len(), there, "seed {seed}: {images} images");
        let (column, height) = PageSetup::default().content_size();
        for picture in pictures {
            assert!(
                picture.extent.0 as f64 <= f64::from(column) * 12_700.0 + 1.0
                    && picture.extent.1 as f64 <= f64::from(height) * 12_700.0,
                "seed {seed}: {:?} is larger than the text area",
                picture.extent
            );
        }
    }
}

// ----- review pass: edge cases ------------------------------------------------------------

#[test]
fn page_breaks_between_the_parts_of_a_collection_leave_no_empty_page() {
    let chapter = |name: &str| {
        Document::from_blocks(vec![
            Block::new(BlockKind::PageBreak),
            Block::with_text(BlockKind::heading(1), name),
            Block::new(BlockKind::PageBreak),
            Block::paragraph("Body"),
            Block::new(BlockKind::PageBreak),
            Block::new(BlockKind::PageBreak),
        ])
    };
    let (a, b, c) = (chapter("A"), chapter("B"), chapter("C"));
    let only_breaks = Document::from_blocks(vec![Block::new(BlockKind::PageBreak)]);
    let source = ExportSource::collection(
        "Book",
        [("A", &a), ("B", &b), ("", &only_breaks), ("C", &c)],
    );
    let o = DocxOptions {
        part_titles: PartTitles::Never,
        ..Default::default()
    };
    let ps = Package::new(&source, &o).paragraphs();
    let seen: Vec<(String, bool, bool)> = ps
        .iter()
        .map(|p| (p.text(), p.page_break, p.section))
        .collect();
    let row = |t: &str, page_break: bool, section: bool| (t.to_string(), page_break, section);
    assert_eq!(
        seen,
        vec![
            // The first part keeps its leading break, the last its trailing ones.
            row("A", true, false),
            row("Body", true, true),
            row("B", false, false),
            row("Body", true, true),
            row("", false, true),
            row("C", false, false),
            row("Body", true, false),
            row("", true, false),
            row("", true, false),
        ]
    );
    // A single document is exported as it is.
    let ps = Package::of(&a).paragraphs();
    assert_eq!(ps.len(), 4);
    assert!(ps[0].page_break && ps[2].page_break && ps[3].page_break);
}

#[test]
fn unusable_values_are_left_out() {
    // A font name that is empty once cleaned is not written.
    for name in ["", "  ", "\u{0}\u{1}"] {
        let ps = paragraphs(vec![Block::new(BlockKind::Paragraph).with_span(
            "x",
            InlineAttrs {
                font: Some(name.to_string()),
                ..plain()
            },
        )]);
        assert_eq!(ps[0].runs[0].font, None, "{name:?}");
    }
    // A comment without a time has no date; a real time is written.
    let mut ed = EditorState::new(Document::from_blocks(vec![Block::paragraph("one two")]));
    ed.set_selection(Selection::new(Position::new(0, 0), Position::new(0, 3)));
    let id = ed.add_comment("no time", "Ada", 0).unwrap();
    ed.add_reply(id, "negative", "Ben", -5);
    ed.add_reply(id, "real", "Cy", 1_794_391_505_000);
    let package = Package::of(&ed.into_document());
    let comments = roxmltree::Document::parse(package.part(parts::COMMENTS)).unwrap();
    let dates: Vec<Option<&str>> = comments
        .descendants()
        .filter(|n| n.has_tag_name((W, "comment")))
        .map(|n| n.attribute((W, "date")))
        .collect();
    assert_eq!(dates, vec![None, None, Some("2026-11-11T10:05:05Z")]);
    // Times before 1970 in the options are written as 1970.
    let doc = Document::new();
    let package = Package::new(
        &ExportSource::single("T", &doc),
        &DocxOptions {
            created: i64::MIN,
            modified: -1,
            ..Default::default()
        },
    );
    assert_eq!(
        package
            .part(parts::CORE)
            .matches("1970-01-01T00:00:00Z")
            .count(),
        2
    );
}

#[test]
fn pages_larger_than_word_allows_are_cut_to_its_limit() {
    let settings = DocumentSettings {
        page: PageSetup {
            paper: PaperSize::Custom {
                width: 5000.0,
                height: 14_000.0,
            },
            orientation: Orientation::Portrait,
            margins: Margins {
                top: 6000.0,
                right: 100.0,
                bottom: 6000.0,
                left: 3000.0,
            },
        },
        ..Default::default()
    };
    let doc = Document::new().with_settings(settings);
    let s = &Package::of(&doc).sections()[0];
    // 22 inches is 31680 twips.
    assert_eq!((s.0, s.1), (31_680, 31_680));
    let (top, right, bottom, left) = (s.3, s.4, s.5, s.6);
    assert!(left + right <= 31_680 - 1440, "{left} + {right}");
    assert!(top + bottom <= 31_680 - 1440, "{top} + {bottom}");
    assert!(top > 0 && left > right);
    // An ordinary page is untouched.
    let s = &Package::of(&Document::new()).sections()[0];
    assert_eq!(
        (s.0, s.1, s.3, s.4, s.5, s.6),
        (11_906, 16_838, 1440, 1440, 1440, 1440)
    );
}

// ----- the proofing language ---------------------------------------------------------------------

/// A document with a spelling language (`None`: it follows the app).
fn in_language(language: Option<&str>, blocks: Vec<Block>) -> Document {
    let settings = DocumentSettings {
        spelling_language: language.and_then(SpellingLanguage::language),
        ..DocumentSettings::default()
    };
    Document::from_blocks(blocks).with_settings(settings)
}

/// The `w:lang` of the document defaults, as (attribute, tag) pairs.
fn default_languages(package: &Package) -> Vec<(String, String)> {
    let styles = roxmltree::Document::parse(package.part(parts::STYLES)).unwrap();
    let defaults = styles
        .descendants()
        .find(|n| n.has_tag_name((W, "rPrDefault")))
        .expect("document defaults");
    languages(defaults)
}

/// Every `w:lang` below `node`, as (attribute, tag) pairs.
fn languages(node: Node<'_, '_>) -> Vec<(String, String)> {
    node.descendants()
        .filter(|n| n.has_tag_name((W, "lang")))
        .flat_map(|n| {
            n.attributes()
                .map(|a| (a.name().to_string(), a.value().to_string()))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// For every run with text: its text and its `w:lang` value, if any.
fn run_languages(package: &Package) -> Vec<(String, Option<String>)> {
    let document = roxmltree::Document::parse(package.part(parts::DOCUMENT)).unwrap();
    document
        .descendants()
        .filter(|n| n.has_tag_name((W, "r")))
        .filter_map(|r| {
            let text: String = r
                .children()
                .filter(|n| n.has_tag_name((W, "t")))
                .filter_map(|n| n.text())
                .collect();
            let lang = languages(r).into_iter().next().map(|(_, tag)| tag);
            (!text.is_empty()).then_some((text, lang))
        })
        .collect()
}

#[test]
fn a_fixed_spelling_language_is_the_proofing_language() {
    let text = || vec![Block::paragraph("Colour and harbour")];
    let pair = |attribute: &str, tag: &str| vec![(attribute.to_string(), tag.to_string())];
    for (setting, expected) in [
        (Some("en_GB"), pair("val", "en-GB")),
        (Some("pt_BR"), pair("val", "pt-BR")),
        // A language without a region gets the one Word's tools are named
        // after.
        (Some("de"), pair("val", "de-DE")),
        (Some("en"), pair("val", "en-US")),
        (Some("nb"), pair("val", "nb-NO")),
        // The script decides which of Word's three languages it is.
        (Some("he"), pair("bidi", "he-IL")),
        (Some("ars"), pair("bidi", "ar-SA")),
        (Some("ko"), pair("eastAsia", "ko-KR")),
        // Not fixed: the reader decides, as before.
        (None, vec![]),
        (Some("auto"), vec![]),
        // An identifier that is no language.
        (Some("x_YY"), vec![]),
        (Some("Multilingual"), vec![]),
    ] {
        let doc = in_language(setting, text());
        let package = Package::of(&doc);
        assert_eq!(default_languages(&package), expected, "{setting:?}");
        // The styles carry it: no run repeats it.
        assert_eq!(
            run_languages(&package),
            [("Colour and harbour".to_string(), None)],
            "{setting:?}"
        );
    }
    // Without a language the package is byte for byte what it was.
    let plain_doc = Document::from_blocks(text());
    let source = ExportSource::single("Test", &plain_doc);
    let automatic = in_language(Some("auto"), text());
    assert_eq!(
        to_docx(&source, &DocxOptions::default()),
        to_docx(
            &ExportSource::single("Test", &automatic),
            &DocxOptions::default()
        )
    );
    assert!(
        !Package::of(&plain_doc)
            .part(parts::STYLES)
            .contains("w:lang")
    );
    // `w:lang` is the last child of the default run properties, where the
    // schema wants it (after the sizes).
    let package = Package::of(&in_language(Some("en_GB"), text()));
    assert!(
        package
            .part(parts::STYLES)
            .contains("<w:szCs w:val=\"34\"/><w:lang w:val=\"en-GB\"/></w:rPr></w:rPrDefault>"),
        "{}",
        &package.part(parts::STYLES)[..600]
    );
}

#[test]
fn every_document_of_a_collection_keeps_its_own_proofing_language() {
    let chapter = |language: Option<&str>, name: &str| {
        in_language(
            language,
            vec![
                Block::with_text(BlockKind::heading(1), name),
                Block::paragraph(&format!("{name} body ")).with_span(
                    "code",
                    InlineAttrs {
                        code: true,
                        ..plain()
                    },
                ),
                Block::with_text(BlockKind::todo(), &format!("{name} todo")),
                Block::with_text(BlockKind::code(), &format!("{name} block")),
            ],
        )
    };
    // Every chapter in the same language: the styles carry it, no run does.
    let (a, b) = (chapter(Some("en_GB"), "one"), chapter(Some("en_GB"), "two"));
    let package = Package::new(
        &ExportSource::collection("Book", [("One", &a), ("Two", &b)]),
        &DocxOptions::default(),
    );
    assert_eq!(
        default_languages(&package),
        [("val".to_string(), "en-GB".to_string())]
    );
    assert!(run_languages(&package).iter().all(|(_, l)| l.is_none()));

    // Different languages, one chapter without: nothing in the styles, and
    // each chapter with a language says so on its own runs of text.
    let (fr, none, de, auto) = (
        chapter(Some("fr"), "un"),
        chapter(None, "plain"),
        chapter(Some("de_CH"), "eins"),
        chapter(Some("auto"), "any"),
    );
    let source = ExportSource::collection(
        "Book",
        [("Un", &fr), ("Plain", &none), ("Eins", &de), ("Any", &auto)],
    );
    let options = DocxOptions {
        part_titles: PartTitles::Always,
        ..Default::default()
    };
    let package = Package::new(&source, &options);
    assert_eq!(default_languages(&package), []);
    let runs = run_languages(&package);
    let of = |text: &str| -> Option<String> {
        runs.iter()
            .find(|(t, _)| t == text)
            .unwrap_or_else(|| panic!("no run {text:?} in {runs:?}"))
            .1
            .clone()
    };
    for (text, expected) in [
        ("un", Some("fr-FR")),
        ("un body ", Some("fr-FR")),
        ("un todo", Some("fr-FR")),
        ("plain", None),
        ("plain body ", None),
        ("eins", Some("de-CH")),
        ("eins body ", Some("de-CH")),
        ("eins todo", Some("de-CH")),
        ("any", None),
        ("any body ", None),
        // Code is not prose: no language (it is marked as not to be
        // proofed), nor has the ballot box of a to-do.
        ("code", None),
        ("un block", None),
        ("eins block", None),
        ("\u{2610}", None),
    ] {
        assert_eq!(of(text).as_deref(), expected, "{text}");
    }
    // The title put above a chapter is in the chapter's language.
    assert_eq!(of("Un").as_deref(), Some("fr-FR"));
    assert_eq!(of("Eins").as_deref(), Some("de-CH"));
    assert_eq!(of("Plain"), None);
    // `w:lang` closes the run properties, after everything else.
    let document = package.part(parts::DOCUMENT);
    assert!(document.contains("<w:lang w:val=\"fr-FR\"/></w:rPr><w:t"));
    // A chapter alone is the same text with the language in the styles.
    let alone = Package::of(&de);
    assert_eq!(
        default_languages(&alone),
        [("val".to_string(), "de-CH".to_string())]
    );
    assert!(run_languages(&alone).iter().all(|(_, l)| l.is_none()));
}

// ----- tables -----------------------------------------------------------------------------

fn table_block(
    rows: &[&[&str]],
    header: bool,
    aligns: &[Alignment],
    widths: Option<&[u16]>,
) -> Block {
    let mut table = innerword_core::Table::new(aligns.len(), header).with_widths(widths);
    for (i, a) in aligns.iter().enumerate() {
        table = table.with_align(i, *a);
    }
    Block::table_with_cells(
        table,
        rows.iter()
            .map(|row| row.iter().map(|t| Block::paragraph(t)).collect())
            .collect(),
    )
}

/// The text width of the first section, in twips.
fn text_width(document: &roxmltree::Document<'_>) -> i32 {
    let size = document
        .descendants()
        .find(|n| n.has_tag_name((W, "pgSz")))
        .unwrap();
    let margins = document
        .descendants()
        .find(|n| n.has_tag_name((W, "pgMar")))
        .unwrap();
    let get = |n: Node<'_, '_>, a: &str| n.attribute((W, a)).unwrap().parse::<i32>().unwrap();
    get(size, "w") - get(margins, "left") - get(margins, "right")
}

#[test]
fn the_docx_has_the_grid_the_header_and_the_borders() {
    let doc = Document::from_blocks(vec![
        Block::paragraph("Before"),
        table_block(
            &[
                &["Item", "Price", "Note"],
                &["Ink", "12", ""],
                &["Pen", "3", "x"],
            ],
            true,
            &[Alignment::Left, Alignment::Right, Alignment::Center],
            None,
        ),
        Block::paragraph("After"),
    ]);
    let package = Package::of(&doc);
    let xml = package.part(parts::DOCUMENT);
    let document = roxmltree::Document::parse(xml).unwrap();
    let body = document
        .descendants()
        .find(|n| n.has_tag_name((W, "body")))
        .unwrap();
    // The table stands between its two paragraphs, as a block of the body.
    let order: Vec<&str> = body
        .children()
        .filter(|n| n.is_element())
        .map(|n| n.tag_name().name())
        .collect();
    assert_eq!(order, ["p", "tbl", "p", "sectPr"]);
    let tbl = child(body, "tbl").unwrap();
    // Properties: the width, the thin rules all round, a fixed layout and the
    // padding of a cell.
    let pr = child(tbl, "tblPr").unwrap();
    let width = text_width(&document);
    let tbl_w = child(pr, "tblW").unwrap();
    assert_eq!(tbl_w.attribute((W, "type")), Some("dxa"));
    assert_eq!(tbl_w.attribute((W, "w")), Some(width.to_string().as_str()));
    let borders = child(pr, "tblBorders").unwrap();
    let sides: Vec<&str> = borders
        .children()
        .filter(|n| n.is_element())
        .map(|n| n.tag_name().name())
        .collect();
    assert_eq!(
        sides,
        ["top", "left", "bottom", "right", "insideH", "insideV"]
    );
    for side in borders.children().filter(|n| n.is_element()) {
        assert_eq!(side.attribute((W, "val")), Some("single"));
        assert_eq!(side.attribute((W, "sz")), Some("4"));
        assert_eq!(side.attribute((W, "color")), Some("CDC5B8"));
    }
    assert_eq!(val(pr, "tblLayout"), None);
    assert_eq!(
        child(pr, "tblLayout").unwrap().attribute((W, "type")),
        Some("fixed")
    );
    let mar = child(pr, "tblCellMar").unwrap();
    let pads: Vec<(&str, &str)> = mar
        .children()
        .filter(|n| n.is_element())
        .map(|n| (n.tag_name().name(), n.attribute((W, "w")).unwrap()))
        .collect();
    assert_eq!(
        pads,
        [
            ("top", "80"),
            ("left", "120"),
            ("bottom", "80"),
            ("right", "120")
        ]
    );
    // The grid: one column each, equal, adding up to the table's width.
    let grid: Vec<i32> = child(tbl, "tblGrid")
        .unwrap()
        .children()
        .filter(|n| n.has_tag_name((W, "gridCol")))
        .map(|n| n.attribute((W, "w")).unwrap().parse().unwrap())
        .collect();
    assert_eq!(grid.len(), 3);
    assert_eq!(grid.iter().sum::<i32>(), width);
    // The table's own equal widths are thousandths, the last taking the rest.
    assert!(
        grid.iter().max().unwrap() - grid.iter().min().unwrap() <= width / 100,
        "{grid:?}"
    );
    // Rows: three, none splits over a page, only the first repeats.
    let rows: Vec<Node<'_, '_>> = tbl
        .children()
        .filter(|n| n.has_tag_name((W, "tr")))
        .collect();
    assert_eq!(rows.len(), 3);
    for (i, row) in rows.iter().enumerate() {
        let pr = child(*row, "trPr").unwrap();
        assert!(child(pr, "cantSplit").is_some(), "row {i}");
        assert_eq!(child(pr, "tblHeader").is_some(), i == 0, "row {i}");
    }
    // Cells: as wide as their column, each one paragraph with the column's
    // alignment and no space of its own; a tint and a double rule under the
    // header, and the same rule over the row below it.
    let texts = [
        ["Item", "Price", "Note"],
        ["Ink", "12", ""],
        ["Pen", "3", "x"],
    ];
    let aligns = [None, Some("right"), Some("center")];
    for (r, row) in rows.iter().enumerate() {
        let cells: Vec<Node<'_, '_>> = row
            .children()
            .filter(|n| n.has_tag_name((W, "tc")))
            .collect();
        assert_eq!(cells.len(), 3);
        for (c, cell) in cells.iter().enumerate() {
            let pr = child(*cell, "tcPr").unwrap();
            let w = child(pr, "tcW").unwrap();
            assert_eq!(w.attribute((W, "w")), Some(grid[c].to_string().as_str()));
            let shaded = child(pr, "shd");
            assert_eq!(shaded.is_some(), r == 0, "cell {r},{c}");
            if let Some(shd) = shaded {
                assert_eq!(shd.attribute((W, "fill")), Some("EFE9DF"));
            }
            let rule = child(pr, "tcBorders").and_then(|b| b.children().find(|n| n.is_element()));
            match r {
                0 => {
                    let rule = rule.unwrap();
                    assert_eq!(rule.tag_name().name(), "bottom");
                    assert_eq!(rule.attribute((W, "val")), Some("double"));
                }
                1 => {
                    let rule = rule.unwrap();
                    assert_eq!(rule.tag_name().name(), "top");
                    assert_eq!(rule.attribute((W, "val")), Some("double"));
                }
                _ => assert!(rule.is_none()),
            }
            let paragraphs: Vec<Node<'_, '_>> = cell
                .children()
                .filter(|n| n.has_tag_name((W, "p")))
                .collect();
            assert_eq!(paragraphs.len(), 1, "a cell is one paragraph");
            let p = paragraphs[0];
            let ppr = child(p, "pPr").unwrap();
            assert_eq!(val(ppr, "jc"), aligns[c], "cell {r},{c}");
            let spacing = child(ppr, "spacing").unwrap();
            assert_eq!(spacing.attribute((W, "before")), Some("0"));
            assert_eq!(spacing.attribute((W, "after")), Some("0"));
            let text: String = p
                .descendants()
                .filter(|n| n.has_tag_name((W, "t")))
                .filter_map(|n| n.text())
                .collect();
            assert_eq!(text, texts[r][c]);
        }
    }
    // The paragraphs around it are the body's.
    let ps = package.paragraphs();
    assert_eq!(
        ps.iter().map(|p| p.text()).collect::<Vec<_>>(),
        ["Before", "After"]
    );

    // Without a header: no repeating row, no tint, no double rule.
    let doc = Document::from_blocks(vec![table_block(
        &[&["a", "b"], &["c", "d"]],
        false,
        &[Alignment::Left, Alignment::Left],
        None,
    )]);
    let package = Package::of(&doc);
    let xml = package.part(parts::DOCUMENT);
    assert!(!xml.contains("tblHeader"), "{xml}");
    assert!(!xml.contains("w:shd"), "{xml}");
    assert!(!xml.contains("double"), "{xml}");
    assert!(xml.contains("cantSplit"));
    // A table at the end of the body is followed by a paragraph, which the
    // section's properties need, and two tables are never one.
    let doc = Document::from_blocks(vec![
        table_block(&[&["a"]], true, &[Alignment::Left], None),
        table_block(&[&["b"]], true, &[Alignment::Left], None),
    ]);
    let package = Package::of(&doc);
    let document = roxmltree::Document::parse(package.part(parts::DOCUMENT)).unwrap();
    let body = document
        .descendants()
        .find(|n| n.has_tag_name((W, "body")))
        .unwrap();
    let order: Vec<&str> = body
        .children()
        .filter(|n| n.is_element())
        .map(|n| n.tag_name().name())
        .collect();
    assert_eq!(order, ["tbl", "p", "tbl", "p", "sectPr"]);
}

#[test]
fn the_docx_writes_set_widths_and_equal_ones() {
    let grid_of = |widths: Option<&[u16]>, columns: usize| {
        let aligns = vec![Alignment::Left; columns];
        let row: Vec<&str> = vec!["x"; columns];
        let doc = Document::from_blocks(vec![table_block(&[&row], true, &aligns, widths)]);
        let package = Package::of(&doc);
        let document = roxmltree::Document::parse(package.part(parts::DOCUMENT)).unwrap();
        let width = text_width(&document);
        let tbl = document
            .descendants()
            .find(|n| n.has_tag_name((W, "tbl")))
            .unwrap();
        let grid: Vec<i32> = child(tbl, "tblGrid")
            .unwrap()
            .children()
            .filter(|n| n.has_tag_name((W, "gridCol")))
            .map(|n| n.attribute((W, "w")).unwrap().parse().unwrap())
            .collect();
        let cells: Vec<i32> = tbl
            .descendants()
            .filter(|n| n.has_tag_name((W, "tcW")))
            .map(|n| n.attribute((W, "w")).unwrap().parse().unwrap())
            .collect();
        assert_eq!(cells, grid, "a cell is as wide as its column");
        (width, grid)
    };
    // No widths set: equal shares of the text width, however many.
    for columns in [1usize, 2, 3, 7, 20] {
        let (width, grid) = grid_of(None, columns);
        assert_eq!(grid.iter().sum::<i32>(), width, "{columns} columns");
        let (min, max) = (grid.iter().min().unwrap(), grid.iter().max().unwrap());
        assert!(max - min <= width / 100, "{columns} columns: {grid:?}");
    }
    // Widths set, in thousandths: the shares of the text width.
    let (width, grid) = grid_of(Some(&[250, 750]), 2);
    assert_eq!(grid.iter().sum::<i32>(), width);
    assert_eq!(grid[0], width / 4);
    let (width, grid) = grid_of(Some(&[100, 300, 600]), 3);
    assert_eq!(grid.iter().sum::<i32>(), width);
    assert_eq!(grid[0], width / 10);
    assert_eq!(grid[1], width * 4 / 10 - width / 10);
    // The widths in force are written, not the fact that they were set: a
    // table that has equal ones set and one that has none are the same.
    let (_, set) = grid_of(Some(&[500, 500]), 2);
    let (_, unset) = grid_of(None, 2);
    assert_eq!(set, unset);
    // The page's own width follows its setup.
    let wide = Document::from_blocks(vec![table_block(
        &[&["a", "b"]],
        true,
        &[Alignment::Left; 2],
        None,
    )])
    .with_settings(DocumentSettings {
        page: PageSetup {
            paper: PaperSize::UsLetter,
            orientation: Orientation::Landscape,
            ..PageSetup::default()
        },
        ..DocumentSettings::default()
    });
    let package = Package::of(&wide);
    let document = roxmltree::Document::parse(package.part(parts::DOCUMENT)).unwrap();
    let tbl_w = document
        .descendants()
        .find(|n| n.has_tag_name((W, "tblW")))
        .unwrap();
    assert_eq!(
        tbl_w.attribute((W, "w")),
        Some(text_width(&document).to_string().as_str())
    );
}

#[test]
fn a_comment_and_a_link_in_a_cell_are_marked_inside_that_cell() {
    let linked = Block::new(BlockKind::Paragraph).with_span("site", link("https://example.com"));
    let table = Block::table_with_cells(
        innerword_core::Table::new(2, true),
        vec![
            vec![Block::paragraph("Head"), Block::paragraph("Words")],
            vec![linked, Block::paragraph("a commented word")],
        ],
    );
    let mut ed = EditorState::new(Document::from_blocks(vec![table]));
    let text = ed.document().blocks()[0].text().to_string();
    let at = text.find("commented").unwrap();
    ed.set_selection(Selection::new(
        Position::new(0, at),
        Position::new(0, at + "commented".len()),
    ));
    ed.add_comment("Which one?", "Ada", 1).unwrap();
    let package = Package::of(&ed.into_document());
    let document = roxmltree::Document::parse(package.part(parts::DOCUMENT)).unwrap();
    let cells: Vec<Node<'_, '_>> = document
        .descendants()
        .filter(|n| n.has_tag_name((W, "tc")))
        .collect();
    assert_eq!(cells.len(), 4);
    for (i, cell) in cells.iter().enumerate() {
        let starts = cell
            .descendants()
            .filter(|n| n.has_tag_name((W, "commentRangeStart")))
            .count();
        let ends = cell
            .descendants()
            .filter(|n| n.has_tag_name((W, "commentRangeEnd")))
            .count();
        let links = cell
            .descendants()
            .filter(|n| n.has_tag_name((W, "hyperlink")))
            .count();
        assert_eq!(
            (starts, ends),
            if i == 3 { (1, 1) } else { (0, 0) },
            "cell {i}"
        );
        assert_eq!(links, usize::from(i == 2), "cell {i}");
    }
    assert!(package.has(parts::COMMENTS));
}
