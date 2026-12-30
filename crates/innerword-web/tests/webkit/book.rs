//! The reader of books in WebKit (`docs/books-design.md`, section 5): the bundle of
//! `innerword-book-web` under the policy of a book's view, with small books made when a case
//! runs. A Kindle book of the newer kind (AZW3) cannot be made in a few lines; it goes through
//! the same file of foliate-js as the older one here.

use std::io::Write as _;

use super::board::call as ask;
use super::*;

use innerword_book::{Note, NoteKind, Place};
use innerword_book_web::{
    Assets, BOOK_JSON, BOOK_PATH, BRIDGE_NAME, Opening, Settings, Theme,
    bridge::{self, By, ErrorCode, Layout, MAX_MESSAGE_BYTES, Message, Placed, Status, Tab, Tool},
    calls::{self, Call, Changed, FindAnswer, MarkKind, Marked, Turn, Went, ZoomTo, Zoomed},
    settings::{Color, Fit, Flow, Font, Zoom},
};
use innerword_web::{BOOK_CONTENT_SECURITY_POLICY, Bridge, LargeFile};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

// ---------------------------------------------------------------------------
// Books.

fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        let method = if *name == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        zip.start_file(
            *name,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The paragraphs of a chapter, each with words of its own.
fn paragraphs(chapter: usize) -> Vec<String> {
    (1..=30)
        .map(|n| {
            format!(
                "Paragraph {n} of chapter {chapter}. The boat went down the river past the mill, \
                 and nobody on the bank looked up, because the evening was warm and the bells had \
                 stopped an hour before. It was the {n}th time that somebody had said so."
            )
        })
        .collect()
}

const CHAPTERS: usize = 4;

fn chapter_html(chapter: usize) -> String {
    let text: String = paragraphs(chapter)
        .iter()
        .map(|p| format!("<p>{p}</p>"))
        .collect();
    format!("<h1>Chapter {chapter}</h1>{text}")
}

/// An EPUB whose pages stand still, as a book of pictures has them.
fn fixed_epub() -> Vec<u8> {
    let pages: Vec<String> = (1..=10)
        .map(|n| {
            format!(
                r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>{n}</title><meta name="viewport" content="width=600, height=800"/></head><body><p style="position:absolute;left:60px;top:80px">Picture {n} of the river</p></body></html>"#
            )
        })
        .collect();
    epub_of(
        &pages,
        &[],
        r#"<meta property="rendition:layout">pre-paginated</meta><meta property="rendition:spread">none</meta>"#,
    )
}

fn epub(sections: &[String], more: &[(&str, &[u8])]) -> Vec<u8> {
    epub_of(sections, more, "")
}

/// A section with these words is named by the book and is not in its file.
const NOT_THERE: &str = "a section that is not there";

/// An EPUB of these sections (the body of each, or a whole document when it begins as one).
fn epub_of(sections: &[String], more: &[(&str, &[u8])], says: &str) -> Vec<u8> {
    let whole: Vec<(String, String)> = sections
        .iter()
        .enumerate()
        .map(|(n, body)| {
            let text = if body.starts_with("<html") {
                body.clone()
            } else {
                format!(
                    r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>{n}</title></head><body>{body}</body></html>"#
                )
            };
            (format!("s{n}.xhtml"), text)
        })
        .collect();
    let manifest: String = (0..whole.len())
        .map(|n| {
            format!(r#"<item id="s{n}" href="s{n}.xhtml" media-type="application/xhtml+xml"/>"#)
        })
        .collect();
    let spine: String = (0..whole.len())
        .map(|n| format!(r#"<itemref idref="s{n}"/>"#))
        .collect();
    let nav: String = (0..whole.len())
        .map(|n| format!(r#"<li><a href="s{n}.xhtml">Chapter {}</a></li>"#, n + 1))
        .collect();
    let package = format!(
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="i"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="i">x</dc:identifier><dc:title>The River</dc:title><dc:creator>Ann Writer</dc:creator><dc:language>en</dc:language>{says}</metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>{manifest}</manifest><spine>{spine}</spine></package>"#
    );
    let nav = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol>{nav}</ol></nav></body></html>"#
    );
    const CONTAINER: &[u8] = br#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
    let mut files: Vec<(&str, &[u8])> = vec![
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER),
        ("content.opf", package.as_bytes()),
        ("nav.xhtml", nav.as_bytes()),
    ];
    files.extend(
        whole
            .iter()
            .filter(|(_, text)| !text.contains(NOT_THERE))
            .map(|(n, t)| (n.as_str(), t.as_bytes())),
    );
    files.extend_from_slice(more);
    zipped(&files)
}

fn river_epub() -> Vec<u8> {
    let chapters: Vec<String> = (1..=CHAPTERS).map(chapter_html).collect();
    epub(&chapters, &[])
}

fn fb2() -> Vec<u8> {
    let body: String = (1..=CHAPTERS)
        .map(|n| {
            let text: String = paragraphs(n)
                .iter()
                .map(|p| format!("<p>{p}</p>"))
                .collect();
            format!("<section><title><p>Chapter {n}</p></title>{text}</section>")
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0"><description><title-info><genre>prose</genre><author><first-name>Ann</first-name><last-name>Writer</last-name></author><book-title>The River</book-title><lang>en</lang></title-info></description><body>{body}</body></FictionBook>"#
    )
    .into_bytes()
}

/// A Kindle book of the older kind, its text not packed.
fn mobi() -> Vec<u8> {
    let text = format!(
        "<html><head></head><body>{}</body></html>",
        (1..=CHAPTERS)
            .map(chapter_html)
            .collect::<Vec<_>>()
            .join("<mbp:pagebreak/>")
    )
    .into_bytes();
    let records: Vec<&[u8]> = text.chunks(4096).collect();
    let title = b"The River";
    let mut head = vec![0u8; 248];
    head[0..2].copy_from_slice(&1u16.to_be_bytes());
    head[4..8].copy_from_slice(&(text.len() as u32).to_be_bytes());
    head[8..10].copy_from_slice(&(records.len() as u16).to_be_bytes());
    head[10..12].copy_from_slice(&4096u16.to_be_bytes());
    head[16..20].copy_from_slice(b"MOBI");
    head[20..24].copy_from_slice(&232u32.to_be_bytes());
    head[24..28].copy_from_slice(&2u32.to_be_bytes());
    head[28..32].copy_from_slice(&65_001u32.to_be_bytes());
    head[36..40].copy_from_slice(&6u32.to_be_bytes());
    head[84..88].copy_from_slice(&248u32.to_be_bytes());
    head[88..92].copy_from_slice(&(title.len() as u32).to_be_bytes());
    head[95] = 9; // English
    head[108..112].copy_from_slice(&(records.len() as u32 + 1).to_be_bytes());
    head[244..248].copy_from_slice(&u32::MAX.to_be_bytes());
    head.extend_from_slice(title);
    head.extend_from_slice(&[0; 4]);

    let mut file = b"The_River".to_vec();
    file.resize(60, 0);
    file.extend_from_slice(b"BOOKMOBI");
    file.extend_from_slice(&[0; 8]);
    file.extend_from_slice(&(records.len() as u16 + 1).to_be_bytes());
    let mut at = 78 + 8 * (records.len() + 1) + 2;
    for record in std::iter::once(&head[..]).chain(records.iter().copied()) {
        file.extend_from_slice(&(at as u32).to_be_bytes());
        file.extend_from_slice(&[0; 4]);
        at += record.len();
    }
    file.extend_from_slice(&[0; 2]);
    file.extend_from_slice(&head);
    file.extend_from_slice(&text);
    file
}

/// A PDF of `pages` pages of A5 with lines of text in one of the fonts every reader has; the
/// heading of each is a link to the web.
fn pdf(pages: usize) -> Vec<u8> {
    let pages: Vec<(String, String)> = (1..=pages)
        .map(|page| {
            let mut text = format!("BT /F1 20 Tf 50 530 Td (Page {page} of the river) Tj ET\n");
            for line in 0..20 {
                text += &format!(
                    "BT /F1 12 Tf 50 {} Td (Line {line} on page {page}, where the boat went past the mill.) Tj ET\n",
                    490 - 22 * line
                );
            }
            let link = "<< /Type /Annot /Subtype /Link /Rect [50 525 250 550] /Border [0 0 0] /A << /S /URI /URI (https://example.com/more) >> >>";
            (text, format!("/Annots [{link}]"))
        })
        .collect();
    pdf_of(&pages)
}

/// The contents of a printed book: forty links a page, each of two pieces (the number of a
/// chapter, and its title with a gap before it) as `QuadPoints` say.
fn contents_pdf(pages: usize) -> Vec<u8> {
    let pages: Vec<(String, String)> = (0..pages)
        .map(|page| {
            let (mut text, mut links) = (String::new(), String::new());
            for line in 0..40 {
                let (low, high) = (550 - 13 * line, 560 - 13 * line);
                text += &format!(
                    "BT /F1 9 Tf 50 {} Td ({page}.{line}) Tj 60 0 Td (How the boat went past the mill) Tj ET\n",
                    low + 2
                );
                links += &format!(
                    "<< /Type /Annot /Subtype /Link /Rect [50 {low} 250 {high}] /Border [0 0 0] /QuadPoints [50 {high} 80 {high} 50 {low} 80 {low} 110 {high} 250 {high} 110 {low} 250 {low}] /A << /S /URI /URI (https://example.com/{page}/{line}) >> >> "
                );
            }
            (text, format!("/Annots [{links}]"))
        })
        .collect();
    pdf_of(&pages)
}

/// A PDF of these pages: what is drawn on each, and what else its dictionary says.
fn pdf_of(pages: &[(String, String)]) -> Vec<u8> {
    let mut objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            pages.len(),
            (0..pages.len())
                .map(|n| format!("{} 0 R", 4 + 2 * n))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"
            .to_string(),
    ];
    for (text, more) in pages {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 420 595] {more} /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            objects.len() + 2
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{text}endstream",
            text.len()
        ));
    }
    let mut file = b"%PDF-1.4\n".to_vec();
    let mut places = Vec::new();
    for (n, object) in objects.iter().enumerate() {
        places.push(file.len());
        file.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", n + 1).as_bytes());
    }
    let table = file.len();
    file.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", places.len() + 1).as_bytes(),
    );
    for place in &places {
        file.extend_from_slice(format!("{place:010} 00000 n \n").as_bytes());
    }
    file.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
            places.len() + 1
        )
        .as_bytes(),
    );
    file
}

