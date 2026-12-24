//! Updates in the assembled app, on the fake engine (docs/auto-update-design.md, 11):
//! nothing of it without an engine, the question at the second launch and never again,
//! a look by hand and what it says, the scheduled looks after a yes, the note, the status
//! bar item and its menu with the pointer, the commands, Settings > Updates, the menu
//! bar, and the note after an update. No test reaches the network or opens a browser:
//! the fake records the pages it was asked to open.

use std::sync::Arc;
use std::time::Duration;

use gpui::{BorrowAppContext, Modifiers, MouseButton, TestAppContext, point, px};
use innerword_app::{
    commands, menus,
    settings_view::{SettingRow, SettingsView},
    updates::{
        self, CheckForUpdates, DOWNLOAD_PAGE, DownloadUpdate, WhatsNew,
        fake::{self, FakeUpdates},
    },
    workspace::UPDATE_ITEM_SELECTOR,
};
use innerword_ui::ContextMenu;
use innerword_update::{Stored, Version};

use super::*;

const RUNNING: &str = env!("CARGO_PKG_VERSION");

fn toasts(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |w, cx| {
        w.toast_layer()
            .read(cx)
            .toasts()
            .map(|toast| toast.message.to_string())
            .collect()
    })
}

/// Presses the button of the newest toast, as a click on it does.
fn press_newest_toast(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let layer = workspace.read_with(cx, |w, _| w.toast_layer().clone());
    cx.update(|window, cx| {
        layer.update(cx, |layer, cx| {
            let id = *layer.ids().last().expect("a toast");
            assert!(layer.run_action(id, window, cx), "the toast has a button");
        })
    });
    cx.run_until_parked();
}

fn state(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |w, cx| w.describe_updates(cx))
}

fn available(action: &dyn gpui::Action, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.is_action_available(action, cx))
}

fn listed(title: &str, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| {
        commands::all(cx)
            .iter()
            .any(|command| command.title.as_ref() == title)
    })
}

/// A launch on the fake engine, with what the "Mac" kept before it.
fn launch(
    stored: Stored,
    cx: &mut TestAppContext,
) -> (Arc<FakeUpdates>, Entity<Workspace>, &mut VisualTestContext) {
    init(cx);
    let fake = cx.update(|cx| fake::use_fake(stored, cx));
    let library = library(cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    vcx.run_until_parked();
    (fake, workspace, vcx)
}

/// A Mac that answered, and launched a few times since.
fn answered(automatic: bool) -> Stored {
    Stored {
        automatic: Some(automatic),
        launches: 4,
        last_look: None,
        last_run_version: Some(RUNNING.to_string()),
    }
}

fn settings_view(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Entity<SettingsView>> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.modal_layer().read(cx).active::<SettingsView>()
    })
}

#[gpui::test]
fn without_an_engine_there_is_nothing_of_updates(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    assert_eq!(state(&workspace, vcx), "engine=none");
    assert!(!listed("Check for updates", vcx));
    assert!(!listed("What's new in Inner Word", vcx));
    assert!(!available(&CheckForUpdates, vcx));
    assert!(!available(&WhatsNew, vcx));
    vcx.update(|_, cx| {
        assert!(!menus::updates_shown(cx));
        let all = menus::installed_menus(cx);
        assert!(
            !menus::menu_actions(&all[..1])
                .iter()
                .any(|(name, _)| name == "Check for Updates…"),
            "no menu bar item without an updater"
        );
    });
    assert!(vcx.debug_bounds(UPDATE_ITEM_SELECTOR).is_none());
    vcx.simulate_keystrokes("cmd-,");
    let view = settings_view(&workspace, vcx).expect("the settings are open");
    let rows = view.read_with(vcx, |view, cx| view.rows(cx));
    assert!(!rows.contains(&SettingRow::UpdatesAutomatic));
    assert!(!rows.contains(&SettingRow::UpdatesCheckNow));
}

#[gpui::test]
fn the_first_launch_asks_nothing(cx: &mut TestAppContext) {
    let (fake, workspace, vcx) = launch(Stored::default(), cx);
    assert!(!workspace.read_with(vcx, |w, _| w.update_question_open()));
    assert!(!workspace.read_with(vcx, |w, cx| w.modal_layer().read(cx).has_modal()));
    assert_eq!(fake.stored().launches, 1);
    assert_eq!(fake.stored().automatic, None);
    assert_eq!(
        state(&workspace, vcx),
        "engine=fake asked=no automatic=off last=never found=none"
    );
    // Nothing is looked for without an answer.
    vcx.executor()
        .advance_clock(Duration::from_secs(48 * 60 * 60));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 0);
}

