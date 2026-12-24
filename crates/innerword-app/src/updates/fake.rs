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
    /// Run once inside the next look, before it answers.
    during: Mutex<Option<DuringLook>>,
    opened: Arc<Mutex<Vec<String>>>,
    settings: Arc<MemorySettings>,
}

type DuringLook = Box<dyn FnOnce() + Send>;

/// More looks than any test makes: a schedule that never waits ends the test here, not
/// never.
const TOO_MANY_LOOKS: usize = 200;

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

    /// Runs `act` in the middle of the next look: what happens while curl is out.
    pub fn during_next_look(&self, act: impl FnOnce() + Send + 'static) {
        *self.during.lock().expect("not poisoned") = Some(Box::new(act));
    }

    /// Every page the engine was asked to open.
    pub fn opened(&self) -> Vec<String> {
        self.opened.lock().expect("not poisoned").clone()
    }

    /// What the "Mac" keeps now.
    pub fn stored(&self) -> Stored {
        self.settings.read()
    }

    /// Another running copy of the app writes the "Mac's" settings.
    pub fn store_from_elsewhere(&self, stored: &Stored) {
        self.settings.write(stored);
    }
}

impl Looker for FakeUpdates {
    fn look(&self) -> Result<Outcome, LookError> {
        let looks = {
            let mut looks = self.looks.lock().expect("not poisoned");
            *looks += 1;
            *looks
        };
        assert!(looks < TOO_MANY_LOOKS, "looks that never wait");
        let act = self.during.lock().expect("not poisoned").take();
        if let Some(act) = act {
            act();
        }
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
        during: Mutex::new(None),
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
