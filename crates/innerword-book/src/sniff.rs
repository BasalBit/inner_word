//! What a file is, by its bytes.

use std::io::{Read, Seek, SeekFrom};

use encoding_rs::{UTF_8, WINDOWS_1252};

use crate::limits::{MAX_AUTHORS, MAX_BOOK_BYTES, MAX_NAME_CHARS, MAX_OPF_BYTES, MAX_XML_BYTES};
use crate::manifest::BookKind;
use crate::refusal::{Refusal, Unsupported};
use crate::xml::{self, Token, attribute, tokens};
use crate::zip::{self, Archive, Entry, read_at};

/// What a book file says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sniffed {
    /// What kind of file it is.
    pub kind: BookKind,
    /// Its title. None for a PDF: what stands in a PDF as its title is too often the name of
    /// a file somebody printed.
    pub title: Option<String>,
    /// Who wrote it.
    pub authors: Vec<String>,
    /// The language it says it is in.
    pub language: Option<String>,
}

/// How many bytes from the start tell the kind of a file.
const HEAD_BYTES: u64 = 1024;

/// The two ways of hiding a font in an EPUB, which are no copy protection: every reader undoes
/// them, and so does the one here.
const FONT_OBFUSCATIONS: [&str; 2] = [
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];

/// The files in `META-INF` that come with copy protection: Adobe's, Apple's, Readium's.
const PROTECTED_BY: [&str; 3] = [
    "META-INF/rights.xml",
    "META-INF/sinf.xml",
    "META-INF/license.lcpl",
];

/// The endings of the pictures a comic is made of.
const PICTURES: [&str; 9] = [
    "jpg", "jpeg", "png", "gif", "webp", "avif", "bmp", "svg", "jxl",
];

/// Tells what `file` is and what it says about itself, or why it is no book that can be read
/// here. The name of the file counts for nothing.
///
/// The file is untrusted. Every read has a cap, a size or a place that the file names is held
/// against the file before it is used, and an archive is unpacked only as far as it is looked
/// at. A book that says nothing readable about itself is a book without a title; whether its
/// pages can be shown is the view's to find out.
pub fn sniff(file: &mut (impl Read + Seek)) -> Result<Sniffed, Refusal> {
    let len = file.seek(SeekFrom::End(0))?;
    if len == 0 {
        return Err(Refusal::Empty);
    }
    if len > MAX_BOOK_BYTES {
        return Err(Refusal::TooLarge);
    }
    let head = read_at(file, 0, HEAD_BYTES)?;
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return archive(file, len);
    }
    if head.get(60..68) == Some(b"BOOKMOBI") {
        return mobi(file, len, &head);
    }
    let refused = [
        (&b"\xEADRMION\xEE"[..], Refusal::Protected),
        (b"CONT\x02\x00", Refusal::Unsupported(Unsupported::Kfx)),
        (b"TPZ", Refusal::Unsupported(Unsupported::Topaz)),
        (b"Rar!\x1A\x07", Refusal::Unsupported(Unsupported::Cbr)),
        (
            b"7z\xBC\xAF\x27\x1C",
            Refusal::Unsupported(Unsupported::Cb7),
        ),
        (b"AT&TFORM", Refusal::Unsupported(Unsupported::Djvu)),
    ];
    for (mark, refusal) in refused {
        if head.starts_with(mark) {
            return Err(refusal);
        }
    }
    if head.windows(5).any(|bytes| bytes == b"%PDF-") {
        return Ok(Sniffed {
            kind: BookKind::Pdf,
            title: None,
            authors: Vec::new(),
            language: None,
        });
    }
    let start = read_at(file, 0, MAX_XML_BYTES)?;
    match fb2(&start) {
        Some(about) => Ok(about.sniffed(BookKind::Fb2)),
        None if is_adobe_ticket(&start) => Err(Refusal::Protected),
        None => Err(Refusal::NotABook),
    }
}

/// The title, the authors and the language as they are found.
#[derive(Default)]
struct About {
    title: Option<String>,
    authors: Vec<String>,
    language: Option<String>,
}

impl About {
    fn title(&mut self, text: &str) {
        if self.title.is_none() {
            self.title = tidy(text);
        }
    }

    fn author(&mut self, text: &str) {
        if let Some(name) = tidy(text)
            && self.authors.len() < MAX_AUTHORS
            && !self.authors.contains(&name)
        {
            self.authors.push(name);
        }
    }