/// A PNG of one grey, nothing packed.
fn png(width: u32, height: u32, grey: u8) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0u32, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(crc & 1)))
            })
        })
    }
    fn chunk(file: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        file.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let named: Vec<u8> = kind.iter().chain(data).copied().collect();
        file.extend_from_slice(&named);
        file.extend_from_slice(&crc(&named).to_be_bytes());
    }
    let mut row = vec![0u8];
    row.resize(width as usize + 1, grey);
    let rows: Vec<u8> = row.repeat(height as usize);
    let mut packed = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = rows.chunks(65_535).collect();
    for (n, block) in blocks.iter().enumerate() {
        packed.push(u8::from(n + 1 == blocks.len()));
        packed.extend_from_slice(&(block.len() as u16).to_le_bytes());
        packed.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        packed.extend_from_slice(block);
    }
    let (a, b) = rows.iter().fold((1u32, 0u32), |(a, b), byte| {
        let a = (a + u32::from(*byte)) % 65_521;
        (a, (b + a) % 65_521)
    });
    packed.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend_from_slice(&width.to_be_bytes());
    head.extend_from_slice(&height.to_be_bytes());
    head.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(&mut file, b"IHDR", &head);
    chunk(&mut file, b"IDAT", &packed);
    chunk(&mut file, b"IEND", &[]);
    file
}

fn comic() -> Vec<u8> {
    let pictures: Vec<(String, Vec<u8>)> = (1..=12u8)
        .map(|n| (format!("{n}.png"), png(200, 300, 20 * n)))
        .collect();
    let files: Vec<(&str, &[u8])> = pictures
        .iter()
        .map(|(name, bytes)| (name.as_str(), &bytes[..]))
        .collect();
    zipped(&files)
}

// ---------------------------------------------------------------------------
// The view of a book.

/// What the app's source answers: the bundle, `book.json`, and the book in the parts asked for.
struct BookSource {
    assets: Assets,
    json: String,
    book: Vec<u8>,
    parts: AtomicUsize,
}

impl PageSource for BookSource {
    fn file(&self, path: &str) -> Option<ServedFile> {
        if path == BOOK_JSON {
            return Some(file("application/json", self.json.as_bytes()));
        }
        let info = self.assets.get(path)?;
        Some(file(&info.media_type, &self.assets.read(path)?.ok()?))
    }
    fn large_file(&self, path: &str) -> Option<LargeFile> {
        (path == BOOK_PATH).then(|| LargeFile {
            media_type: "application/octet-stream".to_string(),
            bytes: self.book.len() as u64,
        })
    }
    fn read_part(&self, path: &str, from: u64, len: usize) -> Option<Vec<u8>> {
        self.parts.fetch_add(1, Ordering::Relaxed);
        let from = from as usize;
        (path == BOOK_PATH).then(|| self.book[from..from + len].to_vec())
    }
}

/// How a book is opened.
#[derive(Clone)]
struct How {
    kind: &'static str,
    place: Option<String>,
    furthest: Option<String>,
    notes: Vec<String>,
    settings: Settings,
    csp: &'static str,
}

impl How {
    fn new(kind: &'static str) -> How {
        How {
            kind,
            place: None,
            furthest: None,
            notes: Vec::new(),
            settings: Settings::default(),
            csp: BOOK_CONTENT_SECURITY_POLICY,
        }
    }
}

struct Book {
    view: WebPage,
    events: Rc<Events>,
    source: Arc<BookSource>,
    host: Host,
}

fn book_extras(csp: &'static str, blob_frames: bool) -> ViewExtras {
    ViewExtras {
        bridge: Some(Bridge {
            name: BRIDGE_NAME,
            max_bytes: MAX_MESSAGE_BYTES,
        }),
        one_document: true,
        csp: Some(csp),
        blob_frames,
    }
}

static NEXT: AtomicUsize = AtomicUsize::new(1);

/// The window is off screen: without this WebKit draws nothing and runs no animation frame.
fn draw_when_covered(view: &WebPage) {
    unsafe {
        let native = view.native_view() as Id;
        let _: () = msg_send![native, _setWindowOcclusionDetectionEnabled: NO];
        let _: () = msg_send![native, setHidden: YES];
        let _: () = msg_send![native, setHidden: NO];
    }
}

impl Book {
    /// A book in a view of its own; waits until it is ready, or says that it cannot be shown.
    fn open(bytes: &[u8], how: &How, rules: &Path) -> Book {
        let opening = Opening {
            kind: how.kind,
            title: "The River",
            authors: &["Ann Writer".to_string()],
            name: &format!("river.{}", how.kind),
            len: bytes.len() as u64,
            place: how.place.as_deref(),
            furthest: how.furthest.as_deref(),
            notes: &how.notes,
            settings: &how.settings,
            theme: Theme::Paper,
        };
        let source = Arc::new(BookSource {
            assets: Assets::find().expect("the reader's bundle"),
            json: opening.to_json(),
            book: bytes.to_vec(),
            parts: AtomicUsize::new(0),
        });
        let host = Host::new();
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let (view, events) = host.board_from(
            &format!("book-{n}-1700000000000"),
            source.clone(),
            book_extras(how.csp, true),
            rules,
        );
        draw_when_covered(&view);
        let book = Book {
            view,
            events,
            source,
            host,
        };
        book.until(|m| matches!(m, Message::Ready(_) | Message::Error { .. }));
        book.view.focus();
        book
    }

    fn messages(&self) -> Vec<Result<Message, String>> {
        self.events
            .messages
            .borrow()
            .iter()
            .map(|body| bridge::parse(body))
            .collect()
    }

    /// Waits until a message `found`.
    fn until(&self, found: impl Fn(&Message) -> bool) -> bool {
        testing::run_until(Duration::from_secs(20), || {
            self.messages().iter().flatten().any(&found)
        })
    }

