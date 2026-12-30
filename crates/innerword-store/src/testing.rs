//! For tests only (the feature `testing`): a disk that fails.

use std::cell::Cell;
use std::ffi::{c_int, c_void};
use std::sync::Once;

use rusqlite::ffi;

/// A disk that is broken for a while: SQLite's next reads and writes go well, then so many fail (`EIO`), then
/// all go well again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fails {
    /// How many go well first.
    pub after: u64,
    /// How many fail then.
    pub many: u64,
}

thread_local! {
    static DISK: Cell<Option<Fails>> = const { Cell::new(None) };
}

/// What this thread reads and writes through SQLite, of whichever library, fails like this from now on, or not at
/// all. Answers what was left of what was said before.
pub fn disk_fails(fails: Option<Fails>) -> Option<Fails> {
    static CALLS: Once = Once::new();
    CALLS.call_once(|| {
        let calls: [(_, *const c_void); 2] = [
            (c"pread", reads as *const c_void),
            (c"pwrite", writes as *const c_void),
        ];
        // SAFETY: the default VFS of SQLite on a Mac lets its system calls be replaced; the two take the place of
        // calls of the same form.
        unsafe {
            let vfs = ffi::sqlite3_vfs_find(std::ptr::null());
            let sets = (*vfs).xSetSystemCall.expect("a VFS of Unix");
            for (name, call) in calls {
                let call = std::mem::transmute::<*const c_void, ffi::sqlite3_syscall_ptr>(call);
                assert_eq!(sets(vfs, name.as_ptr(), call), ffi::SQLITE_OK);
            }
        }
    });
    DISK.replace(fails)
}

fn is_broken() -> bool {
    let Some(mut fails) = DISK.get() else {
        return false;
    };
    let is_broken = fails.after == 0;
    match is_broken {
        false => fails.after -= 1,
        true => fails.many -= 1,
    }
    DISK.set((fails.many > 0).then_some(fails));
    if is_broken {
        // SAFETY: `errno` is this thread's own.
        unsafe { *libc::__error() = libc::EIO };
    }
    is_broken
}

/// A file is read without SQLite, on the same disk.
pub(crate) fn reads_a_file() -> std::io::Result<()> {
    match is_broken() {
        true => Err(std::io::Error::last_os_error()),
        false => Ok(()),
    }
}

extern "C" fn reads(file: c_int, to: *mut c_void, len: usize, at: i64) -> isize {
    match is_broken() {
        true => -1,
        // SAFETY: as SQLite asked for it.
        false => unsafe { libc::pread(file, to, len, at) },
    }
}

extern "C" fn writes(file: c_int, from: *const c_void, len: usize, at: i64) -> isize {
    match is_broken() {
        true => -1,
        // SAFETY: as SQLite asked for it.
        false => unsafe { libc::pwrite(file, from, len, at) },
    }
}
