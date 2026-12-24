//! Updates in the app (docs/auto-update-design.md, sections 3 and 4): which engine a run
//! has, what this launch has to tell, the state of the looks, the commands. The question,
//! the note, the status bar item and the rows of the settings are the workspace's
//! (`workspace/updates.rs`).
//!
//! **Which run has an engine** (3.3): a real launch of a bundled build whose
//! `Info.plist` names a feed (`SUFeedURL`) and a key (`SUPublicEDKey`) gets the Rust
//! check (`main`, [`use_this_build`]); a debug build given a local feed
//! (`INNER_WORD_UPDATE_FEED` and `INNER_WORD_UPDATE_KEY`) gets the Rust check against it
//! with its settings in memory, scripted or not ([`use_local_feed`]); a test gets the fake
//! where it installs it ([`fake::use_fake`]). Every other run has none, and then nothing
//! of updates is shown: no command, no settings rows, no menu bar item.
//!
//! **Nothing opens a browser but [`open`]**, which the fake records instead.

pub mod defaults;
pub mod fake;

use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use gpui::{App, Global, actions};
use innerword_update::{
    Curl, Found, LookError, MachineSettings, MemorySettings, Outcome, PublicKey, Request, Stored,
    System, Version,
};

actions!(
    updates,
    [
        /// Look for a new version now (a look by hand).
        CheckForUpdates,
        /// Open the download page of the version found.
        DownloadUpdate,
        /// Open the release page of the running version.
        WhatsNew,
    ]
);

/// The page every download goes to. It is fixed here and never taken from a feed (6.3),
/// so a feed can at most say that a version is out.
pub const DOWNLOAD_PAGE: &str = "https://github.com/BasalBit/inner_word/releases/latest";

/// The release page of a version (its notes), built from the version alone.
pub fn release_page(version: &Version) -> String {
    format!("https://github.com/BasalBit/inner_word/releases/tag/v{version}")
}

/// A debug build only: the address of a local feed (`file:` or `http://127.0.0.1`).
pub const FEED_ENV: &str = "INNER_WORD_UPDATE_FEED";
/// A debug build only: the public key the local feed is signed with, in base64.
pub const KEY_ENV: &str = "INNER_WORD_UPDATE_KEY";

/// The sentence of a build that something else updates (a package manager), given when
/// it is built. Settings > Updates shows it in place of its rows (4.4).
pub const EXPLANATION: Option<&str> = option_env!("INNER_WORD_UPDATE_EXPLANATION");

/// The version that runs.
pub fn running_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("the crate's version is dotted numbers")
}

/// What kind of engine a run has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    /// The Rust check: it tells, and its button opens the download page.
    Check,
    /// Tests: answers what the test set, records what it was asked to open.
    Fake,
}

impl EngineKind {
    pub fn name(self) -> &'static str {
        match self {
            EngineKind::Check => "check",
            EngineKind::Fake => "fake",
        }
    }
}

/// How a look is made: blocking, on a background thread.
pub trait Looker: Send + Sync {
    fn look(&self) -> Result<Outcome, LookError>;
}

struct CheckLooker {
    curl: Curl,
    feed: String,
    key: PublicKey,
    running: Version,
    system: System,
}

impl Looker for CheckLooker {
    fn look(&self) -> Result<Outcome, LookError> {
        innerword_update::look(
            &self.curl,
            &Request {
                feed: &self.feed,
                key: &self.key,
                running: &self.running,
                system: &self.system,
            },
        )
    }
}

/// What the last look found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LastResult {
    Newest,
    Found(Version),
    Failed(String),
}

/// The last look of this launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Last {
    pub at: SystemTime,
    pub by_hand: bool,
    pub result: LastResult,
}

/// Where the engine opens a page.
enum Opener {
    Browser,
    Record(Arc<Mutex<Vec<String>>>),
}

