//! Books: a PDF, an EPUB, a Kindle or FB2 book, a comic. The library keeps the file as it
//! came, and beside it where the reader is and what they wrote on it (`innerword_book`).
//!
//! An agent sees what a book is, where the reader is in it and the notes, never the text of
//! the book, and changes none of it: a book is named, moved, copied and trashed as any item
//! is ([`crate::items`]), and written to a file as it came.
//!
//! The bytes of a book never pass through the app. An export is a read: the process that was
//! asked opens the library read-only and writes the file a piece at a time.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use innerword_book::{BookKind, Manifest, Note, WriteOutError, notes_as_markdown, write_out};
use innerword_core::DocumentSettings;
use innerword_store::{
    BookNote, BookNoteCounts, BookReading, DocumentMeta, FileId, FolderId, Store, StoreError,
};

use crate::content;
use crate::error::{Error, Result, quoted_excerpt};
use crate::export::{write_beside, write_whole};
use crate::library::{Library, Session};
use crate::pages::subtree;
use crate::resolve::{Index, title_of};
use crate::types::{
    BookInfo, BookListed, BookNoteInfo, BookPlaceInfo, BookSummary, BooksList, BooksRequest,
    DocumentChanged, DocumentInfo, DocumentText, ExportFormat, ExportRequest, Exported,
    ReadRequest, RenameDocumentRequest, TextFormat, Time,
};

/// What every reading of a book says, so that nobody takes the notes for the book.
const NOT_THE_TEXT: &str = "This is what the library knows about the book and what the reader \
wrote in it. The text of the book itself is not given here.";

fn unreadable(meta: &DocumentMeta, reason: impl ToString) -> Error {
    Error::Unreadable {
        id: meta.id.0,
        name: quoted_excerpt(title_of(meta)),
        reason: reason.to_string(),
    }
}

fn stored_manifest(store: &Store, meta: &DocumentMeta) -> Result<Manifest> {
    Manifest::from_json(&store.document(meta.id)?.content).map_err(|error| unreadable(meta, error))
}

/// The page, from 1, of a place as it is stored; `None` in a book without pages, and for a
/// place that cannot be read.
fn page_of(place: &str) -> Option<u32> {
    let place = innerword_book::Place::from_json(place).ok()?;
    place.page().map(|page| page + 1)
}

fn place_info(reading: &BookReading) -> BookPlaceInfo {
    BookPlaceInfo {
        fraction: reading.fraction,
        page: page_of(&reading.place),
        label: reading.label.clone(),
        furthest: reading.furthest,
        finished_at: reading.finished_at.map(Time),
        opened_at: Time(reading.opened_at),
        moved_at: Time(reading.updated_at),
    }
}

fn summary(
    manifest: &Manifest,
    reading: Option<&BookReading>,
    counts: BookNoteCounts,
) -> BookSummary {
    BookSummary {
        format: manifest.kind,
        file_name: manifest.name.clone(),
        bytes: manifest.len,
        title: manifest.title.clone(),
        authors: manifest.authors.clone(),
        language: manifest.language.clone(),
        place: reading.map(place_info),
        notes: counts.notes,
        strokes: counts.strokes,
        bookmarks: counts.bookmarks,
    }
}

/// How much is written on a book, counted as [`Store::books`] counts it.
fn counted(notes: &[BookNote]) -> BookNoteCounts {
    let mut counts = BookNoteCounts::default();
    for note in notes {
        match note.kind.as_str() {
            "ink" => counts.strokes += 1,
            "bookmark" => counts.bookmarks += 1,
            _ => counts.notes += 1,
        }
    }
    counts
}

/// Everything about one book but its file.
struct Read {
    manifest: Manifest,
    reading: Option<BookReading>,
    notes: Vec<BookNote>,
}

impl Read {
    fn of(store: &Store, meta: &DocumentMeta) -> Result<Read> {
        Ok(Read {
            manifest: stored_manifest(store, meta)?,
            reading: store.book_reading(meta.id)?,
            notes: store.book_notes(meta.id)?,
        })
    }

    fn summary(&self) -> BookSummary {
        summary(&self.manifest, self.reading.as_ref(), counted(&self.notes))
    }

