//! A book's file in pieces, and together again.

use std::io::{self, Read, Write};

use sha2::{Digest, Sha256};

use crate::limits::{MAX_BOOK_BYTES, PART_BYTES};
use crate::manifest::{Manifest, Part};
use crate::refusal::Refusal;

/// One piece of a file as it is read.
#[derive(Clone, Copy, Debug)]
pub struct Piece<'a> {
    /// The name its bytes are stored under: what `innerword_store::FileId::of` makes of them.
    pub file: &'a str,
    /// Its bytes: [`PART_BYTES`] of them, fewer in the last piece.
    pub bytes: &'a [u8],
    /// How many bytes of the file have been read, this piece included.
    pub read: u64,
}

/// A file that was read to its end: what a manifest says of its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pieces {
    /// Every piece, in order.
    pub parts: Vec<Part>,
    /// How many bytes the file has.
    pub len: u64,
    /// The SHA-256 of the whole file, 64 lowercase hex digits.
    pub sha256: String,
}

/// Why a file was not read to its end.
#[derive(Debug, PartialEq, Eq)]
pub enum Stopped<E> {
    /// The file cannot be a book: it is empty, too large, or cannot be read.
    Refused(Refusal),
    /// The caller stopped, for this reason: a piece could not be stored, or it was cancelled.
    ByCaller(E),
}

impl Pieces {
    /// Reads `file` to its end and hands each piece to `store`, one after the other; there is
    /// never more than one in memory. An error of `store` ends it.
    pub fn read<E>(
        mut file: impl Read,
        mut store: impl FnMut(Piece<'_>) -> Result<(), E>,
    ) -> Result<Pieces, Stopped<E>> {
        let refused = |error: io::Error| Stopped::Refused(error.into());
        let mut whole = Sha256::new();
        let mut parts = Vec::new();
        let mut len = 0;
        let mut bytes = Vec::with_capacity(PART_BYTES);
        loop {
            bytes.clear();
            (&mut file)
                .take(PART_BYTES as u64)
                .read_to_end(&mut bytes)
                .map_err(refused)?;
            if bytes.is_empty() {
                break;
            }
            len += bytes.len() as u64;
            if len > MAX_BOOK_BYTES {
                return Err(Stopped::Refused(Refusal::TooLarge));
            }
            whole.update(&bytes);
            let name = hex(&Sha256::digest(&bytes)[..16]);
            store(Piece {
                file: &name,
                bytes: &bytes,
                read: len,
            })
            .map_err(Stopped::ByCaller)?;
            parts.push(Part {
                file: name,
                len: bytes.len() as u64,
            });
            if bytes.len() < PART_BYTES {
                break;
            }
        }
        if parts.is_empty() {
            return Err(Stopped::Refused(Refusal::Empty));
        }
        Ok(Pieces {
            parts,
            len,
            sha256: hex(&whole.finalize()),
        })
    }
}

/// Why a book's file could not be put together again.
#[derive(Debug, thiserror::Error)]
pub enum WriteOutError {
    /// The library does not have a piece, or has others than the manifest names.
    #[error("a part of the book's file is missing or damaged")]
    Broken,
    /// Reading a piece or writing the file failed.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Writes the file of a book as it came: `read` answers the bytes stored under the name of a
/// piece (`None` when there are none), and what was written is held against the manifest's
/// length and SHA-256. After an error what stands in `out` is not the book: write to a file
/// that gets its name only at the end.
pub fn write_out(
    manifest: &Manifest,
    mut read: impl FnMut(&str) -> io::Result<Option<Vec<u8>>>,
    out: &mut impl Write,
) -> Result<(), WriteOutError> {
    let mut whole = Sha256::new();
    for part in &manifest.parts {
        let bytes = read(&part.file)?
            .filter(|bytes| bytes.len() as u64 == part.len)
            .ok_or(WriteOutError::Broken)?;
        whole.update(&bytes);
        out.write_all(&bytes)?;
    }
    if hex(&whole.finalize()) != manifest.sha256 {
        return Err(WriteOutError::Broken);
    }
    out.flush()?;
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