#[gpui::test]
fn the_second_launch_asks_and_enter_is_yes_for_good(cx: &mut TestAppContext) {
    let second = Stored {
        launches: 1,
        ..Stored::default()
    };
    let (fake, workspace, vcx) = launch(second, cx);
    assert!(workspace.read_with(vcx, |w, _| w.update_question_open()));
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert!(!workspace.read_with(vcx, |w, _| w.update_question_open()));
    assert!(!workspace.read_with(vcx, |w, cx| w.modal_layer().read(cx).has_modal()));
    assert_eq!(fake.stored().automatic, Some(true));
    assert!(state(&workspace, vcx).contains("asked=yes automatic=on"));

    // A yes looks within five minutes of the launch.
    vcx.executor().advance_clock(Duration::from_secs(301));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 1);

    // The next launch does not ask again.
    vcx.update(|_, cx| fake::relaunch(&fake, cx));
    assert!(!fake.stored().question_due());
    assert!(vcx.update(|_, cx| !updates::engine(cx).unwrap().stored().question_due()));
}

#[gpui::test]
fn escape_is_no_and_so_is_a_click_outside(cx: &mut TestAppContext) {
    let second = Stored {
        launches: 1,
        ..Stored::default()
    };
    let (fake, workspace, vcx) = launch(second.clone(), cx);
    assert!(workspace.read_with(vcx, |w, _| w.update_question_open()));
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert_eq!(fake.stored().automatic, Some(false));
    assert!(!workspace.read_with(vcx, |w, _| w.update_question_open()));
    vcx.executor()
        .advance_clock(Duration::from_secs(48 * 60 * 60));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 0, "no looks after a no");

    // The pointer: a click on the backdrop, outside the dialog.
    let fake = vcx.update(|_, cx| fake::use_fake(second, cx));
    workspace.update_in(vcx, |workspace, window, cx| {
        workspace.start_updates(window, cx)
    });
    vcx.run_until_parked();
    assert!(workspace.read_with(vcx, |w, _| w.update_question_open()));
    let corner = point(px(4.), px(4.));
    vcx.simulate_mouse_down(corner, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(corner, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert!(!workspace.read_with(vcx, |w, _| w.update_question_open()));
    assert_eq!(fake.stored().automatic, Some(false));
}

#[gpui::test]
fn a_question_gone_without_an_answer_is_no_answer(cx: &mut TestAppContext) {
    let second = Stored {
        launches: 1,
        ..Stored::default()
    };
    let (_, workspace, vcx) = launch(answered(false), cx);
    // Keys of the window take the dialog away: the palette's, the list of documents, a new
    // document, the settings, the text. None of them says yes or no.
    for keys in ["cmd-shift-p", "cmd-p", "cmd-n", "cmd-,", "cmd-1"] {
        let fake = vcx.update(|_, cx| fake::use_fake(second.clone(), cx));
        workspace.update_in(vcx, |workspace, window, cx| {
            workspace.start_updates(window, cx)
        });
        vcx.run_until_parked();
        assert!(
            workspace.read_with(vcx, |w, _| w.update_question_open()),
            "{keys}"
        );
        vcx.simulate_keystrokes(keys);
        vcx.run_until_parked();
        assert!(
            !workspace.read_with(vcx, |w, _| w.update_question_open()),
            "{keys} leaves the question"
        );
        assert_eq!(fake.stored().automatic, None, "{keys}");
        while workspace.read_with(vcx, |w, cx| w.modal_layer().read(cx).has_modal()) {
            vcx.simulate_keystrokes("escape");
            vcx.run_until_parked();
        }
        assert_eq!(
            fake.stored().automatic,
            None,
            "{keys}: escape closed another dialog"
        );

        // The next launch asks again.
        vcx.update(|_, cx| fake::relaunch(&fake, cx));
        workspace.update_in(vcx, |workspace, window, cx| {
            workspace.start_updates(window, cx)
        });
        vcx.run_until_parked();
        assert!(
            workspace.read_with(vcx, |w, _| w.update_question_open()),
            "{keys}"
        );
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        assert_eq!(fake.stored().automatic, Some(false), "{keys}");
    }
}

#[gpui::test]
fn the_question_waits_behind_another_dialog(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    vcx.simulate_keystrokes("cmd-,");
    assert!(settings_view(&workspace, vcx).is_some());
    let fake = vcx.update(|_, cx| {
        fake::use_fake(
            Stored {
                launches: 1,
                ..Stored::default()
            },
            cx,
        )
    });
    workspace.update_in(vcx, |workspace, window, cx| {
        workspace.start_updates(window, cx)
    });
    vcx.run_until_parked();
    assert!(!workspace.read_with(vcx, |w, _| w.update_question_open()));
    assert!(
        settings_view(&workspace, vcx).is_some(),
        "the settings stay"
    );
    assert_eq!(fake.stored().automatic, None, "asked at the next launch");
    assert!(fake.stored().question_due());
}

#[gpui::test]
fn a_look_by_hand_says_what_it_found(cx: &mut TestAppContext) {
    let (fake, workspace, vcx) = launch(answered(false), cx);
    assert!(listed("Check for updates", vcx));
    assert!(listed("What's new in Inner Word", vcx));
    assert!(available(&CheckForUpdates, vcx));
    assert!(!available(&DownloadUpdate, vcx), "nothing found yet");

    // Nothing newer.
    vcx.dispatch_action(CheckForUpdates);
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 1);
    assert!(
        toasts(&workspace, vcx).contains(&format!("Inner Word {RUNNING} is the newest version.")),
        "{:?}",
        toasts(&workspace, vcx)
    );
    assert!(state(&workspace, vcx).ends_with("last=newest found=none"));
    assert!(
        fake.stored().last_look.is_some(),
        "a look that succeeded is kept"
    );
    assert!(vcx.debug_bounds(UPDATE_ITEM_SELECTOR).is_none());

    // A newer version: the note, with Download….
    fake.answer_newer("99.0.0", false);
    vcx.dispatch_action(CheckForUpdates);
    vcx.run_until_parked();
    let note = format!("Inner Word 99.0.0 is out. You have {RUNNING}.");
    assert!(
        toasts(&workspace, vcx).contains(&note),
        "{:?}",
        toasts(&workspace, vcx)
    );
    assert!(state(&workspace, vcx).ends_with("last=found-99.0.0 found=99.0.0"));
    press_newest_toast(&workspace, vcx);
    assert_eq!(fake.opened(), [DOWNLOAD_PAGE]);
    assert!(available(&DownloadUpdate, vcx));

    // A look that fails says why, and the version found stays.
    fake.answer_failure("no network: the address could not be resolved");
    vcx.dispatch_action(CheckForUpdates);
    vcx.run_until_parked();
    assert!(
        toasts(&workspace, vcx).contains(
            &"Could not look for a new version: no network: the address could not be resolved."
                .to_string()
        ),
        "{:?}",
        toasts(&workspace, vcx)
    );
    assert!(state(&workspace, vcx).ends_with("last=failed found=99.0.0"));

    // The commands.
    vcx.dispatch_action(DownloadUpdate);
    vcx.run_until_parked();
    vcx.dispatch_action(WhatsNew);
    vcx.run_until_parked();
    let notes = updates::release_page(&Version::parse(RUNNING).unwrap());
    assert_eq!(
        fake.opened(),
        [DOWNLOAD_PAGE, DOWNLOAD_PAGE, notes.as_str()]
    );
}