/// The app's updater: an app global, like the page engine and the print target.
pub struct UpdateEngine {
    pub kind: EngineKind,
    looker: Arc<dyn Looker>,
    settings: Arc<dyn MachineSettings>,
    opener: Opener,
    /// What the machine keeps, as last read or written.
    stored: Stored,
    /// The library of this launch is open: the launch was counted.
    launched: bool,
    /// The question is to be asked in this launch, and was not yet.
    question_pending: bool,
    /// This launch is the first of a newer version than the last that ran here.
    updated_from: Option<String>,
    /// A look is under way.
    pub looking: bool,
    /// The writer asked for it, at its start or while it was under way: it says what it
    /// found whatever that is.
    pub asked_by_hand: bool,
    /// The newer version found, while it is not installed.
    pub found: Option<Found>,
    /// The version the note was shown for in this launch.
    pub told: Option<Version>,
    pub last: Option<Last>,
}

impl Global for UpdateEngine {}

impl UpdateEngine {
    fn new(
        kind: EngineKind,
        looker: Arc<dyn Looker>,
        settings: Arc<dyn MachineSettings>,
        opener: Opener,
    ) -> UpdateEngine {
        UpdateEngine {
            kind,
            looker,
            stored: settings.read(),
            settings,
            opener,
            launched: false,
            question_pending: false,
            updated_from: None,
            looking: false,
            asked_by_hand: false,
            found: None,
            told: None,
            last: None,
        }
    }

    /// The library is open: this is a launch. It is counted until the question is answered,
    /// and the version that runs is kept, so that the next launch knows whether the app was
    /// updated. A run that opens no library (another copy has it, a library that cannot be
    /// read) shows neither the question nor "Updated to …", and must not use them up.
    pub fn launched(&mut self) {
        if std::mem::replace(&mut self.launched, true) {
            return;
        }
        let running = running_version();
        self.updated_from = self.change(|stored| {
            stored.count_launch();
            let last = stored.last_run_version.replace(running.to_string());
            last.filter(|last| Version::parse(last).is_some_and(|last| last < running))
        });
        self.question_pending = self.stored.question_due();
    }

    /// Changes one thing of what the machine keeps. It is read again first: two running
    /// copies of the app (each with a library of its own) share it, and the answer given in
    /// the other one must not be written over by what this one read when it started.
    fn change<T>(&mut self, change: impl FnOnce(&mut Stored) -> T) -> T {
        self.stored = self.settings.read();
        let result = change(&mut self.stored);
        self.settings.write(&self.stored);
        result
    }

    pub fn looker(&self) -> Arc<dyn Looker> {
        self.looker.clone()
    }

    pub fn stored(&self) -> &Stored {
        &self.stored
    }

    /// Whether this Mac has answered the question.
    pub fn answered(&self) -> bool {
        self.stored.automatic.is_some()
    }

    /// Whether scheduled looks are made.
    pub fn automatic(&self) -> bool {
        self.stored.looks_automatically()
    }

    /// The writer's answer, from the question or the settings.
    pub fn set_automatic(&mut self, on: bool) {
        self.question_pending = false;
        self.change(|stored| stored.automatic = Some(on));
    }

    /// A look that succeeded: kept, so that the schedule counts from it.
    pub fn looked(&mut self, at: SystemTime) {
        self.change(|stored| stored.set_last_look(at));
    }

    /// Takes the question of this launch, once.
    pub fn take_question(&mut self) -> bool {
        std::mem::take(&mut self.question_pending)
    }

    /// Takes the version this launch was updated from, once.
    pub fn take_updated_from(&mut self) -> Option<String> {
        self.updated_from.take()
    }
}

/// The engine of this run, when it has one.
pub fn engine(cx: &App) -> Option<&UpdateEngine> {
    cx.try_global::<UpdateEngine>()
}

/// Opens `url` in the browser, or, on the fake, records it. Nothing else of updates
/// opens a page.
pub fn open(url: &str, cx: &mut App) {
    match cx.try_global::<UpdateEngine>().map(|engine| &engine.opener) {
        Some(Opener::Record(opened)) => opened.lock().expect("not poisoned").push(url.to_string()),
        Some(Opener::Browser) => cx.open_url(url),
        None => {}
    }
}