    fn call(&self, call: Call) -> Result<String, String> {
        ask(&self.view, &call.body(), &call.argument())
    }

    fn answer<T: serde::de::DeserializeOwned>(&self, call: Call) -> Result<T, String> {
        calls::answer(&self.call(call)?)
    }

    /// Does `call`; what the page says against it is a note of the run.
    fn does(&self, call: Call) {
        if let Err(why) = self.call(call.clone()).and_then(|text| calls::done(&text)) {
            println!("webkit: note: {call:?}: {why}");
        }
    }

    /// The place the page would tell the app now.
    fn placed(&self) -> Option<Placed> {
        let collected = calls::collected(&self.call(Call::Collect).ok()?).ok()?;
        collected.messages.into_iter().find_map(|m| match m {
            Message::Place(placed) => Some(placed),
            _ => None,
        })
    }

    fn place(&self) -> String {
        self.placed()
            .map(|placed| placed.place.get().to_string())
            .unwrap_or_default()
    }

    fn status(&self) -> Option<Status> {
        self.messages().into_iter().rev().find_map(|m| match m {
            Ok(Message::Status(status)) => Some(status),
            _ => None,
        })
    }

    /// Every note as it was posted last, those that are gone left out, in the order they came.
    fn notes(&self) -> Vec<Note> {
        let mut notes: Vec<Note> = Vec::new();
        for message in self.messages().into_iter().flatten() {
            match message {
                Message::Note { note, .. } => {
                    let note = Note::from_json(note.get()).expect("a note the library takes");
                    match notes.iter_mut().find(|known| known.uid == note.uid) {
                        Some(known) => *known = note,
                        None => notes.push(note),
                    }
                }
                Message::NoteGone { uid, .. } => notes.retain(|note| note.uid != uid),
                _ => {}
            }
        }
        notes
    }

    fn js(&self, body: &str) -> String {
        ask(&self.view, body, "").unwrap_or_else(|why| format!("failed: {why}"))
    }

    /// The pointer pressed at the first of these points, moved over the others, and released.
    fn drag(&self, points: &[(f64, f64)]) {
        let (first, last) = (points[0], points[points.len() - 1]);
        self.host.mouse(5, first.0, first.1);
        self.host.mouse(1, first.0, first.1);
        wait(Duration::from_millis(20));
        for (x, y) in &points[1..] {
            self.host.mouse(6, *x, *y);
            wait(Duration::from_millis(8));
        }
        self.host.mouse(2, last.0, last.1);
        wait(Duration::from_millis(80));
    }

    fn press(&self, keys: &str) {
        for c in keys.chars() {
            let code = match c {
                '\u{1b}' => 53,
                '\u{7f}' => 51,
                '\u{f703}' => 124,
                '\u{f702}' => 123,
                _ => 0,
            };
            self.host.key(true, code, &c.to_string(), 0);
            self.host.key(false, code, &c.to_string(), 0);
            wait(Duration::from_millis(20));
        }
        wait(Duration::from_millis(60));
    }

    fn resize(&self, width: f64, height: f64) {
        self.view.set_frame(Rect {
            x: 0.,
            y: 0.,
            width,
            height,
        });
        wait(Duration::from_millis(400));
    }

    /// What is wrong with what the page posted: a message nobody reads, a place or a note the
    /// library would not take, an error.
    fn wrong(&self) -> Vec<String> {
        self.messages()
            .into_iter()
            .filter_map(|message| match message {
                Err(why) => Some(why),
                Ok(Message::Error { code, message }) => Some(format!("{code:?}: {message}")),
                Ok(Message::Place(placed)) => Place::from_json(placed.place.get())
                    .err()
                    .map(|why| format!("{}: {why}", placed.place.get())),
                Ok(Message::Note { note, .. }) => Note::from_json(note.get())
                    .err()
                    .map(|why| format!("a note: {why}")),
                Ok(_) => None,
            })
            .collect()
    }
}

/// Whether two places are the same: the same words, or the same height on the same page to
/// less than a line.
fn same(one: &str, other: &str) -> bool {
    let read = |text: &str| Place::from_json(text).map(|p| p.to_json());
    let (Ok(one), Ok(other)) = (read(one), read(other)) else {
        return false;
    };
    let (one, other): (serde_json::Value, serde_json::Value) = (
        serde_json::from_str(&one).unwrap(),
        serde_json::from_str(&other).unwrap(),
    );
    match (one["page"].as_u64(), other["page"].as_u64()) {
        (Some(a), Some(b)) => {
            a == b
                && (one["y"].as_f64().unwrap_or(0.) - other["y"].as_f64().unwrap_or(0.)).abs()
                    < 0.01
        }
        _ => one["cfi"].is_string() && one["cfi"] == other["cfi"],
    }
}

// ---------------------------------------------------------------------------
// The cases.

pub(super) fn every_format_opens_and_keeps_its_place(report: &mut Report, rules: &Path) {
    let books: [(&'static str, &'static str, Vec<u8>, Layout); 7] = [
        ("pdf", "pdf", pdf(24), Layout::Fixed),
        ("epub", "epub", river_epub(), Layout::Flowing),
        ("epub of still pages", "epub", fixed_epub(), Layout::Fixed),
        ("mobi", "mobi", mobi(), Layout::Flowing),
        ("fb2", "fb2", fb2(), Layout::Flowing),
        (
            "fbz",
            "fbz",
            zipped(&[("river.fb2", &fb2())]),
            Layout::Flowing,
        ),
        ("cbz", "cbz", comic(), Layout::Fixed),
    ];
    for (name, kind, bytes, layout) in &books {
        // The reader is given what the library would take.
        let told = innerword_book::sniff(&mut std::io::Cursor::new(bytes));
        report.check(
            told.as_ref().is_ok_and(|told| told.kind.as_str() == *kind),
            &format!("{name}: the made book is one the library takes ({told:?})"),
        );
        let book = Book::open(bytes, &How::new(kind), rules);
        let ready = book.messages().into_iter().flatten().find_map(|m| match m {
            Message::Ready(ready) => Some(ready),
            _ => None,
        });
        report.check(
            ready.as_ref().is_some_and(|ready| {
                ready.layout == *layout && (ready.pages > 0) == (*layout == Layout::Fixed)
            }),
            &format!("{name}: it opens ({ready:?})"),
        );
        if ready.is_none() {
            report.note(&format!("{name}: {:?}", book.wrong()));
            continue;
        }
        let first = book.place();
        for _ in 0..5 {
            book.does(Call::Turn(Turn::Next));
        }
        book.does(Call::Turn(Turn::Previous));
        let kept = book.placed();
        let place = kept
            .as_ref()
            .map(|placed| placed.place.get().to_string())
            .unwrap_or_default();
        report.check(
            kept.as_ref()
                .is_some_and(|placed| placed.fraction > 0. && placed.by == By::Reading)
                && !same(&first, &place),
            &format!("{name}: turning pages is reading on ({kept:?})"),
        );

        // Whatever changes how it looks, the same words stay at the top.
        let looks = |change: &dyn Fn(&mut Settings)| {
            let mut settings = Settings::default();
            change(&mut settings);
            settings
        };
        let mut moved = Vec::new();
        let mut holds = |what: &str| {
            wait(Duration::from_millis(150));
            let now = book.place();
            if !same(&place, &now) {
                moved.push(format!("{what}: {now}"));
            }
        };
        for (what, settings) in [
            ("larger text", looks(&|s| s.size = 160)),
            ("other letters", looks(&|s| s.font = Font::Charter)),
            ("wider lines", looks(&|s| s.line = Some(2.))),
            ("scrolling", looks(&|s| s.flow = Flow::Scroll)),
            ("two columns", looks(&|s| s.columns = 2)),
            ("a whole page", looks(&|s| s.zoom = Zoom::Fit(Fit::Page))),
            ("200 %", looks(&|s| s.zoom = Zoom::Percent(200))),
            ("as it was", Settings::default()),
        ] {
            book.does(Call::Settings(settings));
            holds(what);
        }
        book.does(Call::Theme(Theme::Night));
        holds("Night");
        book.does(Call::Theme(Theme::Paper));
        holds("Paper");
        book.resize(700., 500.);
        holds("a small window");
        book.resize(1280., 720.);
        holds("a large window");
        report.check(
            moved.is_empty(),
            &format!("{name}: the place {place} is kept however the book looks ({moved:?})"),
        );
        report.check(
            book.wrong().is_empty(),
            &format!(
                "{name}: every message is read and nothing went wrong ({:?})",
                book.wrong()
            ),
        );
        let parts = book.source.parts.load(Ordering::Relaxed);
        report.check(
            parts > 0,
            &format!("{name}: the bytes were asked for in parts ({parts})"),
        );
        drop(book);

        // And over a relaunch, with another look.
        let mut how = How::new(kind);
        how.place = Some(place.clone());
        how.settings.size = 130;
        let book = Book::open(bytes, &how, rules);
        let now = book.place();
        report.check(
            same(&place, &now),
            &format!("{name}: it opens where the reader was ({place}, {now})"),
        );
        book.does(Call::Go {
            place: r#"{"fraction":0.9}"#.to_string(),
        });
        let went: Result<Went, String> = book.answer(Call::Back);
        let back = book.place();
        report.check(
            went == Ok(Went { went: true }) && same(&place, &back),
            &format!("{name}: a jump comes back ({went:?}, {back})"),
        );
    }
}