#[gpui::test]
fn the_status_bar_item_takes_a_click_and_a_right_click(cx: &mut TestAppContext) {
    let (fake, workspace, vcx) = launch(answered(false), cx);
    fake.answer_newer("99.0.0", false);
    vcx.dispatch_action(CheckForUpdates);
    vcx.run_until_parked();
    assert_eq!(
        workspace
            .read_with(vcx, |w, cx| w.updates_item_label(cx))
            .as_deref(),
        Some("99.0.0 available")
    );
    let item = vcx
        .debug_bounds(UPDATE_ITEM_SELECTOR)
        .expect("the status bar shows the version found");
    vcx.simulate_click(item.center(), Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(fake.opened(), [DOWNLOAD_PAGE]);

    vcx.simulate_mouse_down(item.center(), MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(item.center(), MouseButton::Right, Modifiers::default());
    vcx.run_until_parked();
    let labels = vcx
        .update(|window, cx| ContextMenu::current(window, cx).map(|menu| menu.read(cx).labels()))
        .expect("a menu");
    assert_eq!(
        labels,
        ["Download…", "What's New", "-", "Check for Updates"]
    );
    let at = vcx.update(|window, cx| {
        let menu = ContextMenu::current(window, cx).expect("a menu is open");
        menu.read(cx).item_bounds(1).expect("drawn").center()
    });
    vcx.simulate_click(at, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        fake.opened(),
        [
            DOWNLOAD_PAGE.to_string(),
            updates::release_page(&Version::parse("99.0.0").unwrap())
        ]
    );

    // Nothing newer any more (it was taken back): the item goes.
    fake.answer_newest();
    vcx.dispatch_action(CheckForUpdates);
    vcx.run_until_parked();
    assert!(
        state(&workspace, vcx).ends_with("last=newest found=none"),
        "{}",
        state(&workspace, vcx)
    );
    // (`debug_bounds` keeps an element that was drawn once: docs/gpui-notes.md.)
    assert_eq!(
        workspace.read_with(vcx, |w, cx| w.updates_item_label(cx)),
        None
    );
    assert!(!available(&DownloadUpdate, vcx));
}

#[gpui::test]
fn scheduled_looks_come_after_a_yes_and_tell_once(cx: &mut TestAppContext) {
    let (fake, workspace, vcx) = launch(answered(true), cx);
    fake.answer_newer("99.0.0", true);
    assert_eq!(fake.looks(), 0, "not in the first seconds of a launch");
    vcx.executor().advance_clock(Duration::from_secs(29));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 0);
    // The first look comes 30 to 300 s after the launch (at random): a second at a time,
    // so that the note is seen before it goes.
    let mut waited = 29;
    while fake.looks() == 0 {
        assert!(waited < 300, "no look within 300 s of the launch");
        vcx.executor().advance_clock(Duration::from_secs(1));
        vcx.run_until_parked();
        waited += 1;
    }
    assert_eq!(fake.looks(), 1);
    let critical = "Inner Word 99.0.0 is out and fixes a security problem.".to_string();
    assert!(
        toasts(&workspace, vcx).contains(&critical),
        "{:?}",
        toasts(&workspace, vcx)
    );

    // A day later: another look, and no second note for the same version.
    vcx.executor()
        .advance_clock(Duration::from_secs(24 * 60 * 60 + 5));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 2);
    assert!(!toasts(&workspace, vcx).contains(&critical));

    // A scheduled look that fails says nothing.
    fake.answer_failure("no network");
    vcx.executor()
        .advance_clock(Duration::from_secs(24 * 60 * 60 + 5));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 3);
    assert!(
        !toasts(&workspace, vcx)
            .iter()
            .any(|toast| toast.starts_with("Could not look")),
        "{:?}",
        toasts(&workspace, vcx)
    );

    // Switched off in the settings: no more looks.
    workspace.update(vcx, |_, cx| {
        cx.update_global(|engine: &mut updates::UpdateEngine, _| engine.set_automatic(false))
    });
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(Duration::from_secs(3 * 24 * 60 * 60));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 3);
}

