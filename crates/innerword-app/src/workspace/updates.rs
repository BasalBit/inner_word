//! Updates in the window (docs/auto-update-design.md, section 4): the question at the
//! second launch, the looks (once a day after a yes, and by hand), the note, the status
//! bar item and its menu, the commands' handlers, and what a scripted run asks.
//!
//! The engine and what this launch has to tell are `crate::updates`; this file only
//! shows and asks. Without an engine nothing here runs and nothing is drawn.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{
    AnyElement, App, AppContext, BorrowAppContext, ClickEvent, Context, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Stateful,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, div, prelude::FluentBuilder,
    px,
};
use innerword_ui::toast::ToastId;
use innerword_ui::{
    ActiveTheme, ConfirmDialog, ConfirmDialogEvent, ContextMenu, ContextMenuItem, DismissedByUser,
    Toast, Tooltip,
};
use innerword_update::{LookError, Outcome, schedule};

use super::Workspace;
use crate::updates::{
    self, CheckForUpdates, DOWNLOAD_PAGE, DownloadUpdate, Last, LastResult, UpdateEngine, WhatsNew,
};

/// How long the note of a version found stays.
const NOTE_DURATION: Duration = Duration::from_secs(20);

/// The debug selector of the status bar item, for tests.
pub const UPDATE_ITEM_SELECTOR: &str = "status-update";

/// What the window keeps about updates.
#[derive(Default)]
pub(crate) struct UpdatesState {
    /// The scheduled looks, while they are on.
    schedule: Option<Task<()>>,
    /// The question's dialog, while it is open: its id, and what its answer, a click outside
    /// and its going are heard by.
    question: Option<(gpui::EntityId, [Subscription; 3])>,
    /// The note of the version found, while it is up.
    note: Option<ToastId>,
    /// The engine's changes: the schedule follows, the status bar is drawn again.
    observing: Option<Subscription>,
}