    /// The notes this version can read, in the book's order, and how many it cannot.
    fn readable(&self) -> (Vec<Note>, usize) {
        let notes: Vec<Note> = self
            .notes
            .iter()
            .filter_map(|note| {
                Note::from_row(
                    &note.uid,
                    &note.kind,
                    &note.place,
                    note.sort,
                    &note.data,
                    &note.quote,
                    &note.text,
                )
                .ok()
            })
            .collect();
        let left = self.notes.len() - notes.len();
        (notes, left)
    }

    /// The book as an agent reads it: its title and authors, what it is, where the reader
    /// is, a sentence that says that this is not the book's text, then the notes.
    fn as_markdown(&self, meta: &DocumentMeta) -> String {
        let (notes, left) = self.readable();
        let (title, authors) = (title_of(meta), &self.manifest.authors);
        // The notes stand under the head of the same text: the lines about the book go
        // between the two.
        let head = notes_as_markdown(title, authors, []);
        let whole = notes_as_markdown(title, authors, &notes);
        let below = whole.strip_prefix(&head).unwrap_or(&whole);
        let mut out = format!(
            "{head}\n{}\n\n{}\n\n{NOT_THE_TEXT}\n",
            self.what_it_is(),
            place_sentence(self.reading.as_ref())
        );
        if self.notes.is_empty() {
            out.push_str("\nThere are no notes in it yet.\n");
        }
        out.push_str(below);
        if left > 0 {
            out.push_str(&format!("\n{}\n", unread_notes(left)));
        }
        out
    }

    /// "EPUB, 1.2 MB, alice.epub".
    fn what_it_is(&self) -> String {
        format!(
            "{}, {}, the file {}",
            self.manifest.kind.label(),
            innerword_page::megabytes(self.manifest.len),
            quoted_excerpt(&self.manifest.name)
        )
    }
}

fn unread_notes(count: usize) -> String {
    match count {
        1 => "1 note could not be read by this version and is left out.".to_string(),
        count => format!("{count} notes could not be read by this version and are left out."),
    }
}

fn percent(fraction: f64) -> f64 {
    (fraction * 100.0).round()
}

/// Where the reader is, in a sentence.
fn place_sentence(reading: Option<&BookReading>) -> String {
    let Some(reading) = reading else {
        return "Nobody has opened it yet.".to_string();
    };
    let mut out = format!("The reader is at {} %", percent(reading.fraction));
    if !reading.label.trim().is_empty() {
        out.push_str(&format!(" ({})", quoted_excerpt(reading.label.trim())));
    }
    if percent(reading.furthest) > percent(reading.fraction) {
        out.push_str(&format!(
            " and has read as far as {} %",
            percent(reading.furthest)
        ));
    }
    out.push('.');
    if reading.finished_at.is_some() {
        out.push_str(" The book is marked as finished.");
    }
    out
}

impl Library {
    /// The books of the library, live and in the trash (marked), in the order the library
    /// lists them, each with what it is, where the reader is in it and how much is written on
    /// it. With a folder: the books in it, at any depth. One whose record cannot be read is
    /// listed all the same and says why.
    pub fn books(&self, request: &BooksRequest) -> Result<BooksList> {
        let session = self.reader()?;
        let store = &session.store;
        let index = Index::load(store)?;
        let within: Option<HashSet<FolderId>> = match &request.folder {
            Some(target) => index.live_folder_or_root(store, target)?.map(|folder| {
                let mut ids = HashSet::new();
                if let Some(node) = index.node(folder.id) {
                    subtree(node, &mut ids);
                }
                ids
            }),
            None => None,
        };
        let mut books = Vec::new();
        for listed in store.books()? {
            let meta = &listed.meta;
            if let Some(within) = &within
                && !meta.folder_id.is_some_and(|id| within.contains(&id))
            {
                continue;
            }
            let read = Manifest::from_json(&store.document(meta.id)?.content);
            books.push(BookListed {
                book: index.document_summary(store, meta),
                trashed: meta.trashed_at.is_some(),
                unreadable: read.as_ref().err().map(ToString::to_string),
                summary: read
                    .ok()
                    .map(|manifest| summary(&manifest, listed.reading.as_ref(), listed.counts)),
            });
        }
        Ok(BooksList { books })
    }
}