/// Now, `days` later or earlier, as the settings keep a time.
fn in_days(days: i64) -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_secs() as i64;
    (now + days * 24 * 60 * 60) as u64
}

#[gpui::test]
fn a_look_kept_from_a_wrong_clock_makes_no_looks_without_end(cx: &mut TestAppContext) {
    // The last look was made while the clock was a month ahead; it is right again, and
    // there is no network.
    let ahead = Stored {
        last_look: Some(in_days(30)),
        ..answered(true)
    };
    let (fake, _workspace, vcx) = launch(ahead, cx);
    fake.answer_failure("no network");
    vcx.executor().advance_clock(Duration::from_secs(301));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 1, "one look after the launch");
    vcx.executor()
        .advance_clock(Duration::from_secs(23 * 60 * 60));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 1, "none within the day");
    vcx.executor()
        .advance_clock(Duration::from_secs(2 * 60 * 60));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 2);
}

thread_local! {
    /// The app and its window, for what a test does in the middle of a look: the fake calls
    /// from inside the look, on the test's own thread.
    static DURING: std::cell::RefCell<Option<(TestAppContext, gpui::AnyWindowHandle)>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `act` in the window in the middle of the next look.
fn during_next_look(
    fake: &FakeUpdates,
    cx: &mut VisualTestContext,
    act: fn(&mut gpui::Window, &mut gpui::App),
) {
    let window = cx.update(|window, _| window.window_handle());
    DURING.with(|during| *during.borrow_mut() = Some((cx.cx.clone(), window)));
    fake.during_next_look(move || {
        let (mut cx, window) = DURING.with(|during| during.take()).expect("put there");
        cx.update_window(window, |_, window, cx| act(window, cx))
            .expect("the window is open");
    });
}

#[gpui::test]
fn a_look_under_way_ends_though_the_switch_goes_off_meanwhile(cx: &mut TestAppContext) {
    let (fake, workspace, vcx) = launch(answered(true), cx);
    during_next_look(&fake, vcx, |_, cx| {
        assert!(updates::engine(cx).unwrap().looking);
        cx.update_global(|engine: &mut updates::UpdateEngine, _| engine.set_automatic(false));
    });
    vcx.executor().advance_clock(Duration::from_secs(301));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 1);
    assert_eq!(fake.stored().automatic, Some(false));
    // The look is over, and one by hand is made.
    assert!(vcx.update(|_, cx| !updates::engine(cx).unwrap().looking));
    fake.answer_newer("99.0.0", false);
    vcx.dispatch_action(CheckForUpdates);
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 2);
    assert!(state(&workspace, vcx).ends_with("last=found-99.0.0 found=99.0.0"));
}