impl Workspace {
    /// At the end of `Workspace::new`: what this launch has to tell, the question, the
    /// schedule.
    pub fn start_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if updates::engine(cx).is_none() {
            return;
        }
        self.updates.observing = Some(cx.observe_global::<UpdateEngine>(|this, cx| {
            this.sync_update_schedule(cx);
            cx.notify();
        }));
        let updated_from = cx.update_global(|engine: &mut UpdateEngine, _| {
            engine.launched();
            engine.take_updated_from()
        });
        if updated_from.is_some() {
            let version = updates::running_version();
            let page = updates::release_page(&version);
            self.show_toast(
                Toast::new(format!("Updated to Inner Word {version}."))
                    .on_action("What's New", move |_, cx| updates::open(&page, cx))
                    .duration(Duration::from_secs(12)),
                cx,
            );
        }
        if cx.update_global(|engine: &mut UpdateEngine, _| engine.take_question()) {
            // Once the window is up.
            cx.defer_in(window, |this, window, cx| {
                this.ask_about_updates(window, cx)
            });
        }
        self.sync_update_schedule(cx);
    }

    /// The question (4.1): `enter` or Check Automatically is yes; `escape`, Don't Check
    /// or a click outside is no. Both are kept. Over another dialog it is not asked, and
    /// one that went without an answer (a key of the window opened something else, the app
    /// was quit) has none: the next launch asks again.
    fn ask_about_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_layer.read(cx).has_modal() {
            return;
        }
        let dialog = cx.new(|cx| {
            ConfirmDialog::new(updates::QUESTION_TITLE, updates::QUESTION_TEXT, cx)
                .confirm_label(updates::QUESTION_YES)
                .cancel_label(updates::QUESTION_NO)
        });
        let answered = cx.subscribe(&dialog, |_, _, event: &ConfirmDialogEvent, cx| {
            let yes = *event == ConfirmDialogEvent::Confirmed;
            cx.update_global(|engine: &mut UpdateEngine, _| engine.set_automatic(yes));
        });
        // A click outside closes the dialog through the modal layer, without an event of
        // the dialog's.
        let id = dialog.entity_id();
        let dismissed = cx.subscribe(
            &self.modal_layer,
            move |_, _, event: &DismissedByUser, cx| {
                if event.0 == id {
                    cx.update_global(|engine: &mut UpdateEngine, _| engine.set_automatic(false));
                }
            },
        );
        let closed = cx.observe(&self.modal_layer, move |this, layer, cx| {
            let shown = layer
                .read(cx)
                .active::<ConfirmDialog>()
                .is_some_and(|active| active.entity_id() == id);
            let ours = this.updates.question.as_ref();
            if !shown && ours.is_some_and(|(question, _)| *question == id) {
                this.updates.question = None;
            }
        });
        self.updates.question = Some((id, [answered, dismissed, closed]));
        ConfirmDialog::show(dialog, &self.modal_layer, window, cx);
    }

    /// Whether the question is open.
    pub fn update_question_open(&self) -> bool {
        self.updates.question.is_some()
    }

    /// Scheduled looks while the answer is yes, none otherwise. The first look of a
    /// launch comes 30 to 300 s after it, then once a day.
    fn sync_update_schedule(&mut self, cx: &mut Context<Self>) {
        if !updates::engine(cx).is_some_and(|engine| engine.automatic()) {
            self.updates.schedule = None;
            return;
        }
        if self.updates.schedule.is_some() {
            return;
        }
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|since| u64::from(since.subsec_nanos()))
            .unwrap_or_default();
        let mut at_least = schedule::launch_delay(seed);
        self.updates.schedule = Some(cx.spawn(async move |this, cx| {
            // A look that failed counts for the day too: no look again within it.
            let mut last_try: Option<SystemTime> = None;
            loop {
                let wait = |at_least| {
                    let last_look = cx
                        .update(|cx| {
                            updates::engine(cx).and_then(|engine| engine.stored().last_look_time())
                        })
                        .ok()
                        .flatten();
                    schedule::wait_before_look(last_look, last_try, SystemTime::now(), at_least)
                };
                let mut left = wait(at_least);
                while !left.is_zero() {
                    let step = left.min(schedule::STEP);
                    cx.background_executor().timer(step).await;
                    left = schedule::still_to_wait(left, step, wait(Duration::ZERO));
                }
                at_least = schedule::LEAST_BETWEEN;
                last_try = Some(SystemTime::now());
                let Ok(look) = this.update(cx, |this, cx| this.look_for_updates(false, cx)) else {
                    return;
                };
                // Not awaited here: this task ends when the checks are switched off, and a
                // look dropped half way would be "under way" until the app is quit.
                if let Some(look) = look {
                    look.detach();
                }
            }
        }));
    }

    /// A look, on a background thread. By hand it says what it found whatever that is;
    /// scheduled it says only a version found. `None` while a look is under way, which then
    /// says what it found as one by hand does.
    pub(crate) fn look_for_updates(
        &mut self,
        by_hand: bool,
        cx: &mut Context<Self>,
    ) -> Option<Task<()>> {
        let engine = updates::engine(cx)?;
        if engine.looking {
            if by_hand {
                cx.update_global(|engine: &mut UpdateEngine, _| engine.asked_by_hand = true);
                self.show_toast(Toast::new("Inner Word is looking for a new version."), cx);
            }
            return None;
        }
        let looker = engine.looker();
        cx.update_global(|engine: &mut UpdateEngine, _| {
            engine.looking = true;
            engine.asked_by_hand = by_hand;
        });
        let answer = cx.background_executor().spawn(async move { looker.look() });
        Some(cx.spawn(async move |this, cx| {
            let result = answer.await;
            this.update(cx, |this, cx| this.took_a_look(result, cx))
                .ok();
        }))
    }

    fn took_a_look(&mut self, result: Result<Outcome, LookError>, cx: &mut Context<Self>) {
        let now = SystemTime::now();
        let by_hand = updates::engine(cx).is_some_and(|engine| engine.asked_by_hand);
        let last = match &result {
            Ok(Outcome::Newest) => LastResult::Newest,
            Ok(Outcome::Newer(found)) => LastResult::Found(found.version.clone()),
            Err(error) => LastResult::Failed(error.reason()),
        };
        let told = cx.update_global(|engine: &mut UpdateEngine, _| {
            engine.looking = false;
            engine.last = Some(Last {
                at: now,
                by_hand,
                result: last,
            });
            match &result {
                Ok(Outcome::Newest) => {
                    engine.found = None;
                    engine.looked(now);
                }
                Ok(Outcome::Newer(found)) => {
                    engine.found = Some(found.clone());
                    engine.looked(now);
                }
                Err(_) => {}
            }
            engine.told.clone()
        });
        match result {
            Ok(Outcome::Newest) => {
                self.dismiss_update_note(cx);
                if by_hand {
                    self.show_toast(Toast::new(updates::newest_sentence()), cx);
                }
            }
            Ok(Outcome::Newer(found)) => {
                // Once per version per launch, unless the writer asked.
                if by_hand || told.as_ref() != Some(&found.version) {
                    self.show_update_note(&found, cx);
                    cx.update_global(|engine: &mut UpdateEngine, _| {
                        engine.told = Some(found.version.clone());
                    });
                }
            }
            Err(error) => {
                let sentence = updates::failed_sentence(&error.reason());
                if by_hand {
                    self.toast_error(sentence, cx);
                } else {
                    eprintln!("updates: {sentence}");
                }
            }
        }
        cx.notify();
    }

    fn show_update_note(&mut self, found: &innerword_update::Found, cx: &mut Context<Self>) {
        self.dismiss_update_note(cx);
        let toast = Toast::new(updates::found_sentence(found))
            .on_action("Download…", |_, cx| updates::open(DOWNLOAD_PAGE, cx))
            .duration(NOTE_DURATION);
        let id = self
            .toast_layer
            .update(cx, |layer, cx| layer.push(toast, cx));
        self.updates.note = Some(id);
    }

    fn dismiss_update_note(&mut self, cx: &mut Context<Self>) {
        if let Some(note) = self.updates.note.take() {
            self.toast_layer
                .update(cx, |layer, cx| layer.dismiss(note, cx));
        }
    }

    /// The handlers of the three commands, on the workspace root: none without an
    /// engine (the menu bar's item is not there then either), and Download update only
    /// while a version has been found.
    pub(crate) fn updates_actions(
        &self,
        mut root: Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let Some(engine) = updates::engine(cx) else {
            return root;
        };
        let found = engine.found.is_some();
        root = root
            .on_action(cx.listener(|this, _: &CheckForUpdates, _, cx| {
                if let Some(look) = this.look_for_updates(true, cx) {
                    look.detach();
                }
            }))
            .on_action(cx.listener(|_, _: &WhatsNew, _, cx| {
                updates::open(&updates::release_page(&updates::running_version()), cx);
            }));
        if found {
            root = root.on_action(cx.listener(|_, _: &DownloadUpdate, _, cx| {
                updates::open(DOWNLOAD_PAGE, cx);
            }));
        }
        root
    }

    /// What the status bar's item says ("0.14.0 available"), while it is there.
    pub fn updates_item_label(&self, cx: &App) -> Option<String> {
        let found = updates::engine(cx)?.found.as_ref()?;
        Some(format!("{} available", found.shown))
    }

    /// "0.14.0 available" at the end of the status bar while a version has been found: a
    /// click opens the download page, a right-click its menu.
    pub(super) fn render_updates_item(
        &self,
        tips: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let label = self.updates_item_label(cx)?;
        let colors = cx.theme().colors;
        Some(
            div()
                .id(UPDATE_ITEM_SELECTOR)
                .debug_selector(|| UPDATE_ITEM_SELECTOR.into())
                .flex_none()
                .h(px(20.))
                .px(px(6.))
                .flex()
                .items_center()
                .rounded(innerword_ui::theme::RADIUS_SM)
                .whitespace_nowrap()
                .cursor_pointer()
                .text_color(colors.muted)
                .hover(|style| style.bg(colors.hover).text_color(colors.ink))
                .when(tips, |el| {
                    el.tooltip(Tooltip::text("Download the new version"))
                })
                .child(label)
                .on_click(|_: &ClickEvent, _, cx| updates::open(DOWNLOAD_PAGE, cx))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_updates_menu(event.position, window, cx);
                    }),
                )
                .into_any_element(),
        )
    }

    /// The menu of the status bar item: Download…, What's New (of the version found),
    /// Check for Updates.
    pub fn open_updates_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let Some(found) = updates::engine(cx).and_then(|engine| engine.found.clone()) else {
            return;
        };
        let notes = updates::release_page(&found.version);
        let items = vec![
            ContextMenuItem::action("Download…", DownloadUpdate),
            ContextMenuItem::new("What's New", move |_, cx| updates::open(&notes, cx)),
            ContextMenuItem::separator(),
            ContextMenuItem::action("Check for Updates", CheckForUpdates),
        ];
        ContextMenu::open(at, items, window, cx);
    }

    /// The state line's part: `engine=check asked=yes automatic=on last=never found=none`.
    pub fn describe_updates(&self, cx: &App) -> String {
        let Some(engine) = updates::engine(cx) else {
            return "engine=none".to_string();
        };
        let last = match &engine.last {
            None => match engine.stored().last_look {
                Some(_) => "earlier".to_string(),
                None => "never".to_string(),
            },
            Some(last) => match &last.result {
                LastResult::Newest => "newest".to_string(),
                LastResult::Found(version) => format!("found-{version}"),
                LastResult::Failed(_) => "failed".to_string(),
            },
        };
        format!(
            "engine={} asked={} automatic={} last={last} found={}",
            engine.kind.name(),
            if engine.answered() { "yes" } else { "no" },
            if engine.automatic() { "on" } else { "off" },
            engine
                .found
                .as_ref()
                .map(|found| found.shown.clone())
                .unwrap_or_else(|| "none".to_string()),
        )
    }
}

