//! What an agent makes of the comments of the document that is open, while the
//! writer answers one of them. The app carries an agent's change out in the
//! library and the editor takes the document over as it is then
//! (`Editor::adopt_document`), which is what these tests do.

use gpui::{TestAppContext, VisualTestContext};
use innerword_comments::{DRAFT_HIGHLIGHT_LAYER, DraftKind, threads::ThreadEntry};
use innerword_core::{CommentId, Document, EditorState, Position};

use super::support::{Fixture, Focus, open, sample};

/// One change of an agent's to the open document.
fn an_agent<R>(
    f: &Fixture,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut EditorState) -> R,
) -> R {
    let stored = f
        .editor
        .read_with(cx, |editor, _| editor.document().to_json());
    let mut other = EditorState::new(Document::from_json(&stored).unwrap());
    let result = change(&mut other);
    let changed = Document::from_json(&other.document().to_json()).unwrap();
    f.editor
        .update(cx, |editor, cx| editor.adopt_document(changed, cx));
    cx.run_until_parked();
    result
}

fn an_agent_writes(f: &Fixture, at: Position, words: &str, cx: &mut VisualTestContext) {
    an_agent(f, cx, |state| {
        state.set_caret(at);
        state.insert_text(words);
    });
}

/// What the comment being written is about, as it is marked in the text.
fn drafted(f: &Fixture, cx: &mut VisualTestContext) -> Vec<String> {
    f.editor.read_with(cx, |editor, _| {
        (editor.highlights(DRAFT_HIGHLIGHT_LAYER).iter())
            .map(|range| editor.document().text_in(*range))
            .collect()
    })
}

fn entry(f: &Fixture, id: CommentId, cx: &mut VisualTestContext) -> ThreadEntry {
    f.panel.read_with(cx, |panel, _| {
        (panel.threads().iter())
            .find(|entry| entry.id == id)
            .expect("the thread")
            .clone()
    })
}

/// An answer, or an edit, whose comment an agent deletes meanwhile is not thrown
/// away with it: it is a new comment about the same words, wherever they are now.
#[gpui::test]
fn an_answer_to_a_comment_that_is_deleted_is_a_comment_of_its_own(cx: &mut TestAppContext) {
    for is_edit in [false, true] {
        let mut app = cx.new_app();
        let (f, cx) = open(sample(), &mut app);
        let mine = f.comment(0, 4, 9, "Quick", cx);
        f.panel.update_in(cx, |panel, window, cx| match is_edit {
            true => panel.edit(window, cx),
            false => panel.reply(window, cx),
        });
        cx.simulate_input(" But why?");
        let written = f.composer_text(cx);
        an_agent_writes(&f, Position::new(0, 0), "Oh. ", cx);
        an_agent_writes(&f, Position::new(0, 11), "xx", cx);
        // (The last change is in front of the words as well.)
        an_agent(&f, cx, |state| {
            state.set_caret(Position::new(0, 0));
            state.insert_text("Well. ");
            state.delete_comment(mine);
        });
        assert_eq!(f.all_ids(cx), []);
        assert_eq!(f.focus(cx), Focus::Composer, "edit: {is_edit}");
        assert_eq!(f.composer_text(cx), written);
        assert_eq!(drafted(&f, cx), ["quixxck"], "edit: {is_edit}");
        cx.simulate_keystrokes("enter");
        let [id] = f.all_ids(cx)[..] else {
            panic!("one comment");
        };
        let thread = entry(&f, id, cx);
        assert_eq!(
            (thread.quote.as_str(), thread.thread.body.as_str()),
            ("quixxck", written.trim())
        );
        cx.simulate_keystrokes("cmd-1");
        f.editor
            .update(cx, |editor, cx| editor.edit(|state| state.undo(), cx));
        cx.run_until_parked();
        assert_eq!(f.all_ids(cx), [], "one step");
    }
}

