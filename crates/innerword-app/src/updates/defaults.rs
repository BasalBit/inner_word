//! The Mac's settings of updates, in the app's user defaults (docs/auto-update-design.md,
//! 4.8), and the two other things this run asks of the system: the bundle's
//! `Info.plist` and the version of macOS.
//!
//! The answer and the last look are kept under Sparkle's own names
//! (`SUEnableAutomaticChecks`, `SULastCheckTime`), so a Mac that moves from the Rust
//! check to Sparkle keeps them; the count of launches and the last version that ran are
//! the app's (`InnerWordUpdatesLaunches`, `InnerWordLastRunVersion`).
//!
//! Only a real launch of a bundled build writes here (`main`): tests and scripted runs
//! keep these settings in memory.

use innerword_update::{MachineSettings, Stored};

/// Sparkle's key for the answer: absent until the question was answered.
pub const AUTOMATIC_KEY: &str = "SUEnableAutomaticChecks";
/// Sparkle's key for the last look that succeeded (an `NSDate`).
pub const LAST_LOOK_KEY: &str = "SULastCheckTime";
/// The launches counted until the question is answered.
pub const LAUNCHES_KEY: &str = "InnerWordUpdatesLaunches";
/// The version that ran last on this Mac.
pub const LAST_RUN_VERSION_KEY: &str = "InnerWordLastRunVersion";

/// The app's user defaults.
pub struct UserDefaults;

impl MachineSettings for UserDefaults {
    fn read(&self) -> Stored {
        mac::read()
    }

    fn write(&self, stored: &Stored) {
        mac::write(stored)
    }
}

/// A string of the bundle's `Info.plist` (`SUFeedURL`), when the app runs from a bundle
/// that has it.
pub fn info_string(key: &str) -> Option<String> {
    mac::info_string(key)
}