/// What the settings row "Check now" says: the version that runs, and the last look.
pub fn last_look_sentence(cx: &App) -> String {
    let running = updates::running_version();
    let Some(engine) = updates::engine(cx) else {
        return format!("You have Inner Word {running}.");
    };
    if engine.looking {
        return format!("You have Inner Word {running}. Looking for a new version…");
    }
    let at = |time: SystemTime| {
        let ms = time
            .duration_since(UNIX_EPOCH)
            .map(|since| since.as_millis() as i64)
            .unwrap_or_default();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|since| since.as_millis() as i64)
            .unwrap_or_default();
        crate::version_history::version_time_label(
            crate::version_history::LocalTime::from_unix_ms(ms),
            crate::version_history::LocalTime::from_unix_ms(now),
        )
    };
    let said = match &engine.last {
        Some(last) => match &last.result {
            LastResult::Newest => format!("Checked {}: it is the newest.", at(last.at)),
            LastResult::Found(_) => match &engine.found {
                Some(found) => format!(
                    "Checked {}: Inner Word {} is out.",
                    at(last.at),
                    found.shown
                ),
                None => format!("Checked {}.", at(last.at)),
            },
            LastResult::Failed(reason) => {
                format!("Could not check {}: {reason}.", at(last.at))
            }
        },
        None => match engine.stored().last_look_time() {
            Some(time) => format!("Last checked {}.", at(time)),
            None => "Not checked yet.".to_string(),
        },
    };
    format!("You have Inner Word {running}. {said}")
}