    fn language(&mut self, text: &str) {
        if self.language.is_none() {
            self.language = tidy(text);
        }
    }

    fn sniffed(self, kind: BookKind) -> Sniffed {
        Sniffed {
            kind,
            title: self.title,
            authors: self.authors,
            language: self.language,
        }
    }
}

/// One line of `text` without control characters, at most [`MAX_NAME_CHARS`] long; `None`
/// when nothing is left.
fn tidy(text: &str) -> Option<String> {
    let line = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let line: String = line.chars().take(MAX_NAME_CHARS).collect();
    (!line.is_empty()).then_some(line)
}

// ----- archives ----------------------------------------------------------------------------

fn archive(file: &mut (impl Read + Seek), len: u64) -> Result<Sniffed, Refusal> {
    let Some(archive) = Archive::read(file, len)? else {
        return Err(Refusal::Damaged);
    };
    if is_epub(file, &archive)? {
        return epub(file, &archive);
    }
    let files: Vec<&Entry> = archive
        .entries
        .iter()
        .filter(|entry| !entry.is_folder() && !is_litter(entry))
        .collect();
    if files.iter().any(|entry| entry.ending() == "kfx") {
        return Err(Refusal::Unsupported(Unsupported::Kfx));
    }
    let mut fb2s = files.iter().filter(|entry| entry.ending() == "fb2");
    if let (Some(entry), None) = (fb2s.next(), fb2s.next()) {
        if entry.locked {
            return Err(Refusal::Password);
        }
        let start = zip::unpack(file, entry, MAX_XML_BYTES)?.ok_or(Refusal::Damaged)?;
        let about = fb2(&start).ok_or(Refusal::Damaged)?;
        return Ok(about.sniffed(BookKind::Fbz));
    }
    let is_picture = |entry: &&Entry| PICTURES.contains(&entry.ending().as_str());
    // Beside its pictures a comic has its record and now and then a word of whoever packed it.
    let belongs = |entry: &&Entry| {
        is_picture(entry)
            || entry.file_name().eq_ignore_ascii_case("ComicInfo.xml")
            || matches!(entry.ending().as_str(), "txt" | "nfo")
    };
    if files.iter().any(is_picture) && files.iter().all(belongs) {
        if files.iter().any(|entry| entry.locked) {
            return Err(Refusal::Password);
        }
        let record = files
            .iter()
            .find(|entry| entry.file_name().eq_ignore_ascii_case("ComicInfo.xml"));
        let about = match record {
            Some(entry) => match zip::unpack(file, entry, MAX_XML_BYTES)? {
                Some(bytes) => comic(&xml::decoded(&bytes)),
                None => About::default(),
            },
            None => About::default(),
        };
        return Ok(about.sniffed(BookKind::Cbz));
    }
    Err(Refusal::NotABook)
}

/// What systems leave in archives, which is nobody's file.
fn is_litter(entry: &Entry) -> bool {
    let name = entry.file_name();
    entry.name.starts_with("__MACOSX/")
        || name.starts_with('.')
        || name.eq_ignore_ascii_case("thumbs.db")
        || name.eq_ignore_ascii_case("desktop.ini")
}

fn is_epub(file: &mut (impl Read + Seek), archive: &Archive) -> Result<bool, Refusal> {
    if archive.find("META-INF/container.xml").is_some() {
        return Ok(true);
    }
    let Some(entry) = archive.find("mimetype") else {
        return Ok(false);
    };
    let said = zip::unpack(file, entry, 64)?.unwrap_or_default();
    Ok(String::from_utf8_lossy(&said)
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("application/epub+zip"))
}

fn epub(file: &mut (impl Read + Seek), archive: &Archive) -> Result<Sniffed, Refusal> {
    if PROTECTED_BY.iter().any(|path| archive.find(path).is_some()) {
        return Err(Refusal::Protected);
    }
    if archive.entries.iter().any(|entry| entry.locked) {
        return Err(Refusal::Password);
    }
    if let Some(entry) = archive.find("META-INF/encryption.xml")
        && let Some(bytes) = zip::unpack(file, entry, MAX_OPF_BYTES)?
        && hides_more_than_fonts(&xml::decoded(&bytes))
    {
        return Err(Refusal::Protected);
    }
    let named = match archive.find("META-INF/container.xml") {
        Some(entry) => zip::unpack(file, entry, MAX_XML_BYTES)?
            .and_then(|bytes| package_path(&xml::decoded(&bytes)))
            .and_then(|path| archive.find(path.trim_start_matches('/'))),
        None => None,
    };
    let package = named
        .or_else(|| archive.entries.iter().find(|entry| entry.ending() == "opf"))
        .ok_or(Refusal::Damaged)?;
    let bytes = zip::unpack(file, package, MAX_OPF_BYTES)?.ok_or(Refusal::Damaged)?;
    Ok(package_about(&xml::decoded(&bytes)).sniffed(BookKind::Epub))
}

