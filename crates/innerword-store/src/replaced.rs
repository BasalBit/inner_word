//! A file that is replaced or thrown away while it is open: somebody puts a backup in the place of the library.
//!
//! SQLite keeps what was written last in a journal beside the file (`-wal`). It leaves that where it is when the file
//! at the path is no longer the one it opened, and lays it over whatever file it finds there next: of a backup that
//! makes a file of pieces of both, which nobody can read any more. So whoever has a file open that is replaced takes
//! its journal away as he goes.

use std::path::{Path, PathBuf};

use crate::images::file::{FileIdentity, beside_it, file_identity};

/// The file a connection has open, as it was found right after.
pub(crate) struct Opened {
    path: PathBuf,
    file: Option<FileIdentity>,
    journal: Option<FileIdentity>,
}

impl Opened {
    /// The one at `path`, which a connection opened a moment ago and read from.
    pub fn at(path: &Path) -> Opened {
        Opened {
            path: path.to_owned(),
            file: file_identity(path),
            journal: file_identity(&beside_it(path, "-wal")),
        }
    }

    /// Whether another file is there now, or none, and the journal of this one still beside it.
    pub fn is_replaced(&self) -> bool {
        file_identity(&self.path) != self.file
            && self.journal.is_some()
            && file_identity(&beside_it(&self.path, "-wal")) == self.journal
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        if self.is_replaced() {
            for suffix in ["-wal", "-shm"] {
                // (Whoever has them open still has them.)
                let _ = std::fs::remove_file(beside_it(&self.path, suffix));
            }
        }
    }
}
