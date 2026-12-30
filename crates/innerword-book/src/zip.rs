//! The directory of a ZIP archive, and one entry of it at a time.
//!
//! Only what [`crate::sniff`] asks: which files are in the archive, and the first bytes of a
//! few of them. The archive is untrusted: its directory is read with a cap, no number in it
//! is believed before the bytes it promises are there, and an entry is unpacked only as far
//! as the caller asks, whatever it says its size is.

use std::io::{self, Read, Seek, SeekFrom};

/// The largest directory that is read: an archive of a hundred thousand files has less.
const MAX_DIRECTORY_BYTES: u64 = 32 * 1024 * 1024;

/// How far from the end the last record of an archive can stand: its own 22 bytes and the
/// longest comment.
const MAX_END_BYTES: u64 = 22 + 65_535;

const STORED: u16 = 0;
const DEFLATED: u16 = 8;

/// An archive's directory.
pub(crate) struct Archive {
    pub(crate) entries: Vec<Entry>,
}

/// One file of an archive.
pub(crate) struct Entry {
    /// Its path, with `/` between the folders.
    pub(crate) name: String,
    /// Whether it wants a password.
    pub(crate) locked: bool,
    method: u16,
    /// Its bytes in the archive, as the directory says.
    packed: u64,
    /// Where its own header stands in the file.
    header: u64,
}

impl Entry {
    pub(crate) fn is_folder(&self) -> bool {
        self.name.ends_with('/')
    }

    /// The last part of the path.
    pub(crate) fn file_name(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }

    /// The ending of the file, in lowercase and without the dot.
    pub(crate) fn ending(&self) -> String {
        match self.file_name().rsplit_once('.') {
            Some((_, ending)) => ending.to_ascii_lowercase(),
            None => String::new(),
        }
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let bytes = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    let bytes = bytes.get(at..at.checked_add(8)?)?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

/// Up to `most` bytes from `at`; fewer when the file ends before.
pub(crate) fn read_at(file: &mut (impl Read + Seek), at: u64, most: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl Archive {
    /// Reads the directory of the archive in `file`, which has `len` bytes. `None` when it
    /// has none that can be read: the file is cut off or damaged.
    pub(crate) fn read(file: &mut (impl Read + Seek), len: u64) -> io::Result<Option<Archive>> {
        let from = len.saturating_sub(MAX_END_BYTES);
        let tail = read_at(file, from, MAX_END_BYTES)?;
        let Some(end) = tail
            .windows(4)
            .rposition(|bytes| bytes == b"PK\x05\x06")
            .filter(|at| at + 22 <= tail.len())
        else {
            return Ok(None);
        };
        let end_at = from + end as u64;
        let record = &tail[end..];
        let mut size = u64::from(u32_at(record, 12).unwrap_or(0));
        let mut start = u64::from(u32_at(record, 16).unwrap_or(0));
        let mut directory_end = end_at;
        // An archive with 64-bit numbers says so in a record before this one.
        if let Some(locator_at) = end_at.checked_sub(20) {
            let locator = read_at(file, locator_at, 20)?;
            if locator.starts_with(b"PK\x06\x07")
                && let Some(at) = u64_at(&locator, 8)
                && at < len
            {
                let wide = read_at(file, at, 56)?;
                if wide.starts_with(b"PK\x06\x06")
                    && let (Some(wide_size), Some(wide_start)) =
                        (u64_at(&wide, 40), u64_at(&wide, 48))
                {
                    size = wide_size;
                    start = wide_start;
                    directory_end = at;
                }
            }
        }
        if size > MAX_DIRECTORY_BYTES || size > directory_end {
            return Ok(None);
        }
        // Where the directory really stands: right before its end. When something was put in
        // front of the archive, every place it names is off by as much.
        let really = directory_end - size;
        let Some(shift) = really.checked_sub(start) else {
            return Ok(None);
        };
        let directory = read_at(file, really, size)?;
        let mut entries = Vec::new();
        let mut rest = directory.as_slice();
        while rest.starts_with(b"PK\x01\x02") {
            let Some((entry, taken)) = entry(rest, shift) else {
                return Ok(None);
            };
            entries.push(entry);
            rest = &rest[taken..];
        }
        if !rest.is_empty() && entries.is_empty() {
            return Ok(None);
        }
        Ok(Some(Archive { entries }))
    }

    /// The entry with this path, in any case.
    pub(crate) fn find(&self, path: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(path))
    }
}

/// The entry at the start of `rest`, and how many bytes of the directory it takes.
fn entry(rest: &[u8], shift: u64) -> Option<(Entry, usize)> {
    let flags = u16_at(rest, 8)?;
    let method = u16_at(rest, 10)?;
    let mut packed = u64::from(u32_at(rest, 20)?);
    let unpacked = u32_at(rest, 24)?;
    let name_len = usize::from(u16_at(rest, 28)?);
    let extra_len = usize::from(u16_at(rest, 30)?);
    let comment_len = usize::from(u16_at(rest, 32)?);
    let mut header = u64::from(u32_at(rest, 42)?);
    let name = rest.get(46..46 + name_len)?;
    let mut extra = rest.get(46 + name_len..46 + name_len + extra_len)?;
    // The 64-bit numbers of an entry, each there only where the short field is full.
    while let (Some(id), Some(size)) = (u16_at(extra, 0), u16_at(extra, 2)) {
        let end = (4 + usize::from(size)).min(extra.len());
        if id == 1 {
            let mut at = if unpacked == u32::MAX { 12 } else { 4 };
            if packed == u64::from(u32::MAX) {
                packed = u64_at(&extra[..end], at)?;
                at += 8;
            }
            if header == u64::from(u32::MAX) {
                header = u64_at(&extra[..end], at)?;
            }
        }
        extra = &extra[end..];
    }
    let entry = Entry {
        name: String::from_utf8_lossy(name).replace('\\', "/"),
        locked: flags & 1 != 0,
        method,
        packed,
        header: header.checked_add(shift)?,
    };
    let taken = 46 + name_len + extra_len + comment_len;
    (taken <= rest.len()).then_some((entry, taken))
}

/// The first `most` bytes of an entry, unpacked. `None` when it cannot be read as the
/// archive says it is; an entry that is damaged after some bytes gives those.
pub(crate) fn unpack(
    file: &mut (impl Read + Seek),
    entry: &Entry,
    most: u64,
) -> io::Result<Option<Vec<u8>>> {
    let header = read_at(file, entry.header, 30)?;
    let (Some(name_len), Some(extra_len)) = (u16_at(&header, 26), u16_at(&header, 28)) else {
        return Ok(None);
    };
    if !header.starts_with(b"PK\x03\x04") || entry.locked {
        return Ok(None);
    }
    let start = entry.header + 30 + u64::from(name_len) + u64::from(extra_len);
    file.seek(SeekFrom::Start(start))?;
    let packed = file.take(entry.packed);
    let mut bytes = Vec::new();
    match entry.method {
        STORED => {
            packed.take(most).read_to_end(&mut bytes)?;
        }
        DEFLATED => {
            let mut unpacked = flate2::read::DeflateDecoder::new(packed).take(most);
            if let Err(error) = unpacked.read_to_end(&mut bytes)
                && !matches!(
                    error.kind(),
                    io::ErrorKind::InvalidInput
                        | io::ErrorKind::InvalidData
                        | io::ErrorKind::UnexpectedEof
                )
            {
                return Err(error);
            }
        }
        _ => return Ok(None),
    }
    Ok(Some(bytes))
}