/// Whether an `encryption.xml` names a way of hiding things that is not one of the two for
/// fonts.
fn hides_more_than_fonts(text: &str) -> bool {
    tokens(text).any(|token| match token {
        Token::Open {
            name: "EncryptionMethod",
            attributes,
        } => !attribute(attributes, "Algorithm")
            .is_some_and(|algorithm| FONT_OBFUSCATIONS.contains(&algorithm.trim())),
        _ => false,
    })
}

/// The path of the package file that a `container.xml` names first.
fn package_path(text: &str) -> Option<String> {
    tokens(text).find_map(|token| match token {
        Token::Open {
            name: "rootfile",
            attributes,
        } => attribute(attributes, "full-path"),
        _ => None,
    })
}

/// The words of each element of `text` that `wanted` names, with its attributes, up to the
/// end of the element `until`.
fn each_element(text: &str, wanted: &[&str], until: &str, mut each: impl FnMut(&str, &str, &str)) {
    let mut open: Option<(&str, &str, String)> = None;
    for token in tokens(text) {
        match token {
            Token::Open { name, attributes } if wanted.contains(&name) => {
                open = Some((name, attributes, String::new()));
            }
            Token::Text(words) => {
                if let Some((_, _, said)) = &mut open {
                    said.push_str(&words);
                }
            }
            Token::Close { name } if name == until => return,
            Token::Close { name } => {
                if open.as_ref().is_some_and(|(open, _, _)| *open == name)
                    && let Some((name, attributes, said)) = open.take()
                {
                    each(name, attributes, &said);
                }
            }
            Token::Open { .. } => {}
        }
    }
}

/// What the package file of an EPUB says about the book.
fn package_about(text: &str) -> About {
    let mut about = About::default();
    let wanted = ["title", "creator", "language"];
    each_element(text, &wanted, "metadata", |name, attributes, words| {
        match name {
            "title" => about.title(words),
            "language" => about.language(words),
            // EPUB 2 says in the element what a person did: the illustrator is no author.
            _ if attribute(attributes, "role").is_none_or(|role| role == "aut") => {
                about.author(words);
            }
            _ => {}
        }
    });
    about
}

/// What a comic's `ComicInfo.xml` says about it: its title, else its series with its number.
fn comic(text: &str) -> About {
    let mut about = About::default();
    let mut series = None;
    let mut number = None;
    let wanted = ["Title", "Series", "Number", "Writer", "LanguageISO"];
    each_element(text, &wanted, "ComicInfo", |name, _, words| match name {
        "Title" => about.title(words),
        "Series" => series = tidy(words),
        "Number" => number = tidy(words),
        "Writer" => words.split(',').for_each(|name| about.author(name)),
        _ => about.language(words),
    });
    if about.title.is_none() {
        about.title = match (series, number) {
            (Some(series), Some(number)) => Some(format!("{series} {number}")),
            (series, _) => series,
        };
    }
    about
}

// ----- FB2 ---------------------------------------------------------------------------------

/// What an FB2 says about itself, by its first bytes; `None` when it is no FB2.
fn fb2(start: &[u8]) -> Option<About> {
    let text = xml::decoded(start);
    if first_element(&text)? != "FictionBook" {
        return None;
    }
    let mut about = About::default();
    let from = text.find("<title-info").unwrap_or(text.len());
    // The author that is open: first, middle and last name, and the nickname.
    let mut author: Option<[String; 4]> = None;
    let mut inside = "";
    for token in tokens(&text[from..]) {
        match token {
            Token::Open { name, .. } => {
                if name == "author" {
                    author = Some(Default::default());
                }
                inside = name;
            }
            Token::Text(words) => match (inside, &mut author) {
                ("book-title", None) => about.title(&words),
                ("lang", None) => about.language(&words),
                ("first-name", Some(author)) => author[0].push_str(&words),
                ("middle-name", Some(author)) => author[1].push_str(&words),
                ("last-name", Some(author)) => author[2].push_str(&words),
                ("nickname", Some(author)) => author[3].push_str(&words),
                _ => {}
            },
            Token::Close { name: "title-info" } => break,
            Token::Close { name: "author" } => {
                let [first, middle, last, nickname] = author.take().unwrap_or_default();
                let name = format!("{first} {middle} {last}");
                about.author(if name.trim().is_empty() {
                    &nickname
                } else {
                    &name
                });
                inside = "";
            }
            Token::Close { .. } => inside = "",
        }
    }
    Some(about)
}