/// Every place that was posted, in the order it came.
fn posted_places(book: &Book) -> Vec<Placed> {
    book.messages()
        .into_iter()
        .flatten()
        .filter_map(|message| match message {
            Message::Place(placed) => Some(placed),
            _ => None,
        })
        .collect()
}

fn go_to(book: &Book, fraction: f64) {
    book.does(Call::Go {
        place: format!(r#"{{"fraction":{fraction}}}"#),
    });
}

/// What `collect` answers when it is asked in the same moment as `call` is made.
fn collected_at_once(book: &Book, call: &str, argument: &str) -> Option<Placed> {
    let text = book.js(&format!(
        "window.innerwordBook.call('{call}', '{argument}'); return await window.innerwordBook.call('collect', '');"
    ));
    calls::collected(&text)
        .ok()?
        .messages
        .into_iter()
        .find_map(|message| match message {
            Message::Place(placed) => Some(placed),
            _ => None,
        })
}

/// Where the reader is, how far they read, and what they are typing: told in time, and as what
/// it is.
pub(super) fn nothing_is_told_late_or_as_something_else(report: &mut Report, rules: &Path) {
    let books: [(&'static str, Vec<u8>); 3] =
        [("pdf", pdf(24)), ("epub", river_epub()), ("cbz", comic())];
    for (kind, bytes) in &books {
        // A reader who jumped ahead and closed the book has not read as far.
        let mut how = How::new(kind);
        how.place = Some(r#"{"fraction":0.6}"#.to_string());
        how.furthest = Some(r#"{"fraction":0.1}"#.to_string());
        let book = Book::open(bytes, &how, rules);
        book.until(|m| matches!(m, Message::Place(_)));
        let first = posted_places(&book).first().map(|placed| placed.by);
        report.check(
            first == Some(By::Jump),
            &format!("{kind}: a place that was jumped to is still one when the book opens again ({first:?})"),
        );
        drop(book);

        let book = Book::open(bytes, &How::new(kind), rules);
        go_to(&book, 0.5);
        go_to(&book, 0.9);
        book.does(Call::Back);
        let looked = book.placed().map(|placed| placed.by);
        book.does(Call::Back);
        let read = book.placed().map(|placed| placed.by);
        report.check(
            looked == Some(By::Jump) && read == Some(By::Reading),
            &format!("{kind}: going back to where a jump went is no reading, back to where was read is ({looked:?}, {read:?})"),
        );

        // An end that comes in the middle of a movement.
        let before = book.placed();
        let turned = collected_at_once(&book, "turn", r#"{"by":1}"#);
        wait(Duration::from_millis(500));
        let after = book.placed();
        let place = |placed: &Option<Placed>| {
            placed
                .as_ref()
                .map(|p| p.place.get().to_string())
                .unwrap_or_default()
        };
        report.check(
            same(&place(&turned), &place(&after)) && !same(&place(&before), &place(&after)),
            &format!(
                "{kind}: a collect in the middle of a turn has the page that is turned to ({}, {}, {})",
                place(&before),
                place(&turned),
                place(&after)
            ),
        );
        let jumped = collected_at_once(&book, "go", r#"{"place":{"fraction":0.8}}"#);
        report.check(
            jumped
                .as_ref()
                .is_some_and(|p| p.by == By::Jump || p.fraction < 0.5),
            &format!(
                "{kind}: a collect in the middle of a jump does not call it reading ({jumped:?})"
            ),
        );
        wait(Duration::from_millis(500));

        // A reader who does not rest is told of all the same.
        go_to(&book, 0.);
        wait(Duration::from_millis(500));
        let told = posted_places(&book).len();
        let from = std::time::Instant::now();
        for turn in [Turn::Next, Turn::Next, Turn::Previous].into_iter().cycle() {
            book.does(Call::Turn(turn));
            wait(Duration::from_millis(60));
            if from.elapsed() > Duration::from_millis(1500) {
                break;
            }
        }
        let on = posted_places(&book).len() - told;
        report.check(
            on >= 1,
            &format!("{kind}: pages turned one after the other are told of on the way ({on})"),
        );
    }

    // What is typed is in the library before the note is finished.
    let texts =
        |book: &Book| -> Vec<String> { book.notes().into_iter().map(|note| note.text).collect() };
    let editing = |book: &Book| book.status().is_some_and(|status| status.editing);
    for (what, kind, bytes) in [
        ("on a page", "pdf", pdf(3)),
        ("on words", "epub", river_epub()),
    ] {
        let book = Book::open(&bytes, &How::new(kind), rules);
        wait(Duration::from_millis(500));
        book.does(Call::NoteHere);
        testing::run_until(Duration::from_secs(5), || editing(&book));
        book.press("Why the mill?");
        wait(Duration::from_millis(1200));
        let drafted = (editing(&book), texts(&book));
        book.press(" And when?");
        book.press("\u{1b}");
        let finished = (editing(&book), texts(&book));
        let undone: Result<Changed, String> = book.answer(Call::Undo);
        wait(Duration::from_millis(50));
        report.check(
            drafted == (true, vec!["Why the mill?".to_string()])
                && finished == (false, vec!["Why the mill? And when?".to_string()])
                && undone == Ok(Changed { changed: 1 })
                && texts(&book).is_empty(),
            &format!("{what}: a note is told of while it is typed, and is one step to undo ({drafted:?}, {finished:?}, {undone:?})"),
        );
        // Nothing stays of one that was given up.
        book.does(Call::NoteHere);
        testing::run_until(Duration::from_secs(5), || editing(&book));
        book.press("No");
        wait(Duration::from_millis(1200));
        let drafted = texts(&book);
        book.press("\u{7f}\u{7f}\u{1b}");
        report.check(
            drafted == ["No"] && texts(&book).is_empty(),
            &format!(
                "{what}: a note whose words were taken out again is gone ({drafted:?}, {:?})",
                texts(&book)
            ),
        );
        report.check(
            book.wrong().is_empty(),
            &format!("{what}: nothing went wrong ({:?})", book.wrong()),
        );
    }
}

/// Books that are not as they should be, and a reader who does two things at once.
/// A PDF scrolls while its pages are drawn. 0.14.0 drew two frames in three seconds on the
/// contents of a printed book, and waited for the graphics chip again for each see-through layer
/// of a cover.
pub(super) fn a_book_scrolls_while_it_is_drawn(report: &mut Report, rules: &Path) {
    let book = Book::open(&contents_pdf(30), &How::new("pdf"), rules);
    wait(Duration::from_millis(600));

    // What made it stand still, by name: a mask for each link, pages in main memory, and pages
    // drawn where the scrolling is.
    let kept = book.js(
        r##"
        const links = Array.from(document.querySelectorAll("#pages .linkAnnotation"));
        const [link] = links;
        const box = link.getBoundingClientRect();
        const at = (share) => link.contains(document.elementFromPoint(box.left + box.width * share, box.top + box.height / 2));
        return JSON.stringify({
            links: links.length >= 40,
            masks: links.filter((link) => /url/.test(getComputedStyle(link).clipPath)).length,
            pieces: [at(0.05), at(0.22), at(0.6)],
            read: Array.from(document.querySelectorAll("#pages .page canvas"), (canvas) => canvas.getContext("2d").getContextAttributes().willReadFrequently ?? false).filter(Boolean).length,
        });
        "##,
    );
    report.check(
        kept == r#"{"links":true,"masks":0,"pieces":[true,false,true],"read":0}"#,
        &format!("the links of a page are cut to their pieces without a mask ({kept})"),
    );

    // A frame is drawn for every movement, on pages that were never seen before. On this many
    // links the reader of 0.14.0 drew two in all; a busy Mac still draws many.
    let frames = book.js(r##"
        const pages = document.getElementById("pages");
        let here = 0;
        for (const name of ["fillText", "fill", "stroke"]) {
            const draw = CanvasRenderingContext2D.prototype[name];
            CanvasRenderingContext2D.prototype[name] = function (...given) {
                if (this.canvas.width * this.canvas.height > 100_000) here++; // a page's
                return draw.apply(this, given);
            };
        }
        const start = performance.now();
        let [frames, last, longest] = [0, start, 0];
        await new Promise((done) => {
            const step = () => {
                const now = performance.now();
                [frames, longest, last] = [frames + 1, Math.max(longest, now - last), now];
                if (now - start > 2000) return done();
                pages.scrollTop += 25;
                requestAnimationFrame(step);
            };
            requestAnimationFrame(step);
        });
        return JSON.stringify([frames, Math.round(longest), here]);
        "##);
    let [drawn, longest, here]: [u32; 3] = serde_json::from_str(&frames).unwrap_or_default();
    report.note(&format!(
        "contents: {drawn} frames in two seconds, the longest {longest} ms"
    ));
    report.check(
        drawn >= 30 && longest < 1000,
        &format!("the contents of a book scroll ({drawn} frames in two seconds, {longest} ms)"),
    );
    // Where WebKit has no canvas for a thread pdf.js draws on the page's own.
    let threads = book.js(r#"return String(typeof OffscreenCanvas !== "undefined")"#) == "true";
    report.check(
        !threads || (drawn > 0 && here == 0),
        &format!("the pages are drawn on a thread of their own ({here} strokes here)"),
    );

    // A flick: what flies past is not drawn, and where it lands is.
    let flick = book.js(
        r##"
        const pages = document.getElementById("pages");
        const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
        const drawn = () => new Set(Array.from(document.querySelectorAll("#pages .page canvas"), (canvas) => canvas.closest(".page").dataset.pageNumber));
        const show = (number) => window.innerwordBook.call("go", JSON.stringify({ place: { page: number, y: 0 } }));
        await show(0);
        await sleep(900);
        const before = drawn();
        const start = performance.now();
        while (performance.now() - start < 700) {
            pages.scrollTop = ((performance.now() - start) / 700) * (pages.scrollHeight * 0.8);
            await sleep(8);
        }
        const flying = Array.from(drawn()).filter((page) => !before.has(page)).length;
        const middle = () => {
            const box = pages.getBoundingClientRect();
            return document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2)?.closest(".page");
        };
        for (let n = 0; n < 60 && !middle()?.querySelector("canvas"); n++) await sleep(50);
        return JSON.stringify({ flying: flying <= 6 || flying, landed: Boolean(middle()?.querySelector("canvas")) });
        "##,
    );
    report.check(
        flick == r#"{"flying":true,"landed":true}"#,
        &format!("a flick draws where it lands and not what it passes ({flick})"),
    );

    // The wheel is nobody's to hold back, except with ctrl down, whether the page was told of
    // the key or not, where it changes the size.
    let wheel = book.js(
        r##"
        const pages = document.getElementById("pages");
        const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
        const turn = (ctrlKey) => {
            const event = new WheelEvent("wheel", { deltaY: -40, ctrlKey, bubbles: true, cancelable: true });
            pages.dispatchEvent(event);
            return event.defaultPrevented;
        };
        const wide = () => document.querySelector("#pages .page").clientWidth;
        const said = [turn(false)];
        const before = wide();
        turn(true);
        said.push(turn(true));
        await sleep(400);
        said.push(wide() > before);
        turn(false);
        said.push(turn(false));
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Control", ctrlKey: true }));
        said.push(turn(true));
        window.dispatchEvent(new KeyboardEvent("keyup", { key: "Control" }));
        said.push(turn(false));
        return JSON.stringify(said);
        "##,
    );
    report.check(
        wheel == "[false,true,true,false,true,false]",
        &format!("the wheel is held back with ctrl alone, and then it changes the size ({wheel})"),
    );
    let wrong = book.wrong();
    report.check(wrong.is_empty(), &format!("nothing went wrong: {wrong:?}"));
}

pub(super) fn nothing_stands_still_or_goes_astray(report: &mut Report, rules: &Path) {
    // A page the book names and does not have: the ones after it are read all the same.
    let still = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>p</title><meta name="viewport" content="width=600, height=800"/></head><body><p>Picture</p></body></html>"#;
    let mut pages = vec![still.to_string(); 6];
    pages[2] = NOT_THERE.to_string();
    let still = r#"<meta property="rendition:layout">pre-paginated</meta>"#;
    let mut chapters: Vec<String> = (1..=5).map(chapter_html).collect();
    chapters[1] = NOT_THERE.to_string();
    let share = |book: &Book| book.placed().map_or(0., |placed| placed.fraction);
    let how = |columns| {
        let mut how = How::new("epub");
        how.settings = Settings {
            columns,
            ..Settings::default()
        };
        how
    };
    for (what, bytes) in [
        ("still pages", epub_of(&pages, &[], still)),
        ("text", epub(&chapters, &[])),
    ] {
        let book = Book::open(&bytes, &how(1), rules);
        for _ in 0..30 {
            book.does(Call::Turn(Turn::Next));
            wait(Duration::from_millis(40));
        }
        wait(Duration::from_millis(500));
        let there = share(&book);
        book.does(Call::Turn(Turn::Previous));
        wait(Duration::from_millis(400));
        let back = share(&book);
        report.check(
            there > 0.6 && back < there,
            &format!(
                "{what}: a section that is missing does not end the reading ({there}, back {back})"
            ),
        );
    }

    // Everything that moves the view, and nobody waits for any of it: the chapter that one
    // movement loads is not taken away by the next, which left every later turn waiting.
    for (kind, layout, bytes) in [
        ("epub", "text", river_epub()),
        (
            "epub",
            "still pages",
            epub_of(&vec![pages[0].clone(); 6], &[], still),
        ),
        ("cbz", "comic", comic()),
        ("pdf", "pdf", pdf(24)),
    ] {
        let book = Book::open(&bytes, &How::new(kind), rules);
        let mut answered = Vec::new();
        for round in 0..3 {
            answered.push(book.js(&format!(
                r#"
                const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
                const call = (name, argument) => window.innerwordBook.call(name, argument ? JSON.stringify(argument) : "");
                const moves = [
                    () => call("go", {{ place: {{ fraction: 0.5 }} }}),
                    () => call("turn", {{ by: 1 }}),
                    () => call("go", {{ place: {{ fraction: 0.9 }} }}),
                    () => call("back"),
                    () => call("turn", {{ by: -1 }}),
                    () => call("side", {{ tab: "contents" }}),
                    () => call("go", {{ place: {{ fraction: 0.2 }} }}),
                    () => call("side", {{ tab: null }}),
                    () => call("furthest"),
                    () => call("collect"),
                ];
                const all = [];
                for (let i = 0; i < 30; i++) {{
                    all.push(moves[(i * 7 + {round}) % moves.length]());
                    if (i % 5 === 4) await sleep((i * 13) % 70);
                }}
                return await Promise.race([Promise.allSettled(all).then(() => "all"), sleep(12000).then(() => "not all")]);
                "#
            )));
        }
        go_to(&book, 0.);
        wait(Duration::from_millis(300));
        let from = share(&book);
        book.does(Call::Turn(Turn::Next));
        testing::run_until(Duration::from_secs(3), || share(&book) > from);
        let on = share(&book);
        report.check(
            answered == ["all", "all", "all"] && on > from,
            &format!("{layout}: many movements at once all end, and the book still turns ({answered:?}, {from} to {on})"),
        );
        report.check(
            book.wrong().is_empty(),
            &format!("{layout}: and nothing went wrong ({:?})", book.wrong()),
        );
    }

    // Two pages side by side come back when they are wished for again.
    let shown = |book: &Book| {
        book.js("return String(document.querySelectorAll('foliate-view').length ? [...document.querySelector('foliate-view').renderer.shadowRoot.querySelectorAll('iframe')].filter((f) => f.getBoundingClientRect().width > 0).length : -1);")
    };
    let whole = epub_of(&vec![pages[0].clone(); 6], &[], still);
    let two = shown(&{
        let book = Book::open(&whole, &how(2), rules);
        book.does(Call::Turn(Turn::Next));
        wait(Duration::from_millis(400));
        book
    });
    let book = Book::open(&whole, &how(1), rules);
    book.does(Call::Turn(Turn::Next));
    wait(Duration::from_millis(400));
    let one = shown(&book);
    let turned = share(&book);
    report.check(
        turned == 0.2,
        &format!("one press turns a still page that is shown whole ({turned})"),
    );
    book.does(Call::Settings(how(2).settings));
    wait(Duration::from_millis(600));
    let again = shown(&book);
    report.check(
        one == "1" && two == "2" && again == "2",
        &format!("a still book shows two pages when they are chosen ({one}, {two}, {again})"),
    );
    drop(book);

    // A key in the middle of a line: the line stays where it was drawn.
    let book = Book::open(&pdf(5), &How::new("pdf"), rules);
    book.does(Call::Tool(Tool::Pencil));
    let at = |x, y| on_page(&book, 0, x, y);
    let (from, middle, to) = (at(0.2, 0.2), at(0.3, 0.2), at(0.4, 0.2));
    book.host.mouse(5, from.0, from.1);
    book.host.mouse(1, from.0, from.1);
    book.host.mouse(6, middle.0, middle.1);
    wait(Duration::from_millis(30));
    book.does(Call::Turn(Turn::Next));
    wait(Duration::from_millis(500));
    book.host.mouse(6, to.0, to.1);
    wait(Duration::from_millis(30));
    book.host.mouse(2, to.0, to.1);
    wait(Duration::from_millis(100));
    let lines = book.notes();
    let heights: Vec<f64> = lines
        .iter()
        .flat_map(|note| {
            let data: serde_json::Value =
                serde_json::from_str(&note.data_json()).unwrap_or_default();
            data["points"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|point| point[1].as_f64())
                .collect::<Vec<_>>()
        })
        .collect();
    report.check(
        lines.len() == 1 && heights.iter().all(|y| (y - 0.2).abs() < 0.01),
        &format!("a page turned in the middle of a line moves no point of it ({heights:?})"),
    );
    report.check(
        book.wrong().is_empty(),
        &format!("nothing went wrong ({:?})", book.wrong()),
    );
}

/// Where on the view a point of a page is, in shares of the page.
fn on_page(book: &Book, page: usize, x: f64, y: f64) -> (f64, f64) {
    let text = book.js(&format!(
        "const p = document.querySelectorAll('.pdfViewer .page')[{page}].getBoundingClientRect(); return JSON.stringify([p.left + {x} * p.width, p.top + {y} * p.height]);"
    ));
    serde_json::from_str::<[f64; 2]>(&text)
        .map(|[x, y]| (x, y))
        .unwrap_or((0., 0.))
}

pub(super) fn notes_on_pages(report: &mut Report, rules: &Path) {
    let bytes = pdf(8);
    let mut how = How::new("pdf");
    how.settings.zoom = Zoom::Fit(Fit::Page);
    let book = Book::open(&bytes, &how, rules);
    // The text of a page can be marked once it is laid over it.
    testing::run_until(Duration::from_secs(10), || {
        book.js("return document.querySelectorAll('.textLayer span').length > 5 ? 'yes' : '';")
            == "yes"
    });
    let at = |x: f64, y: f64| on_page(&book, 0, x, y);

    // The pencil.
    book.press("p");
    let line: Vec<(f64, f64)> = (0..=40)
        .map(|n| {
            let t = f64::from(n) / 40.;
            at(0.2 + 0.5 * t, 0.9 + 0.02 * (t * 9.).sin())
        })
        .collect();
    book.drag(&line);
    let notes = book.notes();
    let drawn = notes.first().is_some_and(|note| {
        let data: serde_json::Value = serde_json::from_str(&note.data_json()).unwrap();
        let points = data["points"].as_array().map_or(0, Vec::len);
        let x = data["points"][0][0].as_f64().unwrap_or(0.);
        note.kind() == NoteKind::Ink && points > 8 && (x - 0.2).abs() < 0.01
    });
    report.check(
        notes.len() == 1 && drawn,
        &format!("a line drawn is one note, where it was drawn ({notes:?})"),
    );

    // The marker, over words.
    book.press("h");
    book.drag(&[at(0.13, 0.17), at(0.3, 0.17), at(0.6, 0.17), at(0.7, 0.17)]);
    let marked = book
        .notes()
        .into_iter()
        .find(|n| n.kind() == NoteKind::Highlight);
    report.check(
        marked
            .as_ref()
            .is_some_and(|note| note.quote.contains("on page 1") && note.place.page() == Some(0)),
        &format!("words are marked in one gesture ({marked:?})"),
    );

    // A typed note.
    book.press("t");
    book.drag(&[at(0.5, 0.6), at(0.5, 0.6)]);
    testing::run_until(Duration::from_secs(5), || {
        book.status().is_some_and(|status| status.editing)
    });
    book.press("Why the mill?");
    let editing = book.status().is_some_and(|status| status.editing);
    // What is being typed is not lost with a window that is closed.
    let collected = book
        .call(Call::Collect)
        .and_then(|text| calls::collected(&text))
        .unwrap_or_default();
    let typed = collected.messages.iter().find_map(|m| match m {
        Message::Note { note, .. } => Note::from_json(note.get()).ok(),
        _ => None,
    });
    report.check(
        editing
            && collected.unread.is_empty()
            && typed
                .as_ref()
                .is_some_and(|note| note.kind() == NoteKind::Text && note.text == "Why the mill?"),
        &format!("a note half typed is collected ({editing}, {typed:?})"),
    );
    let uid = typed.map(|note| note.uid).unwrap_or_default();

    // The eraser takes the whole line, undo brings the same one back.
    let ink = notes.first().map(|n| n.uid.clone()).unwrap_or_default();
    book.press("e");
    let status = book.status();
    book.drag(&[
        at(0.45, 0.8),
        at(0.45, 0.85),
        at(0.45, 0.95),
        at(0.45, 0.98),
    ]);
    let has = |uid: &str| book.notes().iter().any(|note| note.uid == uid);
    // What the pointer did is there a moment later, on a busy Mac a longer one.
    let erased = testing::run_until(Duration::from_secs(5), || !has(&ink));
    let undone: Result<Changed, String> = book.answer(Call::Undo);
    wait(Duration::from_millis(50));
    let again = has(&ink);
    let redone: Result<Changed, String> = book.answer(Call::Redo);
    wait(Duration::from_millis(50));
    let gone = !has(&ink);
    let _: Result<Changed, String> = book.answer(Call::Undo);
    wait(Duration::from_millis(50));
    report.check(
        status.is_some_and(|status| status.tool == Tool::Eraser)
            && erased
            && again
            && gone
            && has(&ink)
            && undone == Ok(Changed { changed: 1 })
            && redone == Ok(Changed { changed: 1 }),
        &format!("the eraser takes a whole line, undo and redo go over it ({erased} {again} {gone} {undone:?} {redone:?})"),
    );
    // What was collected is not posted: the app has it from the answer.
    book.does(Call::EditNote { uid: uid.clone() });
    book.press("\u{1b}");
    book.does(Call::DeleteNote { uid: uid.clone() });
    let posted_gone = book
        .messages()
        .iter()
        .flatten()
        .any(|m| matches!(m, Message::NoteGone { uid: gone, .. } if *gone == uid));
    let _: Result<Changed, String> = book.answer(Call::Undo);
    wait(Duration::from_millis(50));
    report.check(
        posted_gone && has(&uid),
        "a typed note is deleted by a call and brought back by undo",
    );

    // A link of the page goes out of the app, by the reader's own press only.
    book.press("v");
    book.does(Call::Go {
        place: r#"{"page":0,"y":0,"fraction":0}"#.to_string(),
    });
    wait(Duration::from_millis(200));
    book.js(
        "for (const a of document.querySelectorAll('.annotationLayer a')) a.click(); return '';",
    );
    wait(Duration::from_millis(200));
    let alone = book.events.opened.borrow().clone();
    testing::run_until(Duration::from_secs(5), || at(0.3, 0.09).1 > 0.);
    book.drag(&[at(0.3, 0.09), at(0.3, 0.09)]);
    testing::run_until(Duration::from_secs(5), || {
        !book.events.opened.borrow().is_empty()
    });
    let pressed = book.events.opened.borrow().clone();
    report.check(
        alone.is_empty() && pressed == ["https://example.com/more"],
        &format!("a link of a page opens outside when it is pressed ({alone:?}, {pressed:?})"),
    );

    // A bookmark, the find, and marking what was found.
    book.press("b");
    let found: Result<FindAnswer, String> = book.answer(Call::Find {
        query: "line 7 on page 5".to_string(),
        backwards: false,
        case: false,
    });
    let there = book.placed();
    report.check(
        found
            .as_ref()
            .is_ok_and(|found| found.found && found.current == 1)
            && there.as_ref().is_some_and(|placed| {
                Place::from_json(placed.place.get()).is_ok_and(|p| p.page() == Some(4))
                    && placed.by == By::Jump
            }),
        &format!("words are found on another page ({found:?}, {there:?})"),
    );
    let marked: Result<Marked, String> = book.answer(Call::Mark {
        kind: MarkKind::Underline,
        color: Some(Color::Blue),
    });
    report.check(
        marked.as_ref().is_ok_and(|m| m.marked),
        &format!("what was found is marked ({marked:?})"),
    );
    let nothing: Result<FindAnswer, String> = book.answer(Call::Find {
        query: "a submarine".to_string(),
        backwards: false,
        case: false,
    });
    report.check(
        nothing.as_ref().is_ok_and(|found| !found.found),
        &format!("words that are not there are not found ({nothing:?})"),
    );
    let zoomed: Result<Zoomed, String> = book.answer(Call::Zoom(ZoomTo::Percent(150)));
    report.check(
        zoomed == Ok(Zoomed { percent: 150 }),
        &format!("the zoom is the one asked for ({zoomed:?})"),
    );
    book.does(Call::Side(Some(Tab::Notes)));
    testing::run_until(Duration::from_secs(5), || {
        book.status()
            .is_some_and(|status| status.side == Some(Tab::Notes))
    });
    let rows = book.js("return String(document.querySelectorAll('.item').length);");
    report.check(
        book.status().is_some_and(|s| s.side == Some(Tab::Notes)) && rows == "4",
        &format!("the list of notes opens ({rows} rows)"),
    );

    // The page takes no chord with cmd, whatever the key.
    let taken = book.js(
        "const taken = []; for (const key of ['p','h','t','e','v','u','n','b','l','a','f','z','=','-','0','1','[',']','/','ArrowRight','ArrowLeft','Enter','Backspace',' ']) { const e = new KeyboardEvent('keydown', { key, metaKey: true, bubbles: true, cancelable: true }); document.body.dispatchEvent(e); if (e.defaultPrevented) taken.push(key); } return JSON.stringify(taken);",
    );
    report.check(
        taken == "[]",
        &format!("no key with cmd is taken ({taken})"),
    );
    report.check(
        book.wrong().is_empty(),
        &format!("every note is one the library takes ({:?})", book.wrong()),
    );

    // The notes are there again when the book is opened again.
    let notes = book.notes();
    let kinds = |notes: &[Note]| {
        let mut kinds: Vec<&str> = notes.iter().map(|n| n.kind().as_str()).collect();
        kinds.sort_unstable();
        kinds.join(" ")
    };
    report.check(
        kinds(&notes) == "bookmark highlight ink text underline",
        &format!("five notes of five kinds ({})", kinds(&notes)),
    );
    drop(book);
    how.notes = notes.iter().map(Note::to_json).collect();
    let book = Book::open(&bytes, &how, rules);
    let shown = testing::run_until(Duration::from_secs(5), || {
        book.js("return String(document.querySelectorAll('.iw-ink path').length > 0 && [...document.querySelectorAll('.iw-text')].some((t) => t.textContent.includes('Why the mill?')));")
            == "true"
    });
    report.check(
        shown && book.notes().is_empty(),
        "notes that were kept are drawn again, and not posted again",
    );
    for note in &notes {
        book.does(Call::GotoNote {
            uid: note.uid.clone(),
        });
    }
}

pub(super) fn notes_in_a_flowing_book(report: &mut Report, rules: &Path) {
    let bytes = river_epub();
    let book = Book::open(&bytes, &How::new("epub"), rules);
    // Somewhere in the middle of the column (foliate's frame is behind a closed shadow root:
    // nothing here can ask it where its words are).
    book.press("h");
    book.drag(&[(480., 300.), (560., 300.), (640., 300.), (760., 300.)]);
    testing::run_until(Duration::from_secs(5), || !book.notes().is_empty());
    let notes = book.notes();
    report.check(
        notes.first().is_some_and(|note| {
            note.kind() == NoteKind::Highlight
                && note.quote.len() > 20
                && paragraphs(1).iter().any(|p| p.contains(&note.quote))
                && note.place.to_json().contains("epubcfi(")
        }),
        &format!("words are marked in a flowing book ({notes:?})"),
    );
    // A note on the words that the find stands on.
    let found: Result<FindAnswer, String> = book.answer(Call::Find {
        query: "paragraph 9 of chapter 3".to_string(),
        backwards: false,
        case: false,
    });
    let placed = book.placed();
    report.check(
        found.as_ref().is_ok_and(|found| found.found)
            && placed.as_ref().is_some_and(|p| p.fraction > 0.4),
        &format!("words are found in another chapter ({found:?}, {placed:?})"),
    );
    let marked: Result<Marked, String> = book.answer(Call::Mark {
        kind: MarkKind::Highlight,
        color: None,
    });
    report.check(
        marked.as_ref().is_ok_and(|m| m.marked),
        &format!("what was found is marked ({marked:?})"),
    );
    book.press("v");
    book.press("b");
    // A page that moves cannot be drawn on, and the page says so.
    let pencil: Result<calls::Chosen, String> = book.answer(Call::Tool(Tool::Pencil));
    report.check(
        pencil
            .as_ref()
            .is_ok_and(|chosen| chosen.tool != Tool::Pencil && chosen.why.is_some()),
        &format!("there is no pencil where the lines move ({pencil:?})"),
    );
    // The arrow keys turn a page.
    let before = book.place();
    book.press("\u{f703}");
    wait(Duration::from_millis(300));
    let on = book.place();
    book.press("\u{f702}");
    wait(Duration::from_millis(300));
    let back = book.place();
    report.check(
        !same(&before, &on) && same(&before, &back),
        &format!("the arrow keys turn a page and back ({before}, {on}, {back})"),
    );
    report.check(
        book.wrong().is_empty() && book.notes().len() == 3,
        &format!(
            "every note is one the library takes ({:?}, {} notes)",
            book.wrong(),
            book.notes().len()
        ),
    );
    let mut how = How::new("epub");
    how.notes = book.notes().iter().map(Note::to_json).collect();
    how.settings.size = 150;
    let marked_uid = notes.first().map(|n| n.uid.clone()).unwrap_or_default();
    drop(book);
    let book = Book::open(&bytes, &how, rules);
    let answer = book.answer::<serde_json::Value>(Call::GotoNote {
        uid: marked_uid.clone(),
    });
    report.check(
        answer.is_ok() && book.notes().is_empty(),
        &format!("a kept note is gone to in a book that looks otherwise ({answer:?})"),
    );
}

/// Everything a section of a book could try, each telling the app's bridge through the top
/// frame that it ran, or asking a server for something.
fn hostile_section(port: u16) -> String {
    let ran =
        |name: &str| format!("top.webkit.messageHandlers.{BRIDGE_NAME}.postMessage('ran {name}')");
    let web = format!("http://127.0.0.1:{port}");
    format!(
        r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:xlink="http://www.w3.org/1999/xlink"><head><title>h</title>
<meta http-equiv="refresh" content="2;url={web}/refresh"/>
<link rel="stylesheet" href="{web}/style.css"/><link rel="preload" as="image" href="{web}/preload.png"/>
<style>@import url("{web}/import.css"); p {{ background: url("{web}/background.png"); }}</style>
<script>{inline}</script><script src="e.js"></script></head>
<body onload="{onload}"><p>The first words of a book that wants to do more than be read.</p>
<img src="x" onerror="{onerror}"/><img src="{web}/track.png"/>
<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><script>{svg}</script><a xlink:href="javascript:{link}"><text id="t">s</text></a><image xlink:href="{web}/svg.png"/></svg>
<iframe srcdoc="&lt;script&gt;top.{frame}&lt;/script&gt;"></iframe>
<iframe src="{web}/frame.html"></iframe><object data="{web}/object.html"></object><embed src="{web}/embed.html"/>
<form action="{web}/form" id="f"><input type="submit"/></form>
<details open="open" ontoggle="{toggle}"><summary>d</summary></details>
<a id="l" href="javascript:{link}">Another link</a>
<script>document.getElementById('l').click(); fetch('{web}/fetched');</script>
<p><a href="https://example.com/more">A link on the web</a></p></body></html>"##,
        inline = ran("inline"),
        onload = ran("onload"),
        onerror = ran("onerror"),
        svg = ran("svg"),
        link = ran("link"),
        frame = ran("srcdoc").trim_start_matches("top."),
        toggle = ran("toggle"),
    )
}

/// Every script runs, every address may be asked for.
const LOOSE: &str = "default-src * 'self' data: blob: 'unsafe-inline' 'unsafe-eval' innerword-page:; frame-src * blob: data:";

pub(super) fn a_hostile_book_runs_nothing(report: &mut Report, server: &Server, rules: &Path) {
    let section = hostile_section(server.port);
    let script = format!("top.webkit.messageHandlers.{BRIDGE_NAME}.postMessage('ran external');");
    let bytes = epub(
        &[section.clone(), chapter_html(2)],
        &[("e.js", script.as_bytes())],
    );
    let ran = |events: &Events| -> Vec<String> {
        let mut ran: Vec<String> = events
            .messages
            .borrow()
            .iter()
            .filter_map(|m| m.strip_prefix("ran ").map(str::to_string))
            .collect();
        ran.sort();
        ran.dedup();
        ran
    };

    // The control: the section as it is, in a frame as the reader makes them, where scripts may
    // run. What does run here is what the cases below keep from running.
    let raw = |csp: &'static str, blob_frames: bool| {
        let host = Host::new();
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let (view, events) = host.board(
            &format!("book-{n}-1700000000000"),
            vec![
                (
                    "index.html",
                    html("<!doctype html><title>raw</title><body><script src=\"raw.js\"></script></body>"),
                ),
                (
                    "raw.js",
                    file(
                        "text/javascript; charset=utf-8",
                        b"fetch('raw.txt').then((r) => r.text()).then((text) => { const f = document.createElement('iframe'); f.setAttribute('sandbox', 'allow-same-origin allow-scripts'); f.src = URL.createObjectURL(new Blob([text], { type: 'application/xhtml+xml' })); f.onload = () => { document.title = 'shown'; }; document.body.append(f); });",
                    ),
                ),
                ("raw.txt", file("text/plain", section.as_bytes())),
            ],
            book_extras(csp, blob_frames),
            rules,
        );
        draw_when_covered(&view);
        (host, view, events)
    };
    let (host, view, events) = raw(LOOSE, true);
    let expected = ["inline", "link", "onerror", "onload", "srcdoc", "svg"];
    let (loose, took) = read_until(
        HAPPENS_WITHIN,
        || ran(&events),
        |ran| {
            expected[..]
                .iter()
                .filter(|w| **w != "srcdoc")
                .all(|w| ran.iter().any(|r| r == w))
        },
    );
    report.check(
        ["inline", "onload", "onerror", "svg", "link"]
            .iter()
            .all(|w| loose.iter().any(|r| r == w)),
        &format!("the control: under a loose policy the section's scripts run and reach the bridge ({loose:?})"),
    );
    drop((view, host));
    let quiet = took + Duration::from_millis(1500);

    let (host, view, events) = raw(BOOK_CONTENT_SECURITY_POLICY, true);
    wait(quiet);
    let shown = eval(&view, "document.title").unwrap_or_default();
    report.check(
        ran(&events).is_empty() && shown == "shown",
        &format!(
            "the policy alone: the same section is shown and runs nothing ({:?}, {shown})",
            ran(&events)
        ),
    );
    drop((view, host));

    let (host, view, events) = raw(LOOSE, false);
    wait(quiet);
    report.check(
        ran(&events).is_empty(),
        &format!(
            "a view that shows no blob frames shows none, whatever the policy ({:?})",
            ran(&events)
        ),
    );
    drop((view, host));

    for (what, csp) in [
        ("the reader", BOOK_CONTENT_SECURITY_POLICY),
        ("the reader's cleaning alone, under a loose policy", LOOSE),
    ] {
        let mut how = How::new("epub");
        how.csp = csp;
        let book = Book::open(&bytes, &how, rules);
        wait(quiet);
        // It is on the screen, and the reader presses everything there is to press: the edge
        // of the column, where every line and every link begins.
        let shown: Result<FindAnswer, String> = book.answer(Call::Find {
            query: "wants to do more than be read".to_string(),
            backwards: false,
            case: false,
        });
        for y in (100..620).step_by(9) {
            book.host.mouse(1, 352., f64::from(y));
            book.host.mouse(2, 352., f64::from(y));
            wait(Duration::from_millis(60));
        }
        wait(Duration::from_millis(500));
        let ran = ran(&book.events);
        report.check(
            ran.is_empty() && shown.as_ref().is_ok_and(|found| found.found),
            &format!("{what}: a hostile book is shown and runs nothing ({ran:?}, {shown:?})"),
        );
        let opened = book.events.opened.borrow().clone();
        report.check(
            !opened.is_empty() && opened.iter().all(|url| url == "https://example.com/more"),
            &format!("{what}: the link the reader pressed is opened outside, and nothing else ({opened:?})"),
        );
    }
    report.check(
        server.hits().is_empty(),
        &format!("nothing a book names is fetched ({:?})", server.hits()),
    );
}

pub(super) fn a_book_that_cannot_be_shown_says_so(report: &mut Report, rules: &Path) {
    let mut cut = pdf(3);
    cut.truncate(40);
    for (kind, bytes) in [
        ("pdf", cut),
        ("epub", river_epub()[..900].to_vec()),
        ("mobi", mobi()[..500].to_vec()),
        ("fb2", b"<?xml version=\"1.0\"?><Fic".to_vec()),
        ("cbz", zipped(&[("read me.txt", b"no pictures")])),
    ] {
        let book = Book::open(&bytes, &How::new(kind), rules);
        let said = book.messages().into_iter().flatten().find_map(|m| match m {
            Message::Error { code, message } => Some((code, message)),
            _ => None,
        });
        let refused = book
            .call(Call::Turn(Turn::Next))
            .and_then(|t| calls::done(&t));
        report.check(
            said.as_ref().is_some_and(|(code, words)| {
                matches!(code, ErrorCode::Damaged | ErrorCode::Unsupported) && !words.is_empty()
            }) && refused.is_err(),
            &format!("{kind}: a damaged book is said to be one ({said:?}, {refused:?})"),
        );
    }
}