/// [`Library::read`] of a book: what it is, where the reader is and the notes in the book's
/// order (the same in Markdown and as plain text), or as JSON the record of its file. Never
/// the text of the book.
pub(crate) fn read(
    store: &Store,
    index: &Index,
    meta: &DocumentMeta,
    request: &ReadRequest,
) -> Result<DocumentText> {
    if let Some(heading) = &request.heading {
        return Err(Error::invalid(format!(
            "{} is a book: its own text is not given here, so the section {} cannot be read; \
             read it whole for its notes",
            quoted_excerpt(title_of(meta)),
            quoted_excerpt(heading)
        )));
    }
    let read = Read::of(store, meta)?;
    let content = match request.format {
        TextFormat::Json => {
            serde_json::to_string_pretty(&read.manifest).map_err(|error| unreadable(meta, error))?
        }
        TextFormat::Markdown | TextFormat::PlainText => read.as_markdown(meta),
    };
    let notes = read
        .notes
        .iter()
        .map(|note| BookNoteInfo {
            kind: note.kind.clone(),
            page: page_of(&note.place),
            fraction: note.sort,
            quote: note.quote.clone(),
            text: note.text.clone(),
            created_at: Time(note.created_at),
            updated_at: Time(note.updated_at),
        })
        .collect();
    Ok(DocumentText {
        document: index.document_summary(store, meta),
        format: request.format,
        content,
        section: None,
        comments: request.comments.then(Vec::new),
        images: Vec::new(),
        page: None,
        board: None,
        book: Some(BookInfo {
            summary: read.summary(),
            notes: Some(notes),
        }),
    })
}

/// [`Library::info`] of a book.
pub(crate) fn info(store: &Store, index: &Index, meta: &DocumentMeta) -> Result<DocumentInfo> {
    let read = Read::of(store, meta)?;
    Ok(DocumentInfo {
        document: index.document_summary(store, meta),
        custom_title: meta.title != read.manifest.title,
        paragraphs: 0,
        characters_no_spaces: 0,
        reading_minutes: 0,
        headings: Vec::new(),
        open_comments: 0,
        resolved_comments: 0,
        versions: store.snapshots(meta.id)?.len(),
        settings: content::settings_info(&DocumentSettings::default()),
        page: None,
        board: None,
        book: Some(BookInfo {
            summary: read.summary(),
            notes: None,
        }),
    })
}

/// [`rename_document`](crate::items::rename_document) of a book: its name in the library, and
/// nothing of its file. With `follow_text` it has the title its file gives again.
pub(crate) fn rename(
    session: &mut Session<'_>,
    index: &Index,
    meta: &DocumentMeta,
    request: &RenameDocumentRequest,
) -> Result<DocumentChanged> {
    let own = if request.follow_text {
        stored_manifest(session.store, meta)?.title
    } else {
        String::new()
    };
    crate::pages::rename_to(session, index, meta, request, own)
}

// ----- export --------------------------------------------------------------------------------

/// The formats a file name says a book is in. More than one: a zipped FB2 and a comic are
/// both ZIP archives, and Kindle books have several names.
fn kinds_named(extension: &str) -> &'static [BookKind] {
    match extension.to_ascii_lowercase().as_str() {
        "pdf" => &[BookKind::Pdf],
        "epub" => &[BookKind::Epub],
        "mobi" | "azw" | "azw3" | "prc" => &[BookKind::Mobi],
        "fb2" => &[BookKind::Fb2],
        "fbz" => &[BookKind::Fbz],
        "cbz" => &[BookKind::Cbz],
        "zip" => &[BookKind::Fbz, BookKind::Cbz],
        _ => &[],
    }
}