/// The name of the first element of a text that has nothing before it but what XML allows
/// there.
fn first_element(text: &str) -> Option<&str> {
    tokens(text)
        .find_map(|token| match token {
            Token::Open { name, .. } => Some(Some(name)),
            Token::Text(words) if words.trim().is_empty() => None,
            _ => Some(None),
        })
        .flatten()
}

/// Whether this is what Adobe's shops hand out in place of a book (`.acsm`): the permission to
/// fetch one with copy protection.
fn is_adobe_ticket(start: &[u8]) -> bool {
    first_element(&xml::decoded(start)) == Some("fulfillmentToken")
}

// ----- Kindle ------------------------------------------------------------------------------

fn be16(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_be_bytes(bytes.try_into().ok()?)))
}

fn be32(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_be_bytes(bytes.try_into().ok()?)).ok()
}

/// A MOBI or KF8 book: a PalmDB file, whose first record is the header of the book.
fn mobi(file: &mut (impl Read + Seek), len: u64, head: &[u8]) -> Result<Sniffed, Refusal> {
    let first = be32(head, 78).ok_or(Refusal::Damaged)? as u64;
    if first >= len {
        return Err(Refusal::Damaged);
    }
    let end = match be16(head, 76) {
        Some(records) if records > 1 => be32(head, 86).map_or(len, |end| end as u64),
        _ => len,
    };
    let record = read_at(file, first, end.saturating_sub(first).min(MAX_XML_BYTES))?;
    if record.get(16..20) != Some(b"MOBI") {
        return Err(Refusal::Damaged);
    }
    if be16(&record, 12) != Some(0) {
        return Err(Refusal::Protected);
    }
    let encoding = match be32(&record, 28) {
        Some(65_001) => UTF_8,
        _ => WINDOWS_1252,
    };
    let words = |bytes: &[u8]| {
        let text = encoding.decode(bytes).0;
        xml::unescaped(&text).into_owned()
    };
    let mut about = About::default();
    let header_len = be32(&record, 20).unwrap_or(0);
    if be32(&record, 128).is_some_and(|flags| flags & 0x40 != 0) {
        let mut newest_title = None;
        for (kind, bytes) in exth(&record, header_len.saturating_add(16)) {
            match kind {
                100 => about.author(&words(bytes)),
                503 => newest_title = Some(words(bytes)),
                524 => about.language(&words(bytes)),
                _ => {}
            }
        }
        if let Some(title) = newest_title {
            about.title(&title);
        }
    }
    if let (Some(at), Some(title_len)) = (be32(&record, 84), be32(&record, 88))
        && let Some(end) = at.checked_add(title_len)
        && let Some(bytes) = record.get(at..end)
    {
        about.title(&words(bytes));
    }
    Ok(about.sniffed(BookKind::Mobi))
}

/// The fields of the extended header at `at`: each with its number and its bytes, as far as
/// they are whole.
fn exth(record: &[u8], at: usize) -> Vec<(usize, &[u8])> {
    let mut fields = Vec::new();
    let Some(exth) = record.get(at..).filter(|exth| exth.starts_with(b"EXTH")) else {
        return fields;
    };
    let count = be32(exth, 8).unwrap_or(0);
    let mut at = 12;
    for _ in 0..count {
        let (Some(kind), Some(size)) = (be32(exth, at), be32(exth, at + 4)) else {
            break;
        };
        let Some(bytes) = size
            .checked_add(at)
            .filter(|_| size >= 8)
            .and_then(|end| exth.get(at + 8..end))
        else {
            break;
        };
        fields.push((kind, bytes));
        at += size;
    }
    fields
}
