//! Document sessions: first run, autosave, reload, switching, titles,
//! trash, failed saves, lenient loading.

use gpui::{AppContext as _, TestAppContext};
use innerword_app::{
    SaveState, Workspace,
    actions::{ImportPage, UseTitleFromText},
    pages::{self, FakePages},
    settings::keys,
    workspace::{ANSWERS_AFTER, AUTOSAVE_DELAY, LEAVES_ANYWAY, MAX_AUTOSAVE_WAIT, RETRY_DELAY},
};
use innerword_core::{Document, EditorState, Movement, Position};
use innerword_library::{DocumentContent, Library, LibraryItem};

use super::*;

#[gpui::test]
fn first_run_creates_the_welcome_document_once(cx: &mut TestAppContext) {
    init(cx);
    let library = cx.new(|_| Library::in_memory().unwrap());
    let (workspace, vcx) = open_workspace(&library, cx);
    let title = workspace.read_with(vcx, |workspace, _| {
        workspace.document_title().map(str::to_string)
    });
    assert_eq!(title.as_deref(), Some("Welcome to Inner Word"));
    assert!(editor_text(&workspace, vcx).contains("command palette"));
    assert!(editor_focused(&workspace, vcx));
    let count = |cx: &mut TestAppContext| {
        library.read_with(cx, |library, _| library.all_documents().unwrap().len())
    };
    assert_eq!(count(cx), 1);

    // The user throws it away; the next launch does not bring it back.
    let id = library.read_with(cx, |library, _| library.all_documents().unwrap()[0].meta.id);
    library.update(cx, |library, cx| library.trash_document(id, cx).unwrap());
    cx.run_until_parked();
    let (second, vcx) = open_workspace(&library, cx);
    assert_eq!(second.read_with(vcx, |w, _| w.open_document_id()), None);
    assert_eq!(count(cx), 0);
}