/// This Mac, with its version of macOS.
fn this_system() -> System {
    System::this(
        defaults::system_version()
            .as_deref()
            .and_then(Version::parse),
    )
}

/// A real launch of a bundled build: the Rust check against the feed and with the key of
/// its `Info.plist`, its settings in the app's user defaults. Without them there is no
/// engine. Called by `main` for a launch that is not scripted.
pub fn use_this_build(cx: &mut App) {
    let feed = defaults::info_string("SUFeedURL");
    let key = defaults::info_string("SUPublicEDKey");
    let (Some(feed), Some(key)) = (feed, key) else {
        return;
    };
    let key = match PublicKey::from_base64(&key) {
        Ok(key) => key,
        Err(error) => {
            eprintln!("updates: SUPublicEDKey cannot be used: {}", error.reason());
            return;
        }
    };
    if !feed.starts_with("https://") {
        eprintln!("updates: SUFeedURL is not an https: address: {feed}");
        return;
    }
    install_check(
        feed,
        key,
        Curl::new(env!("CARGO_PKG_VERSION")),
        Arc::new(defaults::UserDefaults),
        cx,
    );
}

/// A debug build given a local feed: the Rust check against it, with its settings in
/// memory (nothing of the Mac's is read or written). A release build ignores the
/// variables. Returns whether an engine was installed.
pub fn use_local_feed(cx: &mut App) -> bool {
    if !cfg!(debug_assertions) {
        return false;
    }
    let Ok(feed) = std::env::var(FEED_ENV) else {
        return false;
    };
    let key = std::env::var(KEY_ENV)
        .ok()
        .and_then(|key| PublicKey::from_base64(&key).ok());
    let Some(key) = key else {
        eprintln!("updates: {FEED_ENV} is set, but {KEY_ENV} does not hold a public key in base64");
        return false;
    };
    install_check(
        feed,
        key,
        Curl::new(env!("CARGO_PKG_VERSION")).local_only(),
        Arc::new(MemorySettings::default()),
        cx,
    );
    true
}

fn install_check(
    feed: String,
    key: PublicKey,
    curl: Curl,
    settings: Arc<dyn MachineSettings>,
    cx: &mut App,
) {
    let looker = CheckLooker {
        curl,
        feed,
        key,
        running: running_version(),
        system: this_system(),
    };
    install(
        UpdateEngine::new(
            EngineKind::Check,
            Arc::new(looker),
            settings,
            Opener::Browser,
        ),
        cx,
    );
}

/// The run has an updater from here on: its commands are listed and the menu bar has
/// Check for Updates….
fn install(engine: UpdateEngine, cx: &mut App) {
    cx.set_global(engine);
    crate::commands::set_category_hidden(crate::actions::CATEGORY_UPDATES, false, cx);
    crate::menus::set_updates_shown(true, cx);
}

/// The words of the found version, for the note and the status bar.
pub fn found_sentence(found: &Found) -> String {
    if found.critical {
        format!(
            "Inner Word {} is out and fixes a security problem.",
            found.shown
        )
    } else {
        format!(
            "Inner Word {} is out. You have {}.",
            found.shown,
            env!("CARGO_PKG_VERSION")
        )
    }
}

/// The words of a look by hand that found nothing newer.
pub fn newest_sentence() -> String {
    format!(
        "Inner Word {} is the newest version.",
        env!("CARGO_PKG_VERSION")
    )
}

/// The words of a look that failed.
pub fn failed_sentence(reason: &str) -> String {
    format!("Could not look for a new version: {reason}.")
}

/// The words of the question (4.1).
pub const QUESTION_TITLE: &str = "Check for new versions automatically?";
pub const QUESTION_TEXT: &str = "Once a day Inner Word can ask innerword.io whether a newer \
     version is out. The request says which version and which download you have, and \
     nothing about you or your library. When one is out, Inner Word tells you, and opens \
     the download page when you say so.";
pub const QUESTION_YES: &str = "Check Automatically";
pub const QUESTION_NO: &str = "Don't Check";
