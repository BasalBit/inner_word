//! Books: where the reader is in one, and what they wrote on it.
//!
//! A book is a row of `documents` of the kind [`DocumentKind::Book`] (schema 7). Its content
//! is the manifest `innerword_book` writes, which names the pieces of the file
//! (`"file":"<32 hex digits>"`, [`crate::Store::put_file`]) and never changes after the
//! import. What does change stands beside it in two tables: `book_reading` has one row for a
//! book that was opened, `book_notes` one for each note. The store treats the places and the
//! notes as opaque JSON; `innerword_book::Note` and `Place` are what checks them.
//!
//! The place is written several times a minute while somebody reads, so it touches nothing
//! else: not the row of the book, not its `updated_at`, not the search index. A note is a
//! change of the book: it moves `updated_at`, and its words are searched (`plain_text` of a
//! book is its authors, then the quotes and texts of its notes).

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::Store;
use crate::documents::{DOC_META_COLS, NewItem, insert_item, meta_from_row, require_kind};
use crate::error::{Result, StoreError};
use crate::ids::{DocumentId, FolderId};
use crate::schema::{self, BOOK_SCHEMA_VERSION};
use crate::{DocumentKind, DocumentMeta};

/// The place of a book nobody has read in, as `innerword_book::Place` writes it.
const START: &str = r#"{"fraction":0.0}"#;

/// Where the reader is in a book.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BookReading {
    /// The place, as JSON (`innerword_book::Place`).
    pub place: String,
    /// How far into the book it is, 0 to 1.
    pub fraction: f64,
    /// How far the reader ever read, 0 to 1. Never lowered.
    pub furthest: f64,
    /// The place `furthest` was reached at, as JSON.
    pub furthest_place: String,
    /// The page or the chapter the place is on, in the words the reader was shown.
    pub label: String,
    /// When the book was finished, unix ms; `None` while it is not.
    pub finished_at: Option<i64>,
    /// When the book was opened last, unix ms.
    pub opened_at: i64,
    /// When the place changed last, unix ms.
    pub updated_at: i64,
}

/// A new place in a book ([`Store::set_book_place`]).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NewBookPlace<'a> {
    /// The place, as JSON (`innerword_book::Place`).
    pub place: &'a str,
    /// How far into the book it is, 0 to 1.
    pub fraction: f64,
    /// The page or the chapter, in the words the reader is shown.
    pub label: &'a str,
    /// Whether the reader came here by reading on. Only then can it be the furthest place: a
    /// jump to the last page is not a book that was read.
    pub by_reading: bool,
}

/// What a note is made of ([`Store::put_book_note`]).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NewBookNote<'a> {
    /// The note's own name in every library: 32 lowercase hex digits.
    pub uid: &'a str,
    /// `"ink"`, `"highlight"`, `"underline"`, `"text"` or `"bookmark"`.
    pub kind: &'a str,
    /// Where it is, as JSON (`innerword_book::Place`).
    pub place: &'a str,
    /// Its order in the book, 0 to 1.
    pub sort: f64,
    /// What belongs to its kind, as JSON (`innerword_book::Note::data_json`).
    pub data: &'a str,
    /// The words it marks. Searched.
    pub quote: &'a str,
    /// What the reader wrote. Searched.
    pub text: &'a str,
}

/// A stored note of a book.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BookNote {
    /// The note's own name, 32 lowercase hex digits.
    pub uid: String,
    /// `"ink"`, `"highlight"`, `"underline"`, `"text"` or `"bookmark"`.
    pub kind: String,
    /// Where it is, as JSON.
    pub place: String,
    /// Its order in the book, 0 to 1.
    pub sort: f64,
    /// What belongs to its kind, as JSON.
    pub data: String,
    /// The words it marks.
    pub quote: String,
    /// What the reader wrote.
    pub text: String,
    /// When it was made, unix ms.
    pub created_at: i64,
    /// When it changed last, unix ms.
    pub updated_at: i64,
}

/// How much is written on a book.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookNoteCounts {
    /// Highlights, underlines and typed notes.
    pub notes: u64,
    /// Pencil strokes.
    pub strokes: u64,
    /// Bookmarks.
    pub bookmarks: u64,
}