#[gpui::test]
fn a_look_by_hand_during_a_scheduled_one_gets_its_answer(cx: &mut TestAppContext) {
    let (fake, workspace, vcx) = launch(answered(true), cx);
    during_next_look(&fake, vcx, |window, cx| {
        window.dispatch_action(Box::new(CheckForUpdates), cx)
    });
    // A second at a time, so that the note is seen before it goes.
    let mut waited = 0;
    while fake.looks() == 0 {
        assert!(waited < 300, "no look within 300 s of the launch");
        vcx.executor().advance_clock(Duration::from_secs(1));
        vcx.run_until_parked();
        waited += 1;
    }
    assert_eq!(fake.looks(), 1, "one look for both");
    let newest = format!("Inner Word {RUNNING} is the newest version.");
    assert!(
        toasts(&workspace, vcx).contains(&newest),
        "{:?}",
        toasts(&workspace, vcx)
    );
}

#[gpui::test]
fn what_another_running_copy_answered_is_not_written_over(cx: &mut TestAppContext) {
    let (fake, workspace, vcx) = launch(answered(true), cx);
    // A second copy, with another library: its writer switched the checks off.
    fake.store_from_elsewhere(&answered(false));
    vcx.dispatch_action(CheckForUpdates);
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 1);
    assert_eq!(fake.stored().automatic, Some(false), "the answer stays");
    assert!(fake.stored().last_look.is_some(), "and the look is kept");
    assert!(state(&workspace, vcx).contains("automatic=off"));
    vcx.executor()
        .advance_clock(Duration::from_secs(48 * 60 * 60));
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 1, "no scheduled look after its no");
}

