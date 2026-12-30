//! A book's file on its way into the library.
//!
//! An import stores the pieces of a book one after the other and writes its row at the end.
//! One that ends before (the disk is full, it was cancelled) would leave pieces that nothing
//! names: up to a gigabyte, on a disk that may have nothing left for the next save of a text,
//! until the collector takes them a month later. So they go at once ([`NewBookFile`]).
//!
//! This is the one deletion of stored bytes beside the collector's (`collect.rs`). Only what
//! this very import stored, and what was not there before it, can go; and each is looked for
//! in the stored content once more, while nobody else can write to the library: what
//! something names stays.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use super::file::{self, Mode, Table};
use super::{FileId, FileInfo, ImageFile, collect, copy, scan};
use crate::clock::Clock;
use crate::error::Result;
use crate::paths::images_path;
use crate::schema;

/// How many files go in one transaction: 32 MB of the pieces of a book. A save of the library
/// waits for no more.
const FILES_AT_ONCE: usize = 4;

/// A piece that imports of this process are storing.
struct InUse {
    /// How many imports it is a piece of: a file that is added again right after it was
    /// cancelled is read while the first import is still putting its pieces away.
    imports: u32,
    /// It was not there before them.
    new: bool,
}

/// The pieces of every import of this process that is under way, by the library and the id.
static IN_USE: Mutex<BTreeMap<(PathBuf, FileId), InUse>> = Mutex::new(BTreeMap::new());

fn in_use() -> MutexGuard<'static, BTreeMap<(PathBuf, FileId), InUse>> {
    IN_USE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The pieces of a book that is being read in, stored in the `images.db` of a library by a
/// connection of its own.
///
/// **What it stored goes again when it is dropped**, unless [`keep`](Self::keep) says that the
/// book has its row; that reads through every byte that goes, so it belongs on the thread that
/// reads the book. To delete is to write, too: on a disk with nothing left at all nothing can
/// go, so whoever stores a book looks at [`crate::free_space`] before every piece and stops
/// while there is room.
pub struct NewBookFile {
    database: PathBuf,
    images: ImageFile,
    pieces: Vec<FileId>,
}

impl NewBookFile {
    /// For a book of the library whose database is `database`. Nothing is opened yet.
    pub fn beside(database: &Path) -> NewBookFile {
        NewBookFile {
            database: database.to_path_buf(),
            images: ImageFile::beside(database),
            pieces: Vec::new(),
        }
    }

    /// Whether the library has the file `id`.
    pub fn is_there(&self, id: &FileId) -> Result<bool> {
        Ok(self.images.file_info(id)?.is_some())
    }

    /// Stores the next piece, as [`ImageFile::put_file`] does.
    pub fn put(&mut self, bytes: &[u8]) -> Result<FileInfo> {
        let id = FileId::of(bytes);
        let mut in_use = in_use();
        let new = !self.is_there(&id)?;
        // Noted before it is stored: a write that fails halfway is put away too.
        let piece = in_use
            .entry((self.database.clone(), id))
            .or_insert(InUse { imports: 0, new });
        piece.new |= new;
        if !self.pieces.contains(&id) {
            piece.imports += 1;
            self.pieces.push(id);
        }
        self.images.put_file(bytes)
    }

    /// The book has its row: its pieces stay.
    pub fn keep(mut self) {
        let mut in_use = in_use();
        for id in std::mem::take(&mut self.pieces) {
            // Another import of the same file has nothing to take away any more either.
            if let Some(piece) = in_use.get_mut(&(self.database.clone(), id)) {
                piece.new = false;
            }
            self.let_go(id, &mut in_use);
        }
    }

    /// This import is done with the piece `id`; whether it has to go with it.
    fn let_go(&self, id: FileId, in_use: &mut BTreeMap<(PathBuf, FileId), InUse>) -> bool {
        let key = (self.database.clone(), id);
        let Some(piece) = in_use.get_mut(&key) else {
            return false;
        };
        piece.imports -= 1;
        if piece.imports > 0 {
            return false;
        }
        in_use.remove(&key).is_some_and(|piece| piece.new)
    }
}

impl Drop for NewBookFile {
    fn drop(&mut self) {
        // Held until they are gone: an import of the same file that begins now stores its
        // pieces after it, and not beside it.
        let mut in_use = in_use();
        let mut go = std::mem::take(&mut self.pieces);
        go.retain(|id| self.let_go(*id, &mut in_use));
        // What cannot go now goes with the collector.
        let _ = take_back(&self.database, &go);
    }
}

/// Takes `files` out of the `images.db` beside `database` again, all that nothing names, and
/// gives their space back to the disk; answers how many went.
fn take_back(database: &Path, files: &[FileId]) -> Result<u64> {
    if files.is_empty() {
        return Ok(0);
    }
    let Some(images) = file::open(&images_path(database), Mode::Write)? else {
        return Ok(0);
    };
    let mut library = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    schema::configure(&library)?;
    schema::inspect(&library)?;
    // As the collector does: should the copy among the backups have got one meanwhile, it goes
    // there with the next run.
    let marked: Vec<_> = files
        .iter()
        .map(|id| (Table::Files, id.to_hex(), 0))
        .collect();
    let _ = copy::mark_collected(database, &marked, Clock::system().now_ms());

    let mut taken = 0;
    let mut seen = data_version(&library)?;
    let mut named = scan::referenced_files(&library)?;
    for batch in files.chunks(FILES_AT_ONCE) {
        let begun = Instant::now();
        // Nobody writes to the library meanwhile, so nothing begins to name one of them.
        let held = library.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = data_version(&held)?;
        if now != seen {
            seen = now;
            named = scan::referenced_files(&held)?;
        }
        taken += delete_unnamed(&images, batch, &named)?;
        drop(held);
        file::let_others_write(begun);
    }
    if taken > 0 {
        collect::give_back_free_pages(&images);
    }
    Ok(taken)
}

/// Another number whenever another connection wrote to the library.
fn data_version(library: &Connection) -> Result<i64> {
    Ok(library.query_row("PRAGMA data_version", [], |row| row.get(0))?)
}

fn delete_unnamed(images: &Connection, files: &[FileId], named: &HashSet<FileId>) -> Result<u64> {
    let tx = Transaction::new_unchecked(images, TransactionBehavior::Immediate)?;
    let mut deleted = 0;
    for id in files.iter().filter(|id| !named.contains(id)) {
        deleted += tx.execute("DELETE FROM files WHERE id = ?1", [id.to_hex()])? as u64;
    }
    tx.commit()?;
    Ok(deleted)
}
