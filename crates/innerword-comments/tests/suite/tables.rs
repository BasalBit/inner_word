//! Comments over the cells of a table: the composer's quote and anchors,
//! the tracked selection, and no offer on cells without text.

use gpui::TestAppContext;
use innerword_comments::{
    DraftKind,
    threads::{quote, selection_pieces},
    track::RangeTracker,
};
use innerword_core::{Block, Cell, Document, EditorState, Position, Selection, Table, TextRange};

use super::support::{open, setup};

/// ```text
/// 0: Intro paragraph.
/// 1: a table of three rows and three columns
///      alpha   beta     gamma
///      delta   epsilon  zeta
///      eta     theta    iota
/// ```
fn grid(texts: [[&str; 3]; 3]) -> Document {
    let rows = texts
        .iter()
        .map(|row| row.iter().map(|text| Block::paragraph(text)).collect())
        .collect();
    Document::from_blocks(vec![
        Block::paragraph("Intro paragraph."),
        Block::table_with_cells(Table::new(3, false), rows),
    ])
}

fn words() -> Document {
    grid([
        ["alpha", "beta", "gamma"],
        ["delta", "epsilon", "zeta"],
        ["eta", "theta", "iota"],
    ])
}

fn empty() -> Document {
    grid([["", "", ""], ["", "", ""], ["", "", ""]])
}

/// The rectangle from cell `from` to cell `to` of the table at block 1, as
/// a selection: the anchor at the start of one, the head at the end of the
/// other.
fn rectangle(document: &Document, from: (usize, usize), to: (usize, usize)) -> Selection {
    let block = document.block(1).unwrap();
    let start = block.cell_range(Cell::new(from.0, from.1)).unwrap().start;
    let end = block.cell_range(Cell::new(to.0, to.1)).unwrap().end;
    Selection::new(Position::new(1, start), Position::new(1, end))
}

fn follow(state: &mut EditorState, tracker: &mut RangeTracker, change: &dyn Fn(&mut EditorState)) {
    change(state);
    let splice = state.take_changes().and_then(|change| change.blocks);
    tracker.update(state.document(), splice);
}

fn text_of(document: &Document, ranges: &[TextRange]) -> Vec<String> {
    ranges
        .iter()
        .map(|range| document.text_in(*range))
        .collect()
}

#[gpui::test]
fn a_comment_on_a_rectangle_quotes_only_its_cells(cx: &mut TestAppContext) {
    let document = words();
    // From "beta" down to "delta": the cells of columns 0 and 1, rows 0 and 1.
    let selection = rectangle(&document, (0, 1), (1, 0));
    let (f, cx) = open(document, cx);
    f.editor.update(cx, |editor, cx| {
        editor.edit(|state| state.set_selection(selection), cx);
    });
    cx.run_until_parked();

    f.panel
        .read_with(cx, |panel, cx| assert!(panel.can_add_comment(cx)));
    cx.simulate_keystrokes("cmd-alt-m");
    f.panel.read_with(cx, |panel, _| {
        assert!(matches!(panel.draft(), Some(DraftKind::New { .. })));
    });
    cx.simulate_input("Which one?");
    cx.simulate_keystrokes("enter");

    let id = f.active(cx).expect("the new thread is active");
    f.panel.read_with(cx, |panel, _| {
        let entry = panel.thread(id).unwrap();
        // Not "gamma" and not "zeta": the byte range from the anchor's
        // cell to the head's would have run through them.
        assert_eq!(entry.quote, "alpha … beta … delta … epsilon");
        assert!(!entry.quote.contains('\u{1f}') && !entry.quote.contains('\u{1e}'));
        assert_eq!(entry.ranges.len(), 4);
    });
    f.editor.read_with(cx, |editor, _| {
        let document = editor.document();
        assert_eq!(
            text_of(document, &document.comment_ranges(id)),
            ["alpha", "beta", "delta", "epsilon"]
        );
        // The writer's own selection is back.
        assert_eq!(editor.selection(), selection);
    });
}