/// Whether an export of a book writes its notes (else its file): what the request says, else
/// the ending of the path. An ending of another format than the book's is refused, so that no
/// EPUB is written as `book.pdf`; one that names no format is taken as it is.
fn wants_notes(meta: &DocumentMeta, kind: BookKind, request: &ExportRequest) -> Result<bool> {
    let refused = || Err(content::not_in_that_format(meta));
    if request.original {
        return match request.format {
            None | Some(ExportFormat::File) => Ok(false),
            Some(_) => refused(),
        };
    }
    match request.format {
        Some(ExportFormat::File) => Ok(false),
        Some(ExportFormat::Markdown) => Ok(true),
        Some(ExportFormat::Pdf) if kind == BookKind::Pdf => Ok(false),
        Some(_) => refused(),
        None => {
            let extension = request.path.extension().and_then(|ending| ending.to_str());
            let extension = extension.unwrap_or_default();
            let named = kinds_named(extension);
            match ExportFormat::parse(extension) {
                Some(ExportFormat::Markdown) => Ok(true),
                _ if named.contains(&kind) => Ok(false),
                None | Some(ExportFormat::File) if named.is_empty() => Ok(false),
                _ => refused(),
            }
        }
    }
}

/// [`Library::export`] of a book: its file as it came, held against its length and its hash
/// as it is written, or its notes as Markdown.
pub(crate) fn export(
    store: &Store,
    index: &Index,
    meta: &DocumentMeta,
    request: &ExportRequest,
    path: PathBuf,
) -> Result<Exported> {
    let read = Read::of(store, meta)?;
    let notes = wants_notes(meta, read.manifest.kind, request)?;
    if path.is_dir() {
        return Err(Error::invalid(format!(
            "{} is a directory; name the file to write",
            path.display()
        )));
    }
    if path.exists() && !request.overwrite {
        return Err(Error::FileExists { path });
    }
    let mut exported = Exported {
        path,
        format: if notes {
            ExportFormat::Markdown
        } else {
            ExportFormat::File
        },
        bytes: read.manifest.len,
        title: title_of(meta).to_string(),
        documents: vec![index.document_summary(store, meta)],
        assets: Vec::new(),
        files: 0,
        warnings: Vec::new(),
        dry_run: request.dry_run,
    };
    if !request.dry_run
        && let Some(parent) = exported.path.parent()
    {
        std::fs::create_dir_all(parent).map_err(io(parent))?;
    }
    if notes {
        let (notes, left) = read.readable();
        let text = notes_as_markdown(title_of(meta), &read.manifest.authors, &notes);
        exported.bytes = text.len() as u64;
        if left > 0 {
            exported.warnings.push(unread_notes(left));
        }
        if !request.dry_run {
            write_whole(&exported.path, text.as_bytes())?;
        }
        return Ok(exported);
    }
    if request.dry_run {
        // The same reading, to nowhere: a book whose file is damaged is said here too.
        file_into(
            store,
            meta,
            &read.manifest,
            &mut std::io::sink(),
            Path::new(""),
        )?;
    } else {
        write_beside(&exported.path, |file| {
            file_into(store, meta, &read.manifest, file, &exported.path)
        })?;
    }
    Ok(exported)
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Writes the file of a book to `out` (the one at `path`), one piece in memory at a time.
fn file_into(
    store: &Store,
    meta: &DocumentMeta,
    manifest: &Manifest,
    out: &mut impl std::io::Write,
    path: &Path,
) -> Result<()> {
    // An error of the library is told from one of the file that is written.
    let failed: RefCell<Option<StoreError>> = RefCell::new(None);
    let piece = |name: &str| match FileId::parse(name).map(|id| store.file_bytes(&id)) {
        Some(Ok(bytes)) => Ok(bytes),
        None => Ok(None),
        Some(Err(error)) => {
            let said = std::io::Error::other(error.to_string());
            failed.borrow_mut().replace(error);
            Err(said)
        }
    };
    let written = write_out(manifest, piece, out);
    if let Some(error) = failed.into_inner() {
        return Err(Error::Store(error));
    }
    written.map_err(|error| match error {
        WriteOutError::Broken => Error::failed(format!(
            "a part of the file of {} is missing from the library or damaged, so it was not \
             exported",
            quoted_excerpt(title_of(meta))
        )),
        WriteOutError::Io(source) => io(path)(source),
    })
}
