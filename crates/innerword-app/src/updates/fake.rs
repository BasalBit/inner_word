//! The engine of the tests: it answers a look with what the test set, keeps the Mac's
//! settings in memory, and records the pages it was asked to open. No test reaches the
//! network or opens a browser.

use std::sync::{Arc, Mutex};

use gpui::App;
use innerword_update::{
    FetchError, Found, LookError, MachineSettings, MemorySettings, Outcome, Stored, Version,
};

use super::{EngineKind, Looker, Opener, UpdateEngine};

/// The levers of the fake.
pub struct FakeUpdates {
    answer: Mutex<Result<Outcome, LookError>>,
    looks: Mutex<usize>,
    opened: Arc<Mutex<Vec<String>>>,
    settings: Arc<MemorySettings>,
}

impl FakeUpdates {
    /// The next looks find this version.
    pub fn answer_newer(&self, version: &str, critical: bool) {
        let version = Version::parse(version).expect("a version");
        *self.answer.lock().expect("not poisoned") = Ok(Outcome::Newer(Found {
            shown: version.to_string(),
            version,
            critical,
            link: None,
        }));
    }

    /// The next looks find nothing newer.
    pub fn answer_newest(&self) {
        *self.answer.lock().expect("not poisoned") = Ok(Outcome::Newest);
    }

    /// The next looks fail with this reason.
    pub fn answer_failure(&self, reason: &str) {
        *self.answer.lock().expect("not poisoned") = Err(LookError::Fetch(FetchError::new(
            "https://innerword.io/updates/fake.xml",
            reason,
        )));
    }

    /// How many looks were made.
    pub fn looks(&self) -> usize {
        *self.looks.lock().expect("not poisoned")
    }

    /// Every page the engine was asked to open.
    pub fn opened(&self) -> Vec<String> {
        self.opened.lock().expect("not poisoned").clone()
    }

    /// What the "Mac" keeps now.
    pub fn stored(&self) -> Stored {
        self.settings.read()
    }
}

impl Looker for FakeUpdates {
    fn look(&self) -> Result<Outcome, LookError> {
        *self.looks.lock().expect("not poisoned") += 1;
        self.answer.lock().expect("not poisoned").clone()
    }
}

/// A launch on the fake engine with what the "Mac" kept before it (`stored`: the
/// launches counted, the answer, the last version that ran). Install it before the
/// workspace opens; a second call is the next launch, with the settings the first left.
pub fn use_fake(stored: Stored, cx: &mut App) -> Arc<FakeUpdates> {
    let fake = Arc::new(FakeUpdates {
        answer: Mutex::new(Ok(Outcome::Newest)),
        looks: Mutex::new(0),
        opened: Arc::new(Mutex::new(Vec::new())),
        settings: Arc::new(MemorySettings::new(stored)),
    });
    relaunch(&fake, cx);
    fake
}

/// The next launch on the same fake: the settings stay, the state of the launch starts
/// again.
pub fn relaunch(fake: &Arc<FakeUpdates>, cx: &mut App) {
    let looker: Arc<dyn Looker> = fake.clone();
    let settings: Arc<dyn MachineSettings> = fake.settings.clone();
    super::install(
        UpdateEngine::new(
            EngineKind::Fake,
            looker,
            settings,
            Opener::Record(fake.opened.clone()),
        ),
        cx,
    );
}

/// No engine: what a test that never installed one has, and what a test that did can
/// go back to.
pub fn remove(cx: &mut App) {
    if cx.has_global::<UpdateEngine>() {
        cx.remove_global::<UpdateEngine>();
    }
    crate::commands::set_category_hidden(crate::actions::CATEGORY_UPDATES, true, cx);
    crate::menus::set_updates_shown(false, cx);
}