/// A book in a listing ([`Store::books`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BookMeta {
    /// The item.
    pub meta: DocumentMeta,
    /// Where the reader is; `None` for a book that was never opened.
    pub reading: Option<BookReading>,
    /// What is written on it.
    pub counts: BookNoteCounts,
}

const READING_COLS: &str =
    "place, fraction, furthest, furthest_place, label, finished_at, opened_at, updated_at";

fn reading_from_row(row: &Row<'_>, first: usize) -> rusqlite::Result<BookReading> {
    Ok(BookReading {
        place: row.get(first)?,
        fraction: row.get(first + 1)?,
        furthest: row.get(first + 2)?,
        furthest_place: row.get(first + 3)?,
        label: row.get(first + 4)?,
        finished_at: row.get(first + 5)?,
        opened_at: row.get(first + 6)?,
        updated_at: row.get(first + 7)?,
    })
}

const NOTE_COLS: &str = "uid, kind, place, sort, data, quote, text, created_at, updated_at";

fn note_from_row(row: &Row<'_>) -> rusqlite::Result<BookNote> {
    Ok(BookNote {
        uid: row.get(0)?,
        kind: row.get(1)?,
        place: row.get(2)?,
        sort: row.get(3)?,
        data: row.get(4)?,
        quote: row.get(5)?,
        text: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

/// A share brought into 0 to 1; what is no number is 0, which SQLite could not store.
fn share(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Whether the library has the tables of books.
fn has_books(conn: &Connection) -> Result<bool> {
    Ok(schema::version(conn)? >= BOOK_SCHEMA_VERSION)
}

/// The row of a book that was opened, `None` for one that was not.
fn reading_of(conn: &Connection, id: DocumentId) -> Result<Option<BookReading>> {
    Ok(conn
        .query_row(
            &format!("SELECT {READING_COLS} FROM book_reading WHERE document_id = ?1"),
            [id],
            |row| reading_from_row(row, 0),
        )
        .optional()?)
}

/// The authors a manifest names: the one thing the store reads of it beside the names of the
/// pieces, because a note's change makes the searched text of the book again.
fn authors_in(manifest: &str) -> Vec<String> {
    #[derive(Deserialize)]
    struct Authors {
        #[serde(default)]
        authors: Vec<String>,
    }
    serde_json::from_str::<Authors>(manifest).map_or_else(|_| Vec::new(), |read| read.authors)
}

/// Makes the searched text of a book again from its authors and its notes, and writes it
/// where it is another one: the search index follows every write of the column.
fn search_text_again(tx: &Transaction<'_>, id: DocumentId) -> Result<()> {
    let manifest: String =
        tx.query_row("SELECT content FROM documents WHERE id = ?1", [id], |r| {
            r.get(0)
        })?;
    let mut lines = vec![authors_in(&manifest).join(", ")];
    {
        let mut stmt = tx.prepare(
            "SELECT quote, text FROM book_notes
             WHERE document_id = ?1 AND (quote <> '' OR text <> '') ORDER BY sort, id",
        )?;
        let mut rows = stmt.query([id])?;
        while let Some(row) = rows.next()? {
            lines.push(row.get(0)?);
            lines.push(row.get(1)?);
        }
    }
    lines.retain(|line| !line.trim().is_empty());
    tx.execute(
        "UPDATE documents SET plain_text = ?2 WHERE id = ?1 AND plain_text <> ?2",
        params![id, lines.join("\n")],
    )?;
    Ok(())
}

/// Copies the place and the notes of a book to a copy of it, the notes under new uids.
pub(crate) fn copy_reading_and_notes(
    conn: &Connection,
    from: DocumentId,
    to: DocumentId,
) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT INTO book_reading (document_id, {READING_COLS})
             SELECT ?2, {READING_COLS} FROM book_reading WHERE document_id = ?1"
        ),
        params![from, to],
    )?;
    conn.execute(
        "INSERT INTO book_notes
             (uid, document_id, kind, place, sort, data, quote, text, created_at, updated_at)
         SELECT lower(hex(randomblob(16))), ?2, kind, place, sort, data, quote, text,
                created_at, updated_at
         FROM book_notes WHERE document_id = ?1 ORDER BY id",
        params![from, to],
    )?;
    Ok(())
}

impl Store {
    /// Creates a book in `folder` (or at the root), after its sibling documents, as
    /// [`Store::create_page`] creates a page. `manifest` is the JSON of
    /// `innerword_book::Manifest`. `NotFound` for a missing or trashed folder.
    ///
    /// **The library goes to schema 7 here**, lazily: the steps it has not taken are taken
    /// inside this transaction, so a failure leaves all of it undone. A library without a
    /// book stays readable by a version that does not know them.
    ///
    /// **The store names no file it does not have**: the pieces are stored first, each in a
    /// transaction of its own ([`Store::put_file`], or [`crate::ImageFile::put_file`] on
    /// another thread), and a manifest that names one that is not there is refused with
    /// [`StoreError::FilesMissing`] and nothing is written. No bytes are read for that.
    pub fn create_book(
        &mut self,
        folder: Option<FolderId>,
        title: &str,
        manifest: &str,
    ) -> Result<DocumentMeta> {
        let missing = self.files_missing(manifest)?;
        if !missing.is_empty() {
            return Err(StoreError::FilesMissing { ids: missing });
        }
        let now = self.now();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        schema::take_steps_up_to(&tx, BOOK_SCHEMA_VERSION)?;
        let meta = insert_item(
            &tx,
            folder,
            &NewItem {
                kind: DocumentKind::Book,
                title,
                content: manifest,
                plain_text: &authors_in(manifest).join(", "),
                word_count: 0,
                char_count: 0,
                source_url: None,
            },
            now,
        )?;
        tx.commit()?;
        Ok(meta)
    }

    /// Every book, live and trashed, most recently updated first (`trashed_at` says which is
    /// which), with the place of the reader and how much is written on it. No manifest is
    /// read.
    pub fn books(&self) -> Result<Vec<BookMeta>> {
        if !has_books(&self.conn)? {
            return Ok(Vec::new());
        }
        // The three reads see one moment. Deferred: it only reads, and waits for no writer.
        let tx = self.conn.unchecked_transaction()?;
        let mut counts = std::collections::HashMap::new();
        {
            let mut stmt = tx.prepare(counts_query())?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let of_book: &mut BookNoteCounts = counts.entry(row.get::<_, i64>(0)?).or_default();
                let kind: String = row.get(1)?;
                let count = crate::ids::count_from_sql(row.get(2)?);
                match kind.as_str() {
                    "ink" => of_book.strokes += count,
                    "bookmark" => of_book.bookmarks += count,
                    _ => of_book.notes += count,
                }
            }
        }
        let mut stmt = tx.prepare(&books_query())?;
        let metas: Vec<DocumentMeta> = stmt
            .query_map([], meta_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        metas
            .into_iter()
            .map(|meta| {
                Ok(BookMeta {
                    reading: reading_of(&tx, meta.id)?,
                    counts: counts.remove(&meta.id.0).unwrap_or_default(),
                    meta,
                })
            })
            .collect()
    }

    /// The book whose file has this SHA-256 (64 hex digits, as its manifest names it), for an
    /// import of a file the library has already: a live one before one in the trash. `None`
    /// when there is none.
    pub fn book_by_sha256(&self, sha256: &str) -> Result<Option<DocumentMeta>> {
        if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Ok(None);
        }
        let token = format!("\"sha256\":\"{}\"", sha256.to_ascii_lowercase());
        let mut found = self.query_metas(
            &format!(
                "SELECT {DOC_META_COLS} FROM documents
                 WHERE kind = 'book' AND instr(content, ?1) > 0
                 ORDER BY trashed_at IS NOT NULL, updated_at DESC, id DESC LIMIT 1"
            ),
            [token],
        )?;
        Ok(found.pop())
    }

    /// The live book that was read in or opened last; `None` when none ever was.
    pub fn book_read_last(&self) -> Result<Option<DocumentMeta>> {
        if !has_books(&self.conn)? {
            return Ok(None);
        }
        let mut found = self.query_metas(
            &format!(
                "SELECT {DOC_META_COLS} FROM documents
                 WHERE id = (
                     SELECT r.document_id FROM book_reading r
                     JOIN documents d ON d.id = r.document_id
                     WHERE d.trashed_at IS NULL
                     ORDER BY max(r.opened_at, r.updated_at) DESC, r.document_id LIMIT 1
                 )"
            ),
            [],
        )?;
        Ok(found.pop())
    }

    /// Where the reader is in a book, live or trashed; `None` when it was never opened.
    /// [`StoreError::WrongKind`] for an item that is no book.
    pub fn book_reading(&self, id: DocumentId) -> Result<Option<BookReading>> {
        require_kind(&self.conn, id, DocumentKind::Book)?;
        reading_of(&self.conn, id)
    }

    /// A book was opened: makes it the one read last. A book that was never opened is now at
    /// its start. The row of the book is not touched.
    pub fn book_opened(&mut self, id: DocumentId) -> Result<BookReading> {
        self.change_reading(id, |tx, now| {
            tx.execute(
                "INSERT INTO book_reading
                     (document_id, place, fraction, furthest, furthest_place, opened_at, updated_at)
                 VALUES (?1, ?2, 0.0, 0.0, ?2, ?3, ?3)
                 ON CONFLICT(document_id) DO UPDATE SET opened_at = excluded.opened_at",
                params![id, START, now],
            )
        })
    }

    /// The reader is at another place. `furthest` follows only when they came there by
    /// reading ([`NewBookPlace::by_reading`]) and is never lowered.
    ///
    /// Called several times a minute while somebody reads: it writes one small row and
    /// nothing of the book's own (its `updated_at` and the search index stay). Works on a
    /// trashed book, as [`Store::save_document`] does.
    pub fn set_book_place(
        &mut self,
        id: DocumentId,
        place: &NewBookPlace<'_>,
    ) -> Result<BookReading> {
        let fraction = share(place.fraction);
        self.change_reading(id, |tx, now| {
            tx.execute(
                "INSERT INTO book_reading
                     (document_id, place, fraction, furthest, furthest_place, label, opened_at,
                      updated_at)
                 VALUES (?1, ?2, ?3, iif(?5, ?3, 0.0), iif(?5, ?2, ?6), ?4, ?7, ?7)
                 ON CONFLICT(document_id) DO UPDATE SET
                     place = excluded.place,
                     fraction = excluded.fraction,
                     label = excluded.label,
                     updated_at = excluded.updated_at,
                     furthest = max(furthest, excluded.furthest),
                     furthest_place = iif(excluded.furthest > furthest,
                                          excluded.furthest_place, furthest_place)",
                params![
                    id,
                    place.place,
                    fraction,
                    place.label,
                    place.by_reading,
                    START,
                    now
                ],
            )
        })
    }

    /// Marks a book as finished now, or as not finished. The place stays.
    pub fn set_book_finished(&mut self, id: DocumentId, finished: bool) -> Result<BookReading> {
        self.change_reading(id, |tx, now| {
            tx.execute(
                "INSERT INTO book_reading
                     (document_id, place, fraction, furthest, furthest_place, finished_at,
                      opened_at, updated_at)
                 VALUES (?1, ?2, 0.0, 0.0, ?2, ?3, ?4, ?4)
                 ON CONFLICT(document_id) DO UPDATE SET finished_at = excluded.finished_at",
                params![id, START, finished.then_some(now), now],
            )
        })
    }

    /// One change of the row of a book in `book_reading`, in a transaction of its own; the
    /// row after it.
    fn change_reading(
        &mut self,
        id: DocumentId,
        change: impl FnOnce(&Transaction<'_>, i64) -> rusqlite::Result<usize>,
    ) -> Result<BookReading> {
        let now = self.now();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_kind(&tx, id, DocumentKind::Book)?;
        change(&tx, now)?;
        let reading = tx.query_row(
            &format!("SELECT {READING_COLS} FROM book_reading WHERE document_id = ?1"),
            [id],
            |row| reading_from_row(row, 0),
        )?;
        tx.commit()?;
        Ok(reading)
    }

    /// Every note of a book, live or trashed, in the order of the book.
    pub fn book_notes(&self, id: DocumentId) -> Result<Vec<BookNote>> {
        require_kind(&self.conn, id, DocumentKind::Book)?;
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {NOTE_COLS} FROM book_notes WHERE document_id = ?1 ORDER BY sort, id"
        ))?;
        let notes = stmt
            .query_map([id], note_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(notes)
    }

    /// Stores a note of a book: a new one, or a new form of the one of this book that has its
    /// uid (which keeps the time it was made). Moves the book's `updated_at`; its words are
    /// searched from now. A note that says what is stored already writes nothing.
    ///
    /// The caller has checked the note (`innerword_book::Note::from_json`): the store keeps
    /// what it is given. A uid that a note of another book has is refused with
    /// [`StoreError::NoteOfAnotherBook`]. Works on a trashed book, as
    /// [`Store::save_document`] does.
    pub fn put_book_note(&mut self, id: DocumentId, note: &NewBookNote<'_>) -> Result<BookNote> {
        let now = self.now();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_kind(&tx, id, DocumentKind::Book)?;
        let before = tx
            .query_row(
                &format!("SELECT {NOTE_COLS}, document_id FROM book_notes WHERE uid = ?1"),
                [note.uid],
                |row| Ok((note_from_row(row)?, row.get::<_, i64>(9)?)),
            )
            .optional()?;
        let before = match before {
            Some((_, book)) if book != id.0 => {
                return Err(StoreError::NoteOfAnotherBook {
                    uid: note.uid.to_owned(),
                });
            }
            Some((before, _)) => Some(before),
            None => None,
        };
        let after = BookNote {
            uid: note.uid.to_owned(),
            kind: note.kind.to_owned(),
            place: note.place.to_owned(),
            sort: share(note.sort),
            data: note.data.to_owned(),
            quote: note.quote.to_owned(),
            text: note.text.to_owned(),
            created_at: before.as_ref().map_or(now, |before| before.created_at),
            updated_at: before.as_ref().map_or(now, |before| before.updated_at),
        };
        if before.as_ref() == Some(&after) {
            return Ok(after);
        }
        let after = BookNote {
            updated_at: now,
            ..after
        };
        tx.execute(
            &format!(
                "INSERT INTO book_notes (document_id, {NOTE_COLS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(uid) DO UPDATE SET
                     kind = excluded.kind, place = excluded.place, sort = excluded.sort,
                     data = excluded.data, quote = excluded.quote, text = excluded.text,
                     updated_at = excluded.updated_at"
            ),
            params![
                id,
                after.uid,
                after.kind,
                after.place,
                after.sort,
                after.data,
                after.quote,
                after.text,
                after.created_at,
                after.updated_at
            ],
        )?;
        let has_words = |note: &BookNote| !note.quote.is_empty() || !note.text.is_empty();
        // A pencil stroke has no words, and there can be thousands of them.
        if has_words(&after) || before.as_ref().is_some_and(has_words) {
            search_text_again(&tx, id)?;
        }
        tx.execute(
            "UPDATE documents SET updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        tx.commit()?;
        Ok(after)
    }

    /// Deletes the note of this book with this uid; whether there was one. Moves the book's
    /// `updated_at` when there was.
    pub fn delete_book_note(&mut self, id: DocumentId, uid: &str) -> Result<bool> {
        let now = self.now();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_kind(&tx, id, DocumentKind::Book)?;
        let had_words: Option<bool> = tx
            .query_row(
                "DELETE FROM book_notes WHERE uid = ?1 AND document_id = ?2
                 RETURNING quote <> '' OR text <> ''",
                params![uid, id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(had_words) = had_words else {
            return Ok(false);
        };
        if had_words {
            search_text_again(&tx, id)?;
        }
        tx.execute(
            "UPDATE documents SET updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        tx.commit()?;
        Ok(true)
    }
}

/// The query of [`Store::books`], by itself so that a test can hold its plan to the covering
/// index (`schema.rs`).
pub(crate) fn books_query() -> String {
    format!(
        "SELECT {DOC_META_COLS} FROM documents INDEXED BY documents_meta
         WHERE kind = 'book' ORDER BY updated_at DESC, id DESC"
    )
}

/// How many notes of each kind every book has, answered from the index of the notes: the
/// strokes of a book can be megabytes.
pub(crate) fn counts_query() -> &'static str {
    "SELECT document_id, kind, count(*) FROM book_notes INDEXED BY book_notes_by_book
     GROUP BY document_id, kind"
}