#[gpui::test]
fn a_run_that_opens_no_library_is_no_launch(cx: &mut TestAppContext) {
    init(cx);
    let before = Stored {
        launches: 1,
        last_run_version: Some("0.1.0".to_string()),
        ..Stored::default()
    };
    // The window that says another copy has the library: the engine is there, no workspace.
    let fake = cx.update(|cx| fake::use_fake(before.clone(), cx));
    cx.run_until_parked();
    assert_eq!(fake.stored(), before);
    // The next one opens the library: it says that the app was updated, and asks.
    cx.update(|cx| fake::relaunch(&fake, cx));
    let library = library(cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    vcx.run_until_parked();
    assert_eq!(fake.stored().launches, 2);
    assert_eq!(fake.stored().last_run_version.as_deref(), Some(RUNNING));
    assert!(toasts(&workspace, vcx).contains(&format!("Updated to Inner Word {RUNNING}.")));
    assert!(workspace.read_with(vcx, |w, _| w.update_question_open()));
}

#[gpui::test]
fn settings_have_a_section_of_updates(cx: &mut TestAppContext) {
    let (fake, workspace, vcx) = launch(answered(false), cx);
    vcx.simulate_keystrokes("cmd-,");
    let view = settings_view(&workspace, vcx).expect("the settings are open");
    let rows = view.read_with(vcx, |view, cx| view.rows(cx));
    let mut expected = SettingRow::APP.to_vec();
    expected.extend(SettingRow::UPDATES);
    assert_eq!(rows, expected);
    let says = view.read_with(vcx, |view, cx| {
        view.description(SettingRow::UpdatesCheckNow, false, cx)
    });
    assert_eq!(
        says.as_ref(),
        format!("You have Inner Word {RUNNING}. Not checked yet.")
    );

    // The switch is the answer.
    view.update(vcx, |view, cx| {
        view.activate(SettingRow::UpdatesAutomatic, cx)
    });
    vcx.run_until_parked();
    assert_eq!(fake.stored().automatic, Some(true));
    view.update(vcx, |view, cx| {
        view.choose(SettingRow::UpdatesAutomatic, 0, cx)
    });
    vcx.run_until_parked();
    assert_eq!(fake.stored().automatic, Some(false));

    // Check Now looks, and the row says what it found.
    view.update(vcx, |view, cx| {
        view.activate(SettingRow::UpdatesCheckNow, cx)
    });
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 1);
    assert!(
        settings_view(&workspace, vcx).is_some(),
        "the settings stay open"
    );
    let says = view.read_with(vcx, |view, cx| {
        view.description(SettingRow::UpdatesCheckNow, false, cx)
    });
    assert!(
        says.starts_with(&format!("You have Inner Word {RUNNING}. Checked Today ")),
        "{says}"
    );
    assert!(says.ends_with(": it is the newest."), "{says}");
}

#[gpui::test]
fn the_menu_bar_has_check_for_updates_after_about(cx: &mut TestAppContext) {
    let (fake, _workspace, vcx) = launch(answered(false), cx);
    vcx.update(|_, cx| {
        assert!(menus::updates_shown(cx));
        let all = menus::installed_menus(cx);
        let names: Vec<String> = menus::menu_actions(&all[..1])
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let about = names
            .iter()
            .position(|name| name == "About Inner Word")
            .unwrap();
        assert_eq!(names[about + 1], "Check for Updates…");
        // Every item of the menu bar is a command of the palette.
        assert!(
            commands::all(cx)
                .iter()
                .any(|command| command.title.as_ref() == "Check for updates")
        );
    });
    // It runs the command.
    vcx.dispatch_action(CheckForUpdates);
    vcx.run_until_parked();
    assert_eq!(fake.looks(), 1);

    // An engine taken away takes the item and the commands with it.
    vcx.update(|_, cx| fake::remove(cx));
    vcx.run_until_parked();
    vcx.update(|_, cx| assert!(!menus::updates_shown(cx)));
    assert!(!listed("Check for updates", vcx));
}

#[gpui::test]
fn the_first_launch_of_a_newer_version_says_so_once(cx: &mut TestAppContext) {
    let (fake, workspace, vcx) = launch(
        Stored {
            last_run_version: Some("0.1.0".to_string()),
            ..answered(false)
        },
        cx,
    );
    let updated = format!("Updated to Inner Word {RUNNING}.");
    assert!(
        toasts(&workspace, vcx).contains(&updated),
        "{:?}",
        toasts(&workspace, vcx)
    );
    press_newest_toast(&workspace, vcx);
    let notes = updates::release_page(&Version::parse(RUNNING).unwrap());
    assert_eq!(fake.opened(), [notes]);
    assert_eq!(fake.stored().last_run_version.as_deref(), Some(RUNNING));

    // The same version again says nothing; neither does an older one that ran last
    // (going back is allowed and not an update).
    for last in [RUNNING, "999.0.0"] {
        let fake = vcx.update(|_, cx| {
            fake::use_fake(
                Stored {
                    last_run_version: Some(last.to_string()),
                    ..answered(false)
                },
                cx,
            )
        });
        vcx.update(|_, cx| {
            cx.update_global(|engine: &mut updates::UpdateEngine, _| {
                engine.launched();
                assert!(engine.take_updated_from().is_none(), "{last}");
            })
        });
        assert_eq!(fake.stored().last_run_version.as_deref(), Some(RUNNING));
    }
}