#[gpui::test]
fn a_comment_on_a_rectangle_is_anchored_to_what_was_followed(cx: &mut TestAppContext) {
    let document = words();
    let selection = rectangle(&document, (0, 0), (1, 1));
    let (f, cx) = open(document, cx);
    f.editor.update(cx, |editor, cx| {
        editor.edit(|state| state.set_selection(selection), cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-alt-m");
    // A word typed into a cell of the rectangle while the composer is open.
    f.editor.update(cx, |editor, cx| {
        editor.edit(
            |state| {
                let at = state
                    .document()
                    .block(1)
                    .unwrap()
                    .cell_range(Cell::new(1, 1))
                    .unwrap();
                state.set_caret(Position::new(1, at.start + 3));
                state.insert_text("X");
            },
            cx,
        );
    });
    cx.run_until_parked();
    cx.simulate_input("Check");
    cx.simulate_keystrokes("enter");
    let id = f.active(cx).expect("the new thread is active");
    f.editor.read_with(cx, |editor, _| {
        let document = editor.document();
        assert_eq!(
            text_of(document, &document.comment_ranges(id)),
            ["alpha", "beta", "delta", "epsXilon"]
        );
    });
}

#[test]
fn the_tracked_selection_of_a_rectangle_follows_edits_in_each_cell() {
    let document = words();
    let mut state = EditorState::new(document);
    state.take_changes();
    state.set_selection(rectangle(state.document(), (0, 0), (1, 1)));
    let pieces = selection_pieces(&state);
    assert_eq!(
        text_of(state.document(), &pieces),
        ["alpha", "beta", "delta", "epsilon"]
    );
    assert_eq!(
        quote(state.document(), &pieces),
        "alpha … beta … delta … epsilon"
    );
    let mut tracker = RangeTracker::over(state.document(), &pieces);
    assert_eq!(tracker.text(), "alpha\nbeta\ndelta\nepsilon");

    let cell = |state: &EditorState, row, column| {
        state
            .document()
            .block(1)
            .unwrap()
            .cell_range(Cell::new(row, column))
            .unwrap()
    };

    // Typing inside "epsilon" grows its piece; the ones before it stay.
    follow(&mut state, &mut tracker, &|state| {
        let at = cell(state, 1, 1).start + 3;
        state.set_caret(Position::new(1, at));
        state.insert_text("XY");
    });
    // Typing in the first cell moves every piece after it by two bytes.
    follow(&mut state, &mut tracker, &|state| {
        let at = cell(state, 0, 0).start + 1;
        state.set_caret(Position::new(1, at));
        state.insert_text("QQ");
    });
    // Text typed in a cell the rectangle leaves out moves the pieces after it
    // and joins none.
    follow(&mut state, &mut tracker, &|state| {
        let at = cell(state, 0, 2).end;
        state.set_caret(Position::new(1, at));
        state.insert_text("!!");
    });
    assert_eq!(
        text_of(state.document(), &tracker.pieces()),
        ["aQQlpha", "beta", "delta", "epsXYilon"]
    );
    assert_eq!(tracker.text(), "aQQlpha\nbeta\ndelta\nepsXYilon");
    assert!(!tracker.text().contains('\u{1f}') && !tracker.text().contains('\u{1e}'));

    // A piece whose text is deleted drops out, the others stay, and an undo
    // brings it back.
    let beta = tracker.pieces()[1];
    follow(&mut state, &mut tracker, &|state| {
        state.delete_range(beta);
    });
    assert_eq!(
        text_of(state.document(), &tracker.pieces()),
        ["aQQlpha", "delta", "epsXYilon"]
    );
    assert!(!tracker.is_lost());
    follow(&mut state, &mut tracker, &|state| {
        state.undo();
    });
    assert_eq!(
        text_of(state.document(), &tracker.pieces()),
        ["aQQlpha", "beta", "delta", "epsXYilon"]
    );
}

#[gpui::test]
fn a_comment_on_empty_cells_is_not_offered(cx: &mut TestAppContext) {
    setup(cx);
    let document = empty();
    let selection = rectangle(&document, (0, 0), (1, 1));
    let mut state = EditorState::new(document.clone());
    state.set_selection(selection);
    assert!(selection_pieces(&state).is_empty());

    let (f, cx) = open(document, cx);
    f.editor.update(cx, |editor, cx| {
        editor.edit(|state| state.set_selection(selection), cx);
    });
    cx.run_until_parked();
    f.panel
        .read_with(cx, |panel, cx| assert!(!panel.can_add_comment(cx)));
    cx.simulate_keystrokes("cmd-alt-m");
    f.panel
        .read_with(cx, |panel, _| assert_eq!(panel.draft(), None));
}
