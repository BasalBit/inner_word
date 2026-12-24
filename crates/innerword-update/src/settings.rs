//! What the machine keeps about updates (docs/auto-update-design.md, 4.8): the writer's
//! answer, the launches counted until the question, the last look that succeeded, and
//! the last version that ran. It belongs to the machine's user, never to a library: one
//! installed app opens any library.
//!
//! macOS keeps it in the app's user defaults, partly under Sparkle's own names, so that
//! the app implements [`MachineSettings`] there; Linux and Windows keep a JSON file in
//! the platform's folder of settings ([`FileSettings`]); tests keep it in memory.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

/// Everything kept, read and written whole.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    /// The writer's answer: look automatically or not. None until it was given.
    pub automatic: Option<bool>,
    /// Launches with an updater, counted until the question is answered.
    pub launches: u32,
    /// When the last look that succeeded was made, in seconds since 1970.
    pub last_look: Option<u64>,
    /// The version that ran last on this machine ("0.14.0").
    pub last_run_version: Option<String>,
}

impl Stored {
    /// Whether the question is to be asked at this launch: the second with an updater
    /// or a later one, while there is no answer.
    pub fn question_due(&self) -> bool {
        self.automatic.is_none() && self.launches >= 2
    }

    /// Whether scheduled looks are made.
    pub fn looks_automatically(&self) -> bool {
        self.automatic == Some(true)
    }

    /// The last look that succeeded, as a time. A number no clock can show (a damaged file
    /// or user default) is none.
    pub fn last_look_time(&self) -> Option<SystemTime> {
        self.last_look
            .and_then(|seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds)))
    }

    /// Keeps `time` as the last look that succeeded.
    pub fn set_last_look(&mut self, time: SystemTime) {
        self.last_look = time
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|since| since.as_secs());
    }

    /// Counts a launch, until the question is answered.
    pub fn count_launch(&mut self) {
        if self.automatic.is_none() {
            self.launches = self.launches.saturating_add(1);
        }
    }
}

/// Where the machine's settings are kept.
pub trait MachineSettings: Send + Sync {
    fn read(&self) -> Stored;
    fn write(&self, stored: &Stored);
}

/// Settings in memory: tests, and a scripted run, which writes nothing on the machine.
#[derive(Default)]
pub struct MemorySettings(Mutex<Stored>);

impl MemorySettings {
    pub fn new(stored: Stored) -> MemorySettings {
        MemorySettings(Mutex::new(stored))
    }
}

impl MachineSettings for MemorySettings {
    fn read(&self) -> Stored {
        self.0.lock().expect("not poisoned").clone()
    }

    fn write(&self, stored: &Stored) {
        *self.0.lock().expect("not poisoned") = stored.clone();
    }
}

/// Settings in a JSON file (Linux, Windows). A file that cannot be read is no
/// settings; names this version does not know are kept when it writes.
pub struct FileSettings {
    path: PathBuf,
}

const AUTOMATIC: &str = "automatic";
const LAUNCHES: &str = "launches";
const LAST_LOOK: &str = "last_look";
const LAST_RUN_VERSION: &str = "last_run_version";

impl FileSettings {
    pub fn at(path: PathBuf) -> FileSettings {
        FileSettings { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_map(&self) -> Map<String, Value> {
        fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| match value {
                Value::Object(map) => Some(map),
                _ => None,
            })
            .unwrap_or_default()
    }
}

impl MachineSettings for FileSettings {
    fn read(&self) -> Stored {
        let map = self.read_map();
        Stored {
            automatic: map.get(AUTOMATIC).and_then(Value::as_bool),
            launches: map
                .get(LAUNCHES)
                .and_then(Value::as_u64)
                .map(|n| n.min(u32::MAX as u64) as u32)
                .unwrap_or(0),
            last_look: map.get(LAST_LOOK).and_then(Value::as_u64),
            last_run_version: map
                .get(LAST_RUN_VERSION)
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }

    /// Writes the whole file again, through a file beside it and a rename, so that a
    /// file half written is never read. A failure is said on stderr: the settings of
    /// updates are not worth stopping anything for.
    fn write(&self, stored: &Stored) {
        let mut map = self.read_map();
        let mut put = |key: &str, value: Option<Value>| match value {
            Some(value) => {
                map.insert(key.to_string(), value);
            }
            None => {
                map.remove(key);
            }
        };
        put(AUTOMATIC, stored.automatic.map(Value::Bool));
        put(LAUNCHES, Some(Value::from(stored.launches)));
        put(LAST_LOOK, stored.last_look.map(Value::from));
        put(
            LAST_RUN_VERSION,
            stored.last_run_version.clone().map(Value::String),
        );
        let text = match serde_json::to_vec_pretty(&Value::Object(map)) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("updates: the settings could not be written: {error}");
                return;
            }
        };
        if let Err(error) = write_atomically(&self.path, &text) {
            eprintln!(
                "updates: the settings could not be written to {}: {error}",
                self.path.display()
            );
        }
    }
}

fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let beside = path.with_extension("json.new");
    {
        let mut file = fs::File::create(&beside)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&beside, path)
}