#[gpui::test]
fn autosave_is_debounced_and_the_session_is_restored(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let id = add_document(&library, None, &simple_document("Notes", "First."), cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    assert_eq!(
        workspace.read_with(vcx, |w, _| w.open_document_id()),
        Some(id)
    );
    assert_eq!(
        workspace.read_with(vcx, |w, _| w.save_state()),
        Some(SaveState::Saved)
    );

    // Real typing: through the key path and the platform input handler.
    let editor = workspace.read_with(vcx, |w, _| w.editor().clone());
    editor.update(vcx, |editor, cx| {
        editor.edit(|state| state.move_caret(Movement::DocEnd, false), cx);
    });
    vcx.simulate_input(" Second.");
    assert_eq!(editor_text(&workspace, vcx), "Notes\nFirst. Second.");
    assert_eq!(
        workspace.read_with(vcx, |w, _| w.save_state()),
        Some(SaveState::Edited)
    );
    // Not yet in the library: the timer has not fired.
    assert_eq!(stored_text(&library, id, vcx), "Notes\nFirst.");

    vcx.executor().advance_clock(AUTOSAVE_DELAY / 2);
    vcx.run_until_parked();
    assert_eq!(stored_text(&library, id, vcx), "Notes\nFirst.");
    vcx.executor().advance_clock(AUTOSAVE_DELAY);
    vcx.run_until_parked();
    assert_eq!(stored_text(&library, id, vcx), "Notes\nFirst. Second.");
    assert_eq!(
        workspace.read_with(vcx, |w, _| w.save_state()),
        Some(SaveState::Saved)
    );
    // The derived fields went with it.
    let meta = library.read_with(vcx, |library, _| library.document_meta(id).unwrap());
    assert_eq!(meta.title, "Notes");
    assert_eq!(meta.word_count, 3);
    // And the first save took a version snapshot.
    assert_eq!(
        library.read_with(vcx, |library, _| library.snapshots(id).unwrap().len()),
        1
    );
    let caret = editor.read_with(vcx, |editor, _| editor.selection().head);
    // Moving the caret alone (no edit) is remembered at the next flush too.
    editor.update(vcx, |editor, cx| {
        editor.edit(|state| state.set_caret(Position::new(1, 3)), cx);
    });
    workspace.update(vcx, |workspace, cx| workspace.flush(cx));
    let stored_view = library.read_with(vcx, |library, _| library.view_state(id).unwrap());
    let stored_view: innerword_editor::ViewState =
        serde_json::from_str(&stored_view.expect("a view state was stored")).unwrap();
    assert_eq!(stored_view.selection().head, Position::new(1, 3));
    editor.update(vcx, |editor, cx| {
        editor.edit(|state| state.set_caret(caret), cx);
    });

    // "Quit and relaunch": a second workspace over the same library opens
    // the same document with the caret where it was.
    workspace.update(vcx, |workspace, cx| workspace.flush(cx));
    let (second, vcx) = open_workspace(&library, cx);
    assert_eq!(second.read_with(vcx, |w, _| w.open_document_id()), Some(id));
    assert_eq!(editor_text(&second, vcx), "Notes\nFirst. Second.");
    let restored = second.read_with(vcx, |w, cx| w.editor().read(cx).selection().head);
    assert_eq!(restored, caret);
    assert_eq!(restored, Position::new(1, "First. Second.".len()));
}

#[gpui::test]
fn switching_documents_flushes_and_keeps_both_intact(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let a = add_document(&library, None, &simple_document("Alpha", "One."), cx);
    let b = add_document(&library, None, &simple_document("Beta", "Two."), cx);
    let (workspace, vcx) = open_workspace(&library, cx);

    workspace.update_in(vcx, |workspace, window, cx| {
        assert!(workspace.open_document(a, true, window, cx));
    });
    type_text(&workspace, "A-edit ", vcx);
    // Switch without waiting for the autosave timer.
    workspace.update_in(vcx, |workspace, window, cx| {
        assert!(workspace.open_document(b, true, window, cx));
    });
    vcx.run_until_parked();
    assert!(stored_text(&library, a, vcx).contains("A-edit"));
    assert_eq!(editor_text(&workspace, vcx), "Beta\nTwo.");

    type_text(&workspace, "B-edit ", vcx);
    workspace.update_in(vcx, |workspace, window, cx| {
        assert!(workspace.open_document(a, true, window, cx));
    });
    vcx.run_until_parked();
    assert!(stored_text(&library, b, vcx).contains("B-edit"));
    assert!(!stored_text(&library, b, vcx).contains("A-edit"));
    assert!(editor_text(&workspace, vcx).contains("A-edit"));
    assert!(!stored_text(&library, a, vcx).contains("B-edit"));

    // The old document's pending timer must not write into the new one.
    vcx.executor().advance_clock(AUTOSAVE_DELAY * 3);
    vcx.run_until_parked();
    assert!(!stored_text(&library, a, vcx).contains("B-edit"));
    assert_eq!(
        workspace.read_with(vcx, |w, _| w.open_document_id()),
        Some(a)
    );
    assert_eq!(
        library.read_with(vcx, |library, _| {
            library
                .setting::<innerword_library::DocumentId>(keys::LAST_DOCUMENT)
                .unwrap()
        }),
        Some(a)
    );
}

#[gpui::test]
fn losing_focus_and_closing_flush(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let id = add_document(&library, None, &simple_document("Draft", "Text."), cx);
    let (workspace, vcx) = open_workspace(&library, cx);

    type_text(&workspace, "one ", vcx);
    assert!(!stored_text(&library, id, vcx).contains("one"));
    vcx.deactivate_window();
    vcx.run_until_parked();
    assert!(stored_text(&library, id, vcx).contains("one"));

    vcx.update(|window, _| window.activate_window());
    type_text(&workspace, "two ", vcx);
    assert!(!stored_text(&library, id, vcx).contains("two"));
    vcx.simulate_keystrokes("cmd-w");
    vcx.run_until_parked();
    assert!(stored_text(&library, id, cx).contains("two"));
}

#[gpui::test]
fn title_follows_the_text_until_the_user_renames(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    let id = workspace
        .update_in(vcx, |workspace, window, cx| {
            workspace.new_document(window, cx)
        })
        .unwrap();
    let title = |cx: &mut gpui::VisualTestContext| {
        library.read_with(cx, |library, _| library.document_meta(id).unwrap().title)
    };
    assert_eq!(title(vcx), "Untitled");

    type_text(&workspace, "A working title", vcx);
    workspace.update(vcx, |workspace, cx| workspace.flush(cx));
    assert_eq!(title(vcx), "A working title");
    assert_eq!(
        workspace.read_with(vcx, |w, _| w.document_title().map(str::to_string)),
        Some("A working title".to_string())
    );

    // The sidebar renames through the library.
    library.update(vcx, |library, cx| {
        library.rename_document(id, "Chosen name", cx).unwrap()
    });
    vcx.run_until_parked();
    assert_eq!(
        workspace.read_with(vcx, |w, _| w.document_title().map(str::to_string)),
        Some("Chosen name".to_string())
    );
    type_text(&workspace, " that changed", vcx);
    vcx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    vcx.run_until_parked();
    assert!(stored_text(&library, id, vcx).contains("that changed"));
    assert_eq!(title(vcx), "Chosen name");

    // The chosen name survives a relaunch.
    let (second, vcx) = open_workspace(&library, cx);
    type_text(&second, "!", vcx);
    second.update(vcx, |workspace, cx| workspace.flush(cx));
    assert_eq!(title(vcx), "Chosen name");

    // Back to deriving on request.
    vcx.dispatch_action(UseTitleFromText);
    vcx.run_until_parked();
    assert!(title(vcx).starts_with('!') || title(vcx).contains("A working title"));
    assert_ne!(title(vcx), "Chosen name");
}

#[gpui::test]
fn trashing_the_open_document_saves_it_and_moves_on(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let a = add_document(&library, None, &simple_document("Keep", "Kept."), cx);
    let folder = library.update(cx, |library, cx| {
        library.create_folder(None, "Drafts", cx).unwrap().id
    });
    let b = add_document(
        &library,
        Some(folder),
        &simple_document("Gone", "Soon."),
        cx,
    );
    let (workspace, vcx) = open_workspace(&library, cx);
    workspace.update_in(vcx, |workspace, window, cx| {
        workspace.open_document(b, true, window, cx);
    });
    type_text(&workspace, "last words ", vcx);

    // Trash the whole folder with the open document inside.
    library.update(vcx, |library, cx| library.trash_folder(folder, cx).unwrap());
    vcx.run_until_parked();
    assert_eq!(
        workspace.read_with(vcx, |w, _| w.open_document_id()),
        Some(a)
    );
    assert!(editor_focused(&workspace, vcx));
    // What was typed went into the trashed document, not into thin air.
    assert!(stored_text(&library, b, vcx).contains("last words"));
    assert!(!stored_text(&library, a, vcx).contains("last words"));

    // Trash the last one: the empty state, and the app keeps working.
    library.update(vcx, |library, cx| library.trash_document(a, cx).unwrap());
    vcx.run_until_parked();
    assert_eq!(workspace.read_with(vcx, |w, _| w.open_document_id()), None);
    assert_eq!(workspace.read_with(vcx, |w, _| w.save_state()), None);
    vcx.simulate_keystrokes("cmd-n");
    vcx.run_until_parked();
    assert!(
        workspace
            .read_with(vcx, |w, _| w.open_document_id())
            .is_some()
    );
    assert!(editor_focused(&workspace, vcx));
}

#[gpui::test]
fn a_failed_save_is_reported_kept_and_retried(cx: &mut TestAppContext) {
    init(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let library = cx.new(|_| Library::open(&path).unwrap());
    library.update(cx, |library, cx| {
        library
            .set_setting(keys::WELCOME_CREATED, &true, cx)
            .unwrap();
    });
    let id = add_document(&library, None, &simple_document("Fragile", "Text."), cx);
    let (workspace, vcx) = open_workspace(&library, cx);

    // Behind the app's back the row disappears, so the next save fails.
    {
        let mut other = innerword_library::store::Store::open(&path).unwrap();
        other.trash_document(id).unwrap();
        other.purge_document(id).unwrap();
    }
    type_text(&workspace, "precious ", vcx);
    vcx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    vcx.run_until_parked();

    let state = workspace.read_with(vcx, |w, _| w.save_state()).unwrap();
    assert!(matches!(state, SaveState::Failed(_)), "{state:?}");
    let toasts = |cx: &mut gpui::VisualTestContext| {
        workspace.read_with(cx, |w, cx| w.toast_layer().read(cx).toasts().count())
    };
    assert_eq!(toasts(vcx), 1);
    // Nothing was dropped: the text is still in the editor, still dirty.
    assert!(editor_text(&workspace, vcx).contains("precious"));
    let status = workspace.update(vcx, |w, cx| w.status_line(cx));
    assert!(status.save_failed);

    // It keeps retrying without stacking up toasts.
    vcx.executor().advance_clock(RETRY_DELAY * 3);
    vcx.run_until_parked();
    assert!(matches!(
        workspace.read_with(vcx, |w, _| w.save_state()).unwrap(),
        SaveState::Failed(_)
    ));
    assert!(toasts(vcx) <= 1);
    assert!(editor_text(&workspace, vcx).contains("precious"));
}

/// A library on a disk that can be full: every save of a text fails then, and
/// everything else (a new item, the trash) goes on working.
struct FullDisk {
    fake: std::rc::Rc<FakePages>,
    library: gpui::Entity<Library>,
    workspace: gpui::Entity<Workspace>,
    dir: tempfile::TempDir,
}

impl FullDisk {
    fn new(cx: &mut TestAppContext) -> (Self, &mut gpui::VisualTestContext) {
        init(cx);
        let fake = cx.update(pages::use_fake);
        let dir = tempfile::tempdir().unwrap();
        let library = cx.new(|_| Library::open(dir.path().join("library.db")).unwrap());
        library.update(cx, |library, cx| {
            let made = library.set_setting(keys::WELCOME_CREATED, &true, cx);
            made.unwrap();
        });
        let (workspace, vcx) = open_workspace(&library, cx);
        let disk = Self {
            fake,
            library,
            workspace,
            dir,
        };
        (disk, vcx)
    }

    fn is_full(&self, full: bool) {
        let file = rusqlite::Connection::open(self.dir.path().join("library.db")).unwrap();
        file.execute_batch(if full {
            "CREATE TRIGGER full BEFORE UPDATE OF content ON documents
             BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;"
        } else {
            "DROP TRIGGER full;"
        })
        .unwrap();
    }

    fn opens(&self, id: DocumentId, cx: &mut gpui::VisualTestContext) {
        self.workspace
            .update_in(cx, |w, window, cx| w.open_document(id, true, window, cx));
        cx.run_until_parked();
    }

    /// The item that is open, whatever kind it is.
    fn shown(&self, cx: &mut gpui::VisualTestContext) -> Option<DocumentId> {
        self.workspace.read_with(cx, |w, _| w.open_item_id())
    }

    /// The note that came last.
    fn says(&self, cx: &mut gpui::VisualTestContext) -> String {
        self.workspace.read_with(cx, |w, cx| {
            let layer = w.toast_layer().read(cx);
            layer.toasts().last().expect("a note").message.to_string()
        })
    }
}

/// The disk is full. What was written stays on the screen, whatever the writer
/// opens or ends, until they say it twice; and once there is room everything
/// goes as it always went.
#[gpui::test]
fn what_cannot_be_saved_is_left_only_when_it_is_said_twice(cx: &mut TestAppContext) {
    let (disk, vcx) = FullDisk::new(cx);
    let (library, workspace) = (&disk.library, &disk.workspace);
    let other = add_document(library, None, &simple_document("Other", "Words."), vcx);
    let id = add_document(library, None, &simple_document("Notes", "Text."), vcx);
    let quits = |vcx: &mut gpui::VisualTestContext| {
        vcx.simulate_keystrokes("cmd-q");
        vcx.run_until_parked();
        vcx.update(|_, cx| innerword_app::quit::requested(cx))
    };
    disk.opens(id, vcx);
    disk.is_full(true);
    type_text(workspace, "precious ", vcx);

    // Another document, the window, the app: it stays, and says so.
    disk.opens(other, vcx);
    assert_eq!(disk.shown(vcx), Some(id));
    let words = "“precious Notes” is not saved yet, so it stays open. Do the same once more to leave without what is not saved.";
    assert_eq!(disk.says(vcx), words);
    vcx.executor().advance_clock(LEAVES_ANYWAY);
    assert!(!vcx.simulate_close());
    let note = disk.says(vcx);
    let end = "so the window stays open. Close it once more to leave without what is not saved.";
    assert!(note.ends_with(end), "{note}");
    vcx.executor().advance_clock(LEAVES_ANYWAY);
    assert!(!quits(vcx));
    let note = disk.says(vcx);
    let end = "so Inner Word stays open. Quit once more to leave without what is not saved.";
    assert!(note.ends_with(end), "{note}");
    vcx.executor().advance_clock(LEAVES_ANYWAY);
    vcx.run_until_parked();
    assert_eq!(disk.shown(vcx), Some(id));
    assert!(editor_text(workspace, vcx).starts_with("precious"));

    // Something else is no answer, and neither is another document.
    let third = add_document(library, None, &simple_document("Third", "Words."), vcx);
    let mut asks = |what: &str, vcx: &mut gpui::VisualTestContext| {
        assert_eq!(disk.shown(vcx), Some(id), "{what}");
        vcx.executor().advance_clock(ANSWERS_AFTER);
    };
    assert!(!quits(vcx));
    asks("quit", vcx);
    disk.opens(other, vcx);
    asks("a document", vcx);
    disk.opens(third, vcx);
    asks("another document", vcx);
    assert!(!vcx.simulate_close());
    asks("the window", vcx);

    // Twice in a row is one.
    assert!(!quits(vcx));
    vcx.executor().advance_clock(ANSWERS_AFTER);
    assert!(quits(vcx));

    // There is room again: nothing is asked.
    disk.is_full(false);
    assert!(vcx.simulate_close());
    disk.opens(other, vcx);
    assert_eq!(disk.shown(vcx), Some(other));
    assert!(stored_text(library, id, vcx).starts_with("precious"));

    disk.is_full(true);
    type_text(workspace, "gone ", vcx);
    disk.opens(id, vcx);
    assert_eq!(disk.shown(vcx), Some(other));
    vcx.executor().advance_clock(ANSWERS_AFTER);
    disk.opens(id, vcx);
    assert_eq!(disk.shown(vcx), Some(id));
}

/// Every way of putting something else in the place of a text that cannot be
/// saved: a document, a page, a whiteboard and a book, from the quick opener,
/// the search, the library and a note, the end of the document, the trash.
#[gpui::test]
fn a_text_that_cannot_be_saved_stays_whatever_would_take_its_place(cx: &mut TestAppContext) {
    let (disk, vcx) = FullDisk::new(cx);
    let (library, workspace) = (&disk.library, &disk.workspace);
    let id = add_document(library, None, &simple_document("Notes", "Text."), vcx);
    let other = add_document(library, None, &simple_document("Harbour", "Boats."), vcx);
    let book = super::books::add_book(library, "Walden.pdf", &super::books::pdf("walden"), vcx);
    let board = workspace
        .update_in(vcx, |w, window, cx| w.new_board(Some("Plan"), window, cx))
        .unwrap();
    vcx.run_until_parked();
    disk.fake.board_ready();
    vcx.run_until_parked();
    let file = disk.dir.path().join("orbit.html");
    let html = "<!doctype html><title>Orbitarium</title><p>The sky.</p>";
    std::fs::write(&file, html).unwrap();
    disk.opens(id, vcx);
    disk.is_full(true);
    type_text(workspace, "precious ", vcx);

    // Each is asked for once, and the text is there still; what `way` is
    // called says which one took it away.
    let stays = |way: &str, vcx: &mut gpui::VisualTestContext| {
        vcx.run_until_parked();
        assert_eq!(disk.shown(vcx), Some(id), "{way}");
        let text = editor_text(workspace, vcx);
        assert!(text.starts_with("precious"), "{way}: {text}");
        let note = disk.says(vcx);
        let start = "“precious Notes” is not saved yet, so it stays open.";
        assert!(note.starts_with(start), "{way}: {note}");
        workspace.update_in(vcx, |w, window, cx| w.dismiss_modal(window, cx));
        workspace.update_in(vcx, |w, window, cx| w.focus_editor(window, cx));
        vcx.executor().advance_clock(LEAVES_ANYWAY);
        vcx.run_until_parked();
    };
    vcx.update(|_, cx| pages::choose_beforehand(vec![file.clone()], cx));
    vcx.dispatch_action(ImportPage);
    for _ in 0..400 {
        if !workspace.read_with(vcx, |w, _| w.is_adding_pages()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        vcx.executor()
            .advance_clock(std::time::Duration::from_millis(5));
        vcx.run_until_parked();
    }
    let page = library.read_with(vcx, |library, _| {
        let all = library.documents_in_folder(None).unwrap();
        let page = all.iter().find(|item| item.title == "Orbitarium");
        page.expect("the page is in the library").id
    });
    assert_eq!(disk.shown(vcx), Some(id), "a page that was added");
    vcx.executor().advance_clock(LEAVES_ANYWAY);
    vcx.run_until_parked();

    // (A double click or a key that is held says it twice, and is one act.)
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("Harbour");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    stays("a document from the quick opener", vcx);
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("Walden");
    vcx.simulate_keystrokes("enter");
    stays("a book from the quick opener", vcx);
    vcx.simulate_keystrokes("cmd-shift-f");
    vcx.simulate_input("Boats");
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    stays("a document from the search", vcx);
    let panel = workspace.read_with(vcx, |w, _| w.panel().clone());
    for (item, what) in [
        (page, "a page from the library"),
        (board, "a whiteboard from the library"),
        (book, "a book from the library"),
        (other, "a document from the library"),
    ] {
        vcx.simulate_keystrokes("cmd-0");
        panel.update(vcx, |panel, cx| {
            panel.select(Some(LibraryItem::Document(item)), cx)
        });
        vcx.run_until_parked();
        vcx.simulate_keystrokes("enter");
        stays(what, vcx);
    }
    workspace.update_in(vcx, |w, window, cx| w.close_document(window, cx));
    stays("the end of the document", vcx);
    library.update(vcx, |library, cx| library.trash_document(id, cx).unwrap());
    stays("the trash", vcx);

    // Said twice is an answer, for each kind of item.
    for item in [page, board, book, other] {
        disk.opens(item, vcx);
        assert_eq!(disk.shown(vcx), Some(id));
        vcx.executor().advance_clock(ANSWERS_AFTER);
        disk.opens(item, vcx);
        assert_eq!(disk.shown(vcx), Some(item));
        disk.opens(id, vcx);
        assert_eq!(disk.shown(vcx), Some(id));
        type_text(workspace, "precious ", vcx);
        vcx.executor().advance_clock(LEAVES_ANYWAY);
        vcx.run_until_parked();
    }

    // There is room again: it is saved, in the trash too, and goes at once.
    disk.is_full(false);
    workspace.update_in(vcx, |w, window, cx| w.close_document(window, cx));
    vcx.run_until_parked();
    assert_eq!(disk.shown(vcx), None);
    assert!(stored_text(library, id, vcx).starts_with("precious"));
}

/// A note in a book, with a library that takes no notes and no room for the
/// file beside it either: the book stays until the reader says it twice.
#[gpui::test]
fn a_note_in_a_book_that_is_nowhere_yet_keeps_the_book_open(cx: &mut TestAppContext) {
    let (disk, vcx) = FullDisk::new(cx);
    std::fs::write(disk.dir.path().join("Recovered"), "no folder").unwrap();
    let id = add_document(&disk.library, None, &simple_document("Notes", "Text."), vcx);
    let pdf = super::books::pdf("walden");
    let book = super::books::add_book(&disk.library, "Walden.pdf", &pdf, vcx);
    disk.opens(book, vcx);
    disk.fake
        .book_ready(innerword_book_web::bridge::Layout::Fixed, 400);
    vcx.run_until_parked();
    vcx.update(|_, cx| innerword_app::books::fail_book_writes(cx, true));
    let line = disk.fake.draw_in_book(true);
    vcx.run_until_parked();

    disk.opens(id, vcx);
    assert_eq!(disk.shown(vcx), Some(book));
    let note = disk.says(vcx);
    let start = "“Walden” is not saved yet, so it stays open.";
    assert!(note.starts_with(start), "{note}");
    vcx.executor().advance_clock(LEAVES_ANYWAY);
    vcx.run_until_parked();
    assert!(!vcx.simulate_close());
    vcx.run_until_parked();
    let note = disk.says(vcx);
    let start = "“Walden” is not saved yet, so the window stays open.";
    assert!(note.starts_with(start), "{note}");
    vcx.executor().advance_clock(LEAVES_ANYWAY);
    vcx.run_until_parked();
    assert_eq!(disk.shown(vcx), Some(book));

    vcx.update(|_, cx| innerword_app::books::fail_book_writes(cx, false));
    disk.opens(id, vcx);
    assert_eq!(disk.shown(vcx), Some(id));
    let notes = disk
        .library
        .read_with(vcx, |library, _| library.book_notes(book).unwrap());
    let uids: Vec<&str> = notes.iter().map(|note| note.uid.as_str()).collect();
    assert_eq!(uids, [line]);
}

#[gpui::test]
fn unreadable_content_opens_as_plain_text_and_keeps_the_original(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let id = library.update(cx, |library, cx| {
        library
            .create_document(
                None,
                &DocumentContent {
                    content: "this was never JSON\nsecond line",
                    title: "Odd one",
                    plain_text: "",
                    word_count: 0,
                    char_count: 0,
                },
                cx,
            )
            .unwrap()
            .id
    });
    let (workspace, vcx) = open_workspace(&library, cx);
    assert_eq!(
        workspace.read_with(vcx, |w, _| w.open_document_id()),
        Some(id)
    );
    assert_eq!(
        editor_text(&workspace, vcx),
        "this was never JSON\nsecond line"
    );
    // The original is in the version history before anything is saved.
    let snapshots = library.read_with(vcx, |library, _| library.snapshots(id).unwrap());
    assert_eq!(snapshots.len(), 1);
    let original = library.read_with(vcx, |library, _| {
        library.snapshot(snapshots[0].id).unwrap().content
    });
    assert_eq!(original, "this was never JSON\nsecond line");
    // Opening alone rewrites nothing.
    workspace.update(vcx, |workspace, cx| workspace.flush(cx));
    let stored = library.read_with(vcx, |library, _| library.document(id).unwrap().content);
    assert_eq!(stored, "this was never JSON\nsecond line");
    // After an edit it becomes a real document.
    type_text(&workspace, "x", vcx);
    workspace.update(vcx, |workspace, cx| workspace.flush(cx));
    let stored = library.read_with(vcx, |library, _| library.document(id).unwrap().content);
    assert!(Document::from_json(&stored).is_ok());
}

#[gpui::test]
fn new_document_and_new_folder(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let folder = library.update(cx, |library, cx| {
        library.create_folder(None, "Essays", cx).unwrap().id
    });
    add_document(&library, None, &simple_document("Loose", "Page."), cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    let panel = workspace.read_with(vcx, |w, _| w.panel().clone());

    // cmd-n creates in the folder selected in the sidebar, opens the
    // document and puts focus in the editor.
    panel.update(vcx, |panel, cx| {
        panel.select(Some(LibraryItem::Folder(folder)), cx)
    });
    vcx.simulate_keystrokes("cmd-0");
    assert!(!editor_focused(&workspace, vcx));
    vcx.simulate_keystrokes("cmd-n");
    vcx.run_until_parked();
    let id = workspace
        .read_with(vcx, |w, _| w.open_document_id())
        .unwrap();
    let meta = library.read_with(vcx, |library, _| library.document_meta(id).unwrap());
    assert_eq!(meta.folder_id, Some(folder));
    assert_eq!(meta.title, "Untitled");
    assert!(editor_focused(&workspace, vcx));
    assert_eq!(
        panel.read_with(vcx, |panel, _| panel.active_document()),
        Some(id)
    );
    vcx.simulate_input("Fresh page");
    assert_eq!(editor_text(&workspace, vcx), "Fresh page");

    // cmd-shift-n creates a folder beside it and starts naming it.
    let before = library.read_with(vcx, |library, _| library.folders().unwrap().len());
    vcx.simulate_keystrokes("cmd-shift-n");
    vcx.run_until_parked();
    let folders = library.read_with(vcx, |library, _| library.folders().unwrap());
    assert_eq!(folders.len(), before + 1);
    let created = folders.iter().find(|f| f.id != folder).unwrap();
    assert_eq!(created.parent_id, Some(folder));
    assert_eq!(
        panel.read_with(vcx, |panel, _| panel.renaming()),
        Some(LibraryItem::Folder(created.id))
    );
    assert!(!editor_focused(&workspace, vcx));
    // The typed text of the new document was not lost on the way.
    assert!(
        stored_text(&library, id, vcx).contains("Fresh page") || {
            workspace.update(vcx, |workspace, cx| workspace.flush(cx));
            stored_text(&library, id, vcx).contains("Fresh page")
        }
    );
    let _: &gpui::Entity<Workspace> = &workspace;
}

#[gpui::test]
fn steady_typing_is_saved_without_a_pause(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let id = add_document(&library, None, &simple_document("Flow", ""), cx);
    let (workspace, vcx) = open_workspace(&library, cx);
    // A key every half second: never a pause as long as the debounce.
    let step = AUTOSAVE_DELAY / 2;
    let mut typed = 0;
    while step * typed <= MAX_AUTOSAVE_WAIT + AUTOSAVE_DELAY {
        type_text(&workspace, "x", vcx);
        vcx.executor().advance_clock(step);
        vcx.run_until_parked();
        typed += 1;
    }
    let stored = stored_text(&library, id, vcx);
    let saved = stored.matches('x').count();
    assert!(saved > 0, "nothing was saved during {typed} keystrokes");
    assert!(saved <= typed as usize);
    // And the pause at the end saves the rest.
    vcx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    vcx.run_until_parked();
    assert_eq!(
        stored_text(&library, id, vcx).matches('x').count(),
        typed as usize
    );
}

/// A comment that is half written waits for its document, and the note that
/// says so comes where it waits: with another document on the screen, not
/// where a version of its own is brought back and the comment is open all the
/// while. An agent that writes in front of its words meanwhile takes nothing
/// from it.
#[gpui::test]
fn a_half_written_comment_is_said_to_wait_where_it_waits(cx: &mut TestAppContext) {
    init(cx);
    let library = library(cx);
    let other = add_document(&library, None, &simple_document("Other", "Words."), cx);
    let id = add_document(&library, None, &simple_document("Notes", "Some text."), cx);
    let version = library.update(cx, |library, cx| {
        library.create_snapshot(id, cx).unwrap();
        library.snapshots(id).unwrap()[0].id
    });
    let (workspace, vcx) = open_workspace(&library, cx);
    let opens = |id, vcx: &mut gpui::VisualTestContext| {
        workspace.update_in(vcx, |w, window, cx| w.open_document(id, true, window, cx));
        vcx.run_until_parked();
    };
    let waits = |vcx: &mut gpui::VisualTestContext| {
        workspace.read_with(vcx, |w, cx| {
            let layer = w.toast_layer().read(cx);
            let mut notes = layer.toasts().map(|toast| toast.message.to_string());
            notes.any(|note| note.starts_with("Your unfinished comment was kept."))
        })
    };
    let is_open = |vcx: &mut gpui::VisualTestContext| {
        workspace.read_with(vcx, |w, cx| w.comments().read(cx).is_composing())
    };
    opens(id, vcx);
    vcx.simulate_keystrokes("cmd-down alt-shift-left cmd-alt-m");
    vcx.simulate_input("Why this one?");
    assert!(is_open(vcx));

    let restored = workspace.update_in(vcx, |w, window, cx| w.restore_version(version, window, cx));
    vcx.run_until_parked();
    assert!(restored && is_open(vcx) && !waits(vcx));

    opens(other, vcx);
    assert!(!is_open(vcx) && waits(vcx));
    library.update(vcx, |library, cx| {
        let stored = Document::from_json(&library.document(id).unwrap().content).unwrap();
        let mut agent = EditorState::new(stored);
        agent.set_caret(Position::new(0, "Notes".len()));
        agent.insert_paragraph_break();
        agent.insert_text("Written by an agent.");
        let form = StoredForm::of(agent.document(), None);
        library.save_document(id, &form.content(), cx).unwrap();
    });
    opens(id, vcx);
    assert!(is_open(vcx));
    // Sent, it is about the words it was begun on.
    vcx.simulate_keystrokes("cmd-2 cmd-enter");
    vcx.run_until_parked();
    let about = workspace.read_with(vcx, |w, cx| {
        let document = w.editor().read(cx).document().clone();
        let threads = document.threads_in_order();
        assert_eq!(threads.len(), 1);
        let ranges = document.comment_ranges(threads[0]);
        assert_eq!(ranges.len(), 1);
        document.text_in(ranges[0])
    });
    assert_eq!(about, "text.");
}