/// The version of macOS ("15.2"), from `kern.osproductversion`.
pub fn system_version() -> Option<String> {
    mac::system_version()
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
mod mac {
    use std::ffi::{CStr, CString, c_char};

    use innerword_update::Stored;
    use objc::runtime::{BOOL, Class, NO, Object};
    use objc::{class, msg_send, sel, sel_impl};

    use super::{AUTOMATIC_KEY, LAST_LOOK_KEY, LAST_RUN_VERSION_KEY, LAUNCHES_KEY};

    /// An autoreleased `NSString`, or null.
    unsafe fn ns_string(text: &str) -> *mut Object {
        let Ok(text) = CString::new(text) else {
            return std::ptr::null_mut();
        };
        // SAFETY: `stringWithUTF8String:` copies the bytes; the caller's pool releases it.
        unsafe { msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()] }
    }

    /// The text of an object when it is an `NSString`.
    unsafe fn rust_string(object: *mut Object) -> Option<String> {
        if object.is_null() {
            return None;
        }
        // SAFETY: `isKindOfClass:` is answered by every object; `UTF8String` only by a
        // string, which was checked, and its bytes live as long as the string.
        unsafe {
            let is_string: BOOL = msg_send![object, isKindOfClass: class!(NSString)];
            if is_string == NO {
                return None;
            }
            let bytes: *const c_char = msg_send![object, UTF8String];
            if bytes.is_null() {
                return None;
            }
            Some(CStr::from_ptr(bytes).to_string_lossy().into_owned())
        }
    }

    unsafe fn defaults() -> *mut Object {
        // SAFETY: a shared object that outlives every call here.
        unsafe { msg_send![class!(NSUserDefaults), standardUserDefaults] }
    }

    pub(super) fn read() -> Stored {
        let mut stored = Stored::default();
        // SAFETY: Foundation calls on the main thread; every object read is checked for
        // its class before it is used as one.
        unsafe {
            let defaults = defaults();
            if defaults.is_null() {
                return stored;
            }
            let key = ns_string(AUTOMATIC_KEY);
            let object: *mut Object = msg_send![defaults, objectForKey: key];
            if !object.is_null() {
                let on: BOOL = msg_send![defaults, boolForKey: key];
                stored.automatic = Some(on != NO);
            }
            let launches: isize = msg_send![defaults, integerForKey: ns_string(LAUNCHES_KEY)];
            stored.launches = launches.clamp(0, u32::MAX as isize) as u32;
            let date: *mut Object = msg_send![defaults, objectForKey: ns_string(LAST_LOOK_KEY)];
            if !date.is_null() {
                let date_class: &Class = class!(NSDate);
                let is_date: BOOL = msg_send![date, isKindOfClass: date_class];
                if is_date != NO {
                    let seconds: f64 = msg_send![date, timeIntervalSince1970];
                    if seconds.is_finite() && seconds >= 0.0 {
                        stored.last_look = Some(seconds as u64);
                    }
                }
            }
            let version: *mut Object =
                msg_send![defaults, objectForKey: ns_string(LAST_RUN_VERSION_KEY)];
            stored.last_run_version = rust_string(version);
        }
        stored
    }

    pub(super) fn write(stored: &Stored) {
        // SAFETY: as in `read`; the objects made here are autoreleased.
        unsafe {
            let defaults = defaults();
            if defaults.is_null() {
                return;
            }
            let key = ns_string(AUTOMATIC_KEY);
            match stored.automatic {
                Some(on) => {
                    let value: BOOL = if on { objc::runtime::YES } else { NO };
                    let _: () = msg_send![defaults, setBool: value forKey: key];
                }
                None => {
                    let _: () = msg_send![defaults, removeObjectForKey: key];
                }
            }
            let launches = stored.launches as isize;
            let _: () = msg_send![defaults, setInteger: launches forKey: ns_string(LAUNCHES_KEY)];
            let key = ns_string(LAST_LOOK_KEY);
            match stored.last_look {
                Some(seconds) => {
                    let date: *mut Object =
                        msg_send![class!(NSDate), dateWithTimeIntervalSince1970: seconds as f64];
                    let _: () = msg_send![defaults, setObject: date forKey: key];
                }
                None => {
                    let _: () = msg_send![defaults, removeObjectForKey: key];
                }
            }
            let key = ns_string(LAST_RUN_VERSION_KEY);
            match &stored.last_run_version {
                Some(version) => {
                    let value = ns_string(version);
                    let _: () = msg_send![defaults, setObject: value forKey: key];
                }
                None => {
                    let _: () = msg_send![defaults, removeObjectForKey: key];
                }
            }
        }
    }

    pub(super) fn info_string(key: &str) -> Option<String> {
        // SAFETY: the main bundle is a shared object; the value is checked to be a
        // string before it is read as one.
        unsafe {
            let bundle: *mut Object = msg_send![class!(NSBundle), mainBundle];
            if bundle.is_null() {
                return None;
            }
            let value: *mut Object = msg_send![bundle, objectForInfoDictionaryKey: ns_string(key)];
            rust_string(value)
        }
    }

    pub(super) fn system_version() -> Option<String> {
        let name = c"kern.osproductversion";
        let mut buffer = [0u8; 64];
        let mut length = buffer.len();
        // SAFETY: the buffer and its length are ours; sysctl writes at most `length`.
        let result = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                buffer.as_mut_ptr().cast(),
                &mut length,
                std::ptr::null_mut(),
                0,
            )
        };
        if result != 0 || length == 0 {
            return None;
        }
        let text = CStr::from_bytes_until_nul(&buffer[..length.min(buffer.len())]).ok()?;
        Some(text.to_str().ok()?.trim().to_string())
    }
}

#[cfg(not(target_os = "macos"))]
mod mac {
    use innerword_update::Stored;

    pub(super) fn read() -> Stored {
        Stored::default()
    }

    pub(super) fn write(_stored: &Stored) {}

    pub(super) fn info_string(_key: &str) -> Option<String> {
        None
    }

    pub(super) fn system_version() -> Option<String> {
        None
    }
}