/// Nothing was written yet, or the writer deletes the comment: nothing is left of
/// the answer. One that waits behind another composer is kept as well.
#[gpui::test]
fn an_empty_answer_goes_with_its_comment(cx: &mut TestAppContext) {
    let (f, cx) = open(sample(), cx);
    let mine = f.comment(0, 4, 9, "Quick", cx);
    f.panel
        .update_in(cx, |panel, window, cx| panel.reply(window, cx));
    an_agent(&f, cx, |state| state.delete_comment(mine));
    f.panel
        .read_with(cx, |panel, _| assert_eq!(panel.draft(), None));

    // Set aside for a comment about something else, and its thread goes.
    let mine = f.comment(0, 4, 9, "Again", cx);
    f.panel
        .update_in(cx, |panel, window, cx| panel.reply(window, cx));
    cx.simulate_input("An answer");
    f.select(1, 2, 8, cx);
    f.panel
        .update_in(cx, |panel, window, cx| panel.add_comment(window, cx));
    cx.simulate_input("Something else");
    an_agent(&f, cx, |state| state.delete_comment(mine));
    assert_eq!(f.composer_text(cx), "Something else");
    cx.simulate_keystrokes("enter");
    assert_eq!(f.composer_text(cx), "An answer");
    assert_eq!(drafted(&f, cx), ["quick"]);
    f.panel
        .update_in(cx, |panel, window, cx| panel.cancel(window, cx));

    // Deleted by the writer.
    let mine = f.comment(0, 4, 9, "And again", cx);
    f.panel
        .update_in(cx, |panel, window, cx| panel.reply(window, cx));
    cx.simulate_input("Mine");
    f.panel
        .update_in(cx, |panel, window, cx| panel.request_delete(window, cx));
    f.panel
        .update_in(cx, |panel, window, cx| panel.confirm_delete(window, cx));
    cx.run_until_parked();
    assert!(!f.all_ids(cx).contains(&mine));
    f.panel.read_with(cx, |panel, _| {
        assert_eq!((panel.draft(), panel.kept_drafts()), (None, 0));
    });
}

/// The reply being edited is deleted by an agent: what is written is a new reply.
#[gpui::test]
fn an_edit_of_a_reply_that_is_deleted_is_a_reply(cx: &mut TestAppContext) {
    let (f, cx) = open(sample(), cx);
    let mine = f.comment(0, 4, 9, "Quick", cx);
    let reply = an_agent(&f, cx, |state| state.add_reply(mine, "Yes", "Ann", 7)).unwrap();
    f.panel.update_in(cx, |panel, window, cx| {
        panel.select_next_reply(window, cx);
        panel.edit(window, cx);
    });
    assert_eq!(f.composer_text(cx), "Yes");
    cx.simulate_input(", but slowly");
    an_agent(&f, cx, |state| state.delete_reply(mine, reply));
    assert_eq!(f.composer_text(cx), "Yes, but slowly");
    cx.simulate_keystrokes("enter");
    let replies = entry(&f, mine, cx).thread.replies;
    let bodies: Vec<_> = replies.iter().map(|it| it.body.as_str()).collect();
    assert_eq!(bodies, ["Yes, but slowly"]);
}

/// An agent resolves the comment an answer is being written to: it stays in the list
/// until the answer is saved or given up, and the answer is in it.
#[gpui::test]
fn a_comment_that_is_resolved_waits_for_the_answer(cx: &mut TestAppContext) {
    for gives_up in [false, true] {
        let mut app = cx.new_app();
        let (f, cx) = open(sample(), &mut app);
        let mine = f.comment(0, 4, 9, "Quick", cx);
        f.panel
            .update_in(cx, |panel, window, cx| panel.reply(window, cx));
        cx.simulate_input("Not yet");
        an_agent(&f, cx, |state| state.resolve_comment(mine));
        assert_eq!(f.listed_ids(cx), [mine]);
        assert_eq!(f.composer_text(cx), "Not yet");
        assert_eq!(f.focus(cx), Focus::Composer);
        f.panel.read_with(cx, |panel, _| {
            assert_eq!(panel.draft(), Some(&DraftKind::Reply { thread: mine }));
        });
        cx.simulate_keystrokes(if gives_up { "escape" } else { "enter" });
        assert_eq!(f.listed_ids(cx), []);
        let thread = entry(&f, mine, cx).thread;
        assert!(thread.resolved);
        assert_eq!(thread.replies.len(), usize::from(!gives_up));
    }
}
