//! Tables in the text: what an agent reads of them, and what `edit`, `find` and the
//! rewrites do with them (`docs/tables-design.md`, 6.6).

use innerword_agent::{
    AddCommentRequest, ContentChanged, DuplicateDocumentRequest, EditRequest, Error, ErrorKind,
    FindRequest, FindResults, InsertRequest, ListCommentsRequest, ListVersionsRequest,
    ReplaceDocumentRequest, ReplaceSectionRequest, RestoreVersionRequest, TextFormat,
};
use innerword_core::{Alignment, Block, Document, EditorState, Rgb, TextRange};
use innerword_store::DocumentId;

use super::{Fixture, claude, fixture};

/// The block of `MENU` that is the table.
const TABLE: usize = 2;

fn edit(fx: &Fixture, id: DocumentId, old: &str, new: &str) -> Result<ContentChanged, Error> {
    fx.library.edit(&EditRequest {
        document: id.into(),
        old_text: old.into(),
        new_text: new.into(),
        write: claude(),
        ..Default::default()
    })
}

fn replace(fx: &Fixture, id: DocumentId, markdown: &str) -> ContentChanged {
    fx.library
        .replace_document(&ReplaceDocumentRequest {
            document: id.into(),
            markdown: markdown.into(),
            write: claude(),
            ..Default::default()
        })
        .unwrap()
}

fn find(fx: &Fixture, id: DocumentId, text: &str) -> FindResults {
    fx.library
        .find(&FindRequest {
            document: id.into(),
            text: text.into(),
            ..Default::default()
        })
        .unwrap()
}

fn comment(fx: &Fixture, id: DocumentId, quote: &str) -> u64 {
    fx.library
        .add_comment(&AddCommentRequest {
            document: id.into(),
            quote: quote.into(),
            body: format!("About {quote}"),
            write: claude(),
            ..Default::default()
        })
        .unwrap()
        .thread
        .id
}

fn anchors(fx: &Fixture, id: DocumentId) -> Vec<(u64, Option<String>)> {
    fx.library
        .comments(&ListCommentsRequest {
            document: id.into(),
            ..Default::default()
        })
        .unwrap()
        .threads
        .into_iter()
        .map(|thread| (thread.id, thread.anchored_text))
        .collect()
}

fn versions(fx: &Fixture, id: DocumentId) -> usize {
    fx.library
        .versions(&ListVersionsRequest {
            document: id.into(),
        })
        .unwrap()
        .versions
        .len()
}

/// Changes the stored document the way the app would, through the editing engine.
fn change(fx: &Fixture, id: DocumentId, make: impl FnOnce(&mut EditorState)) {
    let mut store = innerword_store::Store::open(fx.library.database_path()).unwrap();
    store.set_clock(fx.clock.clone());
    let mut ed = EditorState::new(fx.document(id));
    make(&mut ed);
    let document = ed.into_document();
    let stats = document.stats();
    store
        .save_document(
            id,
            &innerword_store::DocumentContent {
                content: &document.to_json(),
                title: "Menu",
                plain_text: &document.plain_text(),
                word_count: stats.words as u64,
                char_count: stats.characters as u64,
            },
        )
        .unwrap();
    store.close().unwrap();
}

/// The cells of the table at block `block`, row by row.
fn cells(document: &Document, block: usize) -> Vec<Vec<String>> {
    let block = &document.blocks()[block];
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (cell, range) in block.cells() {
        if cell.column == 0 {
            rows.push(Vec::new());
        }
        rows.last_mut()
            .unwrap()
            .push(block.text()[range].to_string());
    }
    rows
}

fn refused(result: Result<ContentChanged, Error>) -> String {
    let error = result.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid, "{error}");
    assert_eq!(error.exit_code(), 2);
    error.to_string()
}

/// A document with a table whose cells carry what Markdown does not say: a bold word, a
/// link, a colour, a comment, and widths the writer set.
fn dressed(fx: &Fixture) -> (DocumentId, u64, u64) {
    let doc = fx.create(
        None,
        "# Menu\n\nintro\n\n| Item | Price |\n| --- | ---: |\n| **Ink** pot [shop](https://example.com/shop) | 12 |\n| Quill | 7 |\n\nafter\n",
    );
    let price = comment(fx, doc.id, "Price");
    let quill = comment(fx, doc.id, "Quill");
    change(fx, doc.id, |ed| {
        // The colour of "pot" and the widths of the columns.
        let block = &ed.document().blocks()[TABLE];
        let (_, cell) = block
            .cells()
            .find(|(_, range)| block.text()[range.clone()].starts_with("Ink"))
            .unwrap();
        let at = cell.start + "Ink ".len();
        ed.select_range(TextRange::in_block(TABLE, at, at + 3));
        ed.set_text_color(Some(Rgb {
            r: 200,
            g: 30,
            b: 30,
        }));
        ed.set_column_widths(TABLE, Some(&[700, 300]));
    });
    (doc.id, price, quill)
}

#[test]
fn edit_inside_a_cell_keeps_its_formatting() {
    let fx = fixture();
    let (id, price, quill) = dressed(&fx);
    let before = fx.document(id);

    // One word of a cell changes; the bold word, the link, the colour and the comments
    // stay.
    let changed = edit(&fx, id, "pot", "jar").unwrap();
    assert_eq!(changed.replacements, 1);
    assert!(changed.written.changed);
    let after = fx.document(id);
    assert_eq!(
        cells(&after, TABLE),
        [["Item", "Price"], ["Ink jar shop", "12"], ["Quill", "7"]]
    );
    let table = &after.blocks()[TABLE];
    assert_eq!(table.id(), before.blocks()[TABLE].id());
    assert_eq!(table.as_table().unwrap().widths().to_vec(), [700, 300]);
    assert_eq!(
        fx.markdown(id),
        "# Menu\n\nintro\n\n| Item | Price |\n| --- | ---: |\n| **Ink** jar [shop](https://example.com/shop) | 12 |\n| Quill | 7 |\n\nafter\n"
    );
    // The colour was on "pot": it is on what took its place (the same formatting), the
    // comments are where they were.
    let (_, cell) = table.cells().nth(2).unwrap();
    let at = cell.start + "Ink ".len();
    assert_eq!(
        table.attrs_at(at + 1).unwrap().color,
        Some(Rgb {
            r: 200,
            g: 30,
            b: 30
        })
    );
    assert_eq!(
        anchors(&fx, id),
        [
            (price, Some("Price".into())),
            (quill, Some("Quill".into()))
        ]
    );
    // Every block outside the table is the very block it was.
    for block in [0, 1, 3] {
        assert_eq!(after.blocks()[block], before.blocks()[block]);
    }
    // A version was kept first, labelled as an edit by the agent.
    assert_eq!(versions(&fx, id), 1);

    // The words around the changed one are not touched, whatever the quote holds.
    edit(&fx, id, "Quill", "Quills").unwrap();
    assert_eq!(cells(&fx.document(id), TABLE)[2], ["Quills", "7"]);
    assert_eq!(
        anchors(&fx, id)[1],
        (quill, Some("Quills".into())),
        "the comment follows its word"
    );
    // A cell edited whole, and a cell emptied: the table keeps its shape.
    edit(&fx, id, "12", "").unwrap();
    assert_eq!(cells(&fx.document(id), TABLE)[1], ["Ink jar shop", ""]);
    let table = fx.document(id);
    assert_eq!(table.blocks()[TABLE].row_count(), 3);
    assert_eq!(table.blocks()[TABLE].column_count(), 2);
    // Several places, every one of them in a cell.
    edit(&fx, id, "Ink jar shop", "Ink").unwrap();
    let all = fx.library.edit(&EditRequest {
        document: id.into(),
        old_text: "Ink".into(),
        new_text: "Dye".into(),
        all: true,
        write: claude(),
        ..Default::default()
    });
    assert_eq!(all.unwrap().replacements, 1);
}

#[test]
fn edit_across_cells_is_refused_and_says_what_to_do() {
    let fx = fixture();
    let (id, _, _) = dressed(&fx);
    for old in [
        "Ink pot shop\t12",
        "Item\tPrice",
        "Price\nInk pot",
        "Quill\t7",
    ] {
        let before = fx.dump();
        let message = refused(edit(&fx, id, old, "x"));
        assert!(
            message.contains("runs across cells of a table"),
            "{old:?}: {message}"
        );
        assert!(
            message.contains("quote text within one cell"),
            "{old:?}: {message}"
        );
        assert!(
            message.contains("give the whole table as Markdown"),
            "{old:?}: {message}"
        );
        assert_eq!(fx.dump(), before, "{old:?}: nothing was written");
    }
    assert_eq!(versions(&fx, id), 0, "no version was kept");
    // Not even with every place, a number or a literal reading.
    let all = fx.library.edit(&EditRequest {
        document: id.into(),
        old_text: "Quill\t7".into(),
        new_text: "x".into(),
        all: true,
        literal: true,
        write: claude(),
        ..Default::default()
    });
    assert!(refused(all).contains("across cells"));
    assert_eq!(versions(&fx, id), 0);
}

#[test]
fn edit_from_a_paragraph_into_a_cell_is_refused() {
    let fx = fixture();
    let (id, _, _) = dressed(&fx);
    let before = fx.dump();
    let message = refused(edit(&fx, id, "intro\nIte", "intro\nThi"));
    assert!(message.contains("runs into a table"), "{message}");
    assert!(message.contains("give the whole table as Markdown"), "{message}");
    assert_eq!(fx.dump(), before);
    assert_eq!(versions(&fx, id), 0);
    // The paragraph's own words are still editable.
    edit(&fx, id, "intro", "introduction").unwrap();
}

#[test]
fn edit_from_a_cell_to_the_paragraph_below_is_refused() {
    let fx = fixture();
    let (id, _, _) = dressed(&fx);
    let before = fx.dump();
    let message = refused(edit(&fx, id, "7\nafter", "7 and after"));
    assert!(message.contains("runs out of a table"), "{message}");
    assert_eq!(fx.dump(), before);
    assert_eq!(versions(&fx, id), 0);
    // Around the whole table, with a paragraph on either side.
    let message = refused(edit(
        &fx,
        id,
        "intro\nItem\tPrice\nInk pot shop\t12\nQuill\t7\nafter",
        "gone",
    ));
    assert!(message.contains("runs across a table"), "{message}");
    assert_eq!(fx.dump(), before);
    assert_eq!(fx.document(id).block_count(), 4);
}

#[test]
fn a_whole_table_given_as_markdown_is_replaced() {
    let fx = fixture();
    let (id, _, _) = dressed(&fx);
    let before = fx.document(id);
    let old = "| Item | Price |\n| --- | ---: |\n| **Ink** pot [shop](https://example.com/shop) | 12 |\n| Quill | 7 |";
    let new = "| Item | Price | Stock |\n| --- | ---: | :---: |\n| Ink | 12 | 4 |\n| Quill | 7 | 0 |";
    let found = find(&fx, id, old);
    assert_eq!(found.count, 1);
    assert!(!found.occurrences[0].across_cells, "{found:?}");
    let changed = edit(&fx, id, old, new).unwrap();
    assert_eq!(changed.replacements, 1);
    assert_eq!(
        changed.matched_as,
        Some(innerword_agent::MatchedAs::Markdown)
    );
    let after = fx.document(id);
    assert_eq!(after.block_count(), 4);
    assert_eq!(
        cells(&after, TABLE),
        [
            ["Item", "Price", "Stock"],
            ["Ink", "12", "4"],
            ["Quill", "7", "0"]
        ]
    );
    let table = after.blocks()[TABLE].as_table().unwrap();
    assert_eq!(table.aligns(), [Alignment::Left, Alignment::Right, Alignment::Center]);
    // The blocks around it are the very blocks they were.
    for block in [0, 1] {
        assert_eq!(after.blocks()[block], before.blocks()[block]);
    }
    assert_eq!(after.blocks()[3], before.blocks()[3]);
    assert_eq!(versions(&fx, id), 1);

    // The same, to a paragraph: the table goes.
    let gone = edit(&fx, id, new, "No table now.").unwrap();
    assert_eq!(gone.replacements, 1);
    let after = fx.document(id);
    assert!(after.blocks().iter().all(|block| !block.is_table()));
    assert!(after.plain_text().contains("No table now."));
    // Only a whole table counts: the rows of a table that is not there are no match.
    let missing = edit(
        &fx,
        id,
        "| a | b |\n| - | - |\n| 1 | 2 |",
        "| a | b |\n| - | - |\n| 1 | 3 |",
    );
    assert!(matches!(missing, Err(Error::NoMatch { .. })), "{missing:?}");
}

/// What `dressed` reads as, written back whole.
const DRESSED: &str = "# Menu\n\nintro\n\n| Item | Price |\n| --- | ---: |\n| **Ink** pot [shop](https://example.com/shop) | 12 |\n| Quill | 7 |\n\nafter\n";

#[test]
fn set_with_the_same_table_touches_nothing() {
    let fx = fixture();
    let (id, price, quill) = dressed(&fx);
    let before = fx.document(id);
    let dump = fx.dump();
    let read = fx.markdown(id);
    assert_eq!(read, DRESSED);
    let same = replace(&fx, id, &read);
    assert!(!same.written.changed, "{same:?}");
    assert_eq!(
        (same.blocks_added, same.blocks_removed, same.blocks_changed),
        (0, 0, 0)
    );
    assert_eq!(fx.document(id), before, "the widths and the colour stayed");
    assert_eq!(fx.dump(), dump, "no version, no write");
    assert_eq!(
        anchors(&fx, id),
        [
            (price, Some("Price".into())),
            (quill, Some("Quill".into()))
        ]
    );
    // The white space at the edges of a cell is not in Markdown: the same table.
    let spaced = DRESSED.replace("| Quill | 7 |", "|   Quill   |  7 |");
    assert!(!replace(&fx, id, &spaced).written.changed);
    assert_eq!(fx.document(id), before);
}

#[test]
fn a_changed_cell_keeps_the_comments_of_the_other_cells() {
    let fx = fixture();
    let (id, price, quill) = dressed(&fx);
    let before = fx.document(id);
    let item = comment(&fx, id, "Item");
    let changed = replace(&fx, id, &DRESSED.replace("| 12 |", "| 14 |"));
    assert!(changed.written.changed);
    assert_eq!(changed.blocks_changed, 1);
    assert_eq!((changed.blocks_added, changed.blocks_removed), (0, 0));
    let after = fx.document(id);
    assert_eq!(
        cells(&after, TABLE),
        [["Item", "Price"], ["Ink pot shop", "14"], ["Quill", "7"]]
    );
    // The same block, with the widths, the colour, the bold word and the link.
    assert_eq!(after.blocks()[TABLE].id(), before.blocks()[TABLE].id());
    assert_eq!(
        after.blocks()[TABLE].as_table().unwrap().widths().to_vec(),
        [700, 300]
    );
    assert_eq!(fx.markdown(id), DRESSED.replace("| 12 |", "| 14 |"));
    assert_eq!(
        anchors(&fx, id),
        [
            (item, Some("Item".into())),
            (price, Some("Price".into())),
            (quill, Some("Quill".into()))
        ]
    );
    let (_, ink) = after.blocks()[TABLE].cells().nth(2).unwrap();
    assert_eq!(
        after.blocks()[TABLE]
            .attrs_at(ink.start + "Ink ".len() + 1)
            .unwrap()
            .color,
        Some(Rgb {
            r: 200,
            g: 30,
            b: 30
        })
    );
    // A comment on the cell that changed follows what is left of its words.
    let twelve = comment(&fx, id, "14");
    replace(&fx, id, &DRESSED.replace("| 12 |", "| 15 |"));
    assert!(
        anchors(&fx, id)
            .iter()
            .any(|(id, _)| *id == twelve),
        "the thread is kept"
    );
}

#[test]
fn a_table_with_another_shape_keeps_its_widths_when_its_columns_stay() {
    let fx = fixture();
    let (id, _, _) = dressed(&fx);
    // A row more.
    replace(
        &fx,
        id,
        &DRESSED.replace("| Quill | 7 |", "| Quill | 7 |\n| Wax | 3 |"),
    );
    let after = fx.document(id);
    assert_eq!(after.blocks()[TABLE].row_count(), 4);
    let table = after.blocks()[TABLE].as_table().unwrap();
    assert!(table.widths_set());
    assert_eq!(table.widths().to_vec(), [700, 300]);
    // Another alignment, another header flag: a new table, the widths of the old one.
    replace(&fx, id, &DRESSED.replace("---: |", ":---: |"));
    let table = fx.document(id);
    let table = table.blocks()[TABLE].as_table().unwrap();
    assert_eq!(table.aligns(), [Alignment::Left, Alignment::Center]);
    assert_eq!(table.widths().to_vec(), [700, 300]);
    // No header row: written with an empty one, read as none.
    replace(
        &fx,
        id,
        "# Menu\n\nintro\n\n|  |  |\n| --- | --- |\n| Ink | 12 |\n| Quill | 7 |\n\nafter\n",
    );
    let table = fx.document(id);
    let table = table.blocks()[TABLE].as_table().unwrap();
    assert!(!table.header());
    assert_eq!(table.widths().to_vec(), [700, 300]);
}

#[test]
fn a_table_rewritten_with_another_number_of_columns_has_no_widths_set() {
    let fx = fixture();
    let (id, _, _) = dressed(&fx);
    replace(
        &fx,
        id,
        "# Menu\n\nintro\n\n| Item | Price | Stock |\n| --- | ---: | --- |\n| Ink | 12 | 4 |\n| Quill | 7 | 0 |\n\nafter\n",
    );
    let after = fx.document(id);
    let table = after.blocks()[TABLE].as_table().unwrap();
    assert_eq!(table.columns(), 3);
    assert!(!table.widths_set());
    // And fewer columns.
    let (other, _, _) = dressed(&fx);
    replace(
        &fx,
        other,
        "# Menu\n\nintro\n\n| Item |\n| --- |\n| Ink |\n| Quill |\n\nafter\n",
    );
    let after = fx.document(other);
    let table = after.blocks()[TABLE].as_table().unwrap();
    assert_eq!(table.columns(), 1);
    assert!(!table.widths_set());
}

#[test]
fn the_plain_text_an_agent_reads_of_a_table_is_the_text_it_matches() {
    let fx = fixture();
    // A cell with a line break, an empty cell, bold and a link.
    let doc = fx.create(
        None,
        "# Menu\n\n| Item | Note |\n| --- | --- |\n| **Ink** | first<br>second |\n| | [shop](https://example.com/shop) |\n",
    );
    let document = fx.document(doc.id);
    let table = document.blocks()[1].clone();
    assert_eq!(table.row_count(), 3);
    let flat = table.flat_text().into_owned();
    assert_eq!(flat, "Item\tNote\nInk\tfirst second\n\tshop");
    // What the exporter writes is the flat text, character for character.
    let read = fx.read(doc.id, TextFormat::PlainText);
    assert!(read.contains(&flat), "{read:?}");
    // And it is the text the document matches: the library's plain text has it too.
    assert!(document.plain_text().contains(&flat));
    // Every line of what an agent reads is found, and quoted back it is the place it was
    // read from: a row spans cells (marked), a cell does not.
    for line in read.lines().filter(|line| !line.is_empty()) {
        let found = find(&fx, doc.id, line);
        assert!(found.count >= 1, "{line:?} is not found");
    }
    let row = find(&fx, doc.id, "Ink\tfirst second");
    assert_eq!(row.count, 1);
    assert!(row.occurrences[0].across_cells);
    let cell = find(&fx, doc.id, "first second");
    assert_eq!(cell.count, 1);
    assert!(!cell.occurrences[0].across_cells);
    // The context of an occurrence holds no separator of the table.
    for found in [&row, &cell] {
        assert!(
            !found.occurrences[0]
                .context
                .contains(['\u{1f}', '\u{1e}']),
            "{:?}",
            found.occurrences[0].context
        );
    }
    // An edit that quotes the cell as it was read changes the cell, the line break
    // inside it included.
    let changed = edit(&fx, doc.id, "first second", "one two").unwrap();
    assert_eq!(changed.replacements, 1);
    let after = fx.document(doc.id);
    assert_eq!(
        cells(&after, 1),
        [["Item", "Note"], ["Ink", "one two"], ["", "shop"]]
    );
    assert_eq!(
        fx.read(doc.id, TextFormat::PlainText).contains("Ink\tone two"),
        true
    );
}

#[test]
fn an_empty_table_written_back_as_read_stays() {
    let fx = fixture();
    let doc = fx.create(None, "# Notes\n\nBefore.\n");
    // An empty table, as the app's Insert Table makes one and as agents' tables can be.
    change(&fx, doc.id, |ed| {
        ed.set_caret(innerword_core::Position::new(1, 0));
        assert!(ed.insert_table_sized(2, 2, false));
    });
    let before = fx.document(doc.id);
    let index = before.blocks().iter().position(Block::is_table).unwrap();
    assert!(!before.blocks()[index].has_text());
    let read = fx.markdown(doc.id);
    assert!(read.contains("|  |  |"), "{read}");
    let same = replace(&fx, doc.id, &read);
    assert!(!same.written.changed, "{same:?}");
    assert_eq!(fx.document(doc.id), before);
    // The table with a header row that is empty too: read as no header, and still there.
    let doc = fx.create(None, "# Notes\n\nBefore.\n");
    change(&fx, doc.id, |ed| {
        ed.set_caret(innerword_core::Position::new(1, 0));
        assert!(ed.insert_table_sized(3, 3, true));
    });
    let read = fx.markdown(doc.id);
    replace(&fx, doc.id, &read);
    let after = fx.document(doc.id);
    assert!(after.blocks().iter().any(Block::is_table), "{read}");
    assert_eq!(fx.markdown(doc.id), read);
}

#[test]
fn find_marks_an_occurrence_across_cells() {
    let fx = fixture();
    let (id, _, _) = dressed(&fx);
    let across = find(&fx, id, "Ink pot shop\t12");
    assert_eq!(across.count, 1);
    assert!(across.occurrences[0].across_cells, "{across:?}");
    assert!(!across.occurrences[0].across_image);
    let two = find(&fx, id, "Item\tPrice\nInk");
    assert!(two.occurrences[0].across_cells);
    // Inside a cell, and outside any table, nothing is marked.
    for text in ["pot", "Quill", "intro", "after", "Price"] {
        let found = find(&fx, id, text);
        assert_eq!(found.count, 1, "{text}");
        assert!(!found.occurrences[0].across_cells, "{text}: {found:?}");
    }
    // The edit refuses what was marked and takes what was not.
    assert!(refused(edit(&fx, id, "Ink pot shop\t12", "x")).contains("across cells"));
    edit(&fx, id, "pot", "jar").unwrap();
}

#[test]
fn find_marks_an_occurrence_into_or_out_of_a_table() {
    let fx = fixture();
    let (id, _, _) = dressed(&fx);
    let into = find(&fx, id, "intro\nIte");
    assert_eq!(into.count, 1);
    assert!(into.occurrences[0].across_cells, "{into:?}");
    let out = find(&fx, id, "7\nafter");
    assert_eq!(out.count, 1);
    assert!(out.occurrences[0].across_cells, "{out:?}");
    let around = find(&fx, id, "intro\nItem\tPrice\nInk pot shop\t12\nQuill\t7\nafter");
    assert!(around.occurrences[0].across_cells, "{around:?}");
    // The paragraphs on either side of the table, one at a time, are free.
    assert!(!find(&fx, id, "intro").occurrences[0].across_cells);
    assert!(!find(&fx, id, "after").occurrences[0].across_cells);
    // Every one of them, edited, is refused with nothing written.
    let dump = fx.dump();
    for (old, case) in [
        ("intro\nIte", "into a table"),
        ("7\nafter", "out of a table"),
    ] {
        assert!(refused(edit(&fx, id, old, "x")).contains(case), "{old}");
    }
    assert_eq!(fx.dump(), dump);
}

/// Every operation that writes the text of a document with a table in it, carried out by
/// the app and carried out by the tool alone, gives the same result and leaves the same
/// library, row by row: edits inside a cell and of a whole table, the refusals, rewrites,
/// a section, a comment in a cell, a version restored, a copy.
#[test]
fn every_operation_on_a_document_with_a_table_agrees_both_ways() {
    let direct = super::closed_fixture();
    let through = super::closed_fixture();
    let ids: Vec<DocumentId> = [&direct, &through]
        .into_iter()
        .map(|fx| {
            let (id, _, _) = dressed(fx);
            id
        })
        .collect();
    assert_eq!(direct.dump(), through.dump(), "the same start");
    let app = super::live::StandIn::open(&through);

    // What differs between the two is who made the change.
    fn same_but_for_the_app(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                map.remove("app_is_open");
                map.remove("app_takes_changes");
                map.values_mut().for_each(same_but_for_the_app);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(same_but_for_the_app),
            _ => {}
        }
    }
    type Step = (
        &'static str,
        Box<dyn Fn(&innerword_agent::Library, DocumentId) -> serde_json::Value>,
    );
    fn json<T: serde::Serialize>(result: Result<T, Error>) -> serde_json::Value {
        match result {
            Ok(done) => serde_json::to_value(done).unwrap(),
            Err(error) => serde_json::json!({"error": error.to_string(), "exit": error.exit_code()}),
        }
    }
    let edit_request = |old: &str, new: &str| EditRequest {
        document: Default::default(),
        old_text: old.into(),
        new_text: new.into(),
        write: claude(),
        ..Default::default()
    };
    let steps: Vec<Step> = vec![
        ("edit", {
            let request = edit_request("pot", "jar");
            Box::new(move |library, id| {
                json(library.edit(&EditRequest {
                    document: id.into(),
                    ..request.clone()
                }))
            })
        }),
        // Refused: across cells, into a table, out of one.
        ("edit", {
            let request = edit_request("Quill\t7", "x");
            Box::new(move |library, id| {
                json(library.edit(&EditRequest {
                    document: id.into(),
                    ..request.clone()
                }))
            })
        }),
        ("edit", {
            let request = edit_request("intro\nIte", "intro\nThi");
            Box::new(move |library, id| {
                json(library.edit(&EditRequest {
                    document: id.into(),
                    ..request.clone()
                }))
            })
        }),
        ("edit", {
            let request = edit_request("7\nafter", "7 and after");
            Box::new(move |library, id| {
                json(library.edit(&EditRequest {
                    document: id.into(),
                    ..request.clone()
                }))
            })
        }),
        ("edit", {
            let request = edit_request(
                "| Item | Price |\n| --- | ---: |\n| **Ink** jar [shop](https://example.com/shop) | 12 |\n| Quill | 7 |",
                "| Item | Price | Stock |\n| --- | ---: | --- |\n| Ink | 12 | 4 |\n| Quill | 7 | 0 |",
            );
            Box::new(move |library, id| {
                json(library.edit(&EditRequest {
                    document: id.into(),
                    ..request.clone()
                }))
            })
        }),
        // Inside one cell, with a tab and a line break in the new text: the cell takes it.
        ("edit", {
            let request = EditRequest {
                literal: true,
                ..edit_request("Quill", "Quill\tpen\nnib")
            };
            Box::new(move |library, id| {
                json(library.edit(&EditRequest {
                    document: id.into(),
                    ..request.clone()
                }))
            })
        }),
        ("insert", Box::new(|library, id| {
            json(library.insert(&InsertRequest {
                document: id.into(),
                markdown: "| A | B |\n| :-: | --- |\n| a<br>b | `c` |".into(),
                write: claude(),
                ..Default::default()
            }))
        })),
        ("add_comment", Box::new(|library, id| {
            json(library.add_comment(&AddCommentRequest {
                document: id.into(),
                quote: "Stock".into(),
                body: "Count again.".into(),
                write: claude(),
                ..Default::default()
            }))
        })),
        ("replace_section", Box::new(|library, id| {
            json(library.replace_section(&ReplaceSectionRequest {
                document: id.into(),
                heading: "Menu".into(),
                markdown: "intro\n\n| Item | Price |\n| --- | ---: |\n| Ink | 12 |\n\nafter\n".into(),
                write: claude(),
                ..Default::default()
            }))
        })),
        ("replace_document", Box::new(|library, id| {
            json(library.replace_document(&ReplaceDocumentRequest {
                document: id.into(),
                markdown: "# Menu\n\nintro\n\n| Item | Price |\n| --- | ---: |\n| Ink | 13 |\n\nafter\n".into(),
                write: claude(),
                ..Default::default()
            }))
        })),
        // A row more: the table is edited in place.
        ("replace_document", Box::new(|library, id| {
            json(library.replace_document(&ReplaceDocumentRequest {
                document: id.into(),
                markdown: "# Menu\n\nintro\n\n| Item | Price |\n| --- | ---: |\n| Ink | 13 |\n| Wax | 3 |\n\nafter\n".into(),
                write: claude(),
                ..Default::default()
            }))
        })),
        ("restore_version", Box::new(|library, id| {
            let versions = library
                .versions(&ListVersionsRequest {
                    document: id.into(),
                })
                .unwrap()
                .versions;
            let oldest = versions.last().unwrap().id;
            json(library.restore_version(&RestoreVersionRequest {
                version: oldest.0,
                document: Some(id.into()),
                write: claude(),
            }))
        })),
        ("duplicate_document", Box::new(|library, id| {
            json(library.duplicate_document(&DuplicateDocumentRequest {
                document: id.into(),
                write: claude(),
                ..Default::default()
            }))
        })),
    ];
    let mut refused_steps = Vec::new();
    for (number, (name, run)) in steps.iter().enumerate() {
        direct.clock.advance_ms(1000);
        through.clock.advance_ms(1000);
        let mut written = run(&direct.library, ids[0]);
        app.names();
        let mut carried_out = run(&through.library, ids[1]);
        same_but_for_the_app(&mut written);
        same_but_for_the_app(&mut carried_out);
        assert_eq!(carried_out, written, "step {number} ({name}): the results differ");
        if written.get("error").is_some() {
            refused_steps.push(number);
        }
        // A refusal comes from the app too: it was asked, and wrote nothing.
        assert_eq!(
            app.changes(),
            [*name],
            "step {number} ({name}): the app was asked for exactly this"
        );
        assert_eq!(
            through.dump(),
            direct.dump(),
            "step {number} ({name}): the two libraries differ"
        );
    }
    assert!(through.library.app_is_open());
    assert_eq!(
        refused_steps,
        [1, 2, 3],
        "the three edits across cells, into a table and out of one were refused, nothing else"
    );
    // What is read is the same too, in every format.
    for format in [TextFormat::Markdown, TextFormat::PlainText, TextFormat::Json] {
        assert_eq!(
            through.read(ids[1], format),
            direct.read(ids[0], format),
            "{format:?}"
        );
    }
    assert!(direct.markdown(ids[0]).contains("| Item | Price |"));
}

/// What `find` marks as one an edit refuses is still a place a comment can be on: the
/// thread is anchored cell by cell, and what the comment list says it is on is the text
/// of the cells with an ellipsis between them.
#[test]
fn a_comment_can_be_added_across_cells_and_into_a_table() {
    let fx = fixture();
    let (id, price, quill) = dressed(&fx);
    let across = fx
        .library
        .add_comment(&AddCommentRequest {
            document: id.into(),
            quote: "Item\tPrice".into(),
            body: "Both words.".into(),
            write: claude(),
            ..Default::default()
        })
        .unwrap()
        .thread
        .id;
    let out = fx
        .library
        .add_comment(&AddCommentRequest {
            document: id.into(),
            quote: "7\nafter".into(),
            body: "Past the table.".into(),
            write: claude(),
            ..Default::default()
        })
        .unwrap()
        .thread
        .id;
    assert_eq!(
        anchors(&fx, id),
        [
            (across, Some("Item \u{2026} Price".into())),
            (price, Some("Price".into())),
            (quill, Some("Quill".into())),
            (out, Some("Quill \u{2026} 7\nafter".into())),
        ]
    );
    // The text itself is as it was.
    assert_eq!(fx.markdown(id), DRESSED);
}

/// A table of goods with nothing on it but its words.
const GOODS: &str = "| Item | Price |\n| --- | --- |\n| Ink | 12 |\n| Quill | 7 |\n";

fn edit_with(
    fx: &Fixture,
    id: DocumentId,
    old: &str,
    new: &str,
    literal: bool,
    dry_run: bool,
) -> Result<ContentChanged, Error> {
    fx.library.edit(&EditRequest {
        document: id.into(),
        old_text: old.into(),
        new_text: new.into(),
        literal,
        write: innerword_agent::WriteOptions {
            dry_run,
            ..claude()
        },
        ..Default::default()
    })
}

/// New text with a tab and a line break, several paragraphs or a line break at an end,
/// for a place inside a cell: it goes into that cell (a tab as a space, a line break as a
/// line break in the cell), and never into the cells beside or below it. Before the fix a
/// paste read the tab as cells and filled the grid from the cell on, over "12", "Quill"
/// and "7", or added a column.
#[test]
fn an_edit_inside_a_cell_never_reaches_the_cells_beside_it() {
    let fx = fixture();
    for (new, literal, cell) in [
        ("A\tB\nC\tD", true, "A B\nC D"),
        ("A\tB\n\nmore", false, "A B\nmore"),
        // A line break at an end of a text that replaces the whole cell is no line
        // break, as one at an end of a text that replaces whole blocks is none outside a
        // table.
        ("X\tY\tZ\n", false, "X Y Z"),
        ("X\tY\tZ\n", true, "X Y Z"),
        ("\nfoo", false, "foo"),
        ("one\ttwo", true, "one two"),
        ("one\ttwo", false, "one two"),
        ("# Big\n\n- a\n- b", false, "Big\na\nb"),
    ] {
        let doc = fx.create(None, GOODS);
        let block = fx
            .document(doc.id)
            .blocks()
            .iter()
            .position(Block::is_table)
            .unwrap();
        // A dry run says what the real run does: one block changed, nothing added.
        let dry = edit_with(&fx, doc.id, "Ink", new, literal, true).unwrap();
        assert_eq!(
            (dry.blocks_added, dry.blocks_removed, dry.blocks_changed),
            (0, 0, 1),
            "{new:?}"
        );
        let changed = edit_with(&fx, doc.id, "Ink", new, literal, false).unwrap();
        assert_eq!(changed.replacements, 1, "{new:?}");
        assert_eq!(
            (changed.blocks_added, changed.blocks_removed, changed.blocks_changed),
            (0, 0, 1),
            "{new:?}"
        );
        let after = fx.document(doc.id);
        assert_eq!(after.block_count(), 1, "{new:?}");
        assert_eq!(
            cells(&after, block),
            [
                vec!["Item".to_string(), "Price".to_string()],
                vec![cell.to_string(), "12".to_string()],
                vec!["Quill".to_string(), "7".to_string()],
            ],
            "{new:?} (literal: {literal})"
        );
        assert_eq!(after.blocks()[block].column_count(), 2);
    }
    // In the middle of a cell a line break at an end of the new text is a line break in
    // the cell, between the new text and the cell's own words.
    for (old, new, cell) in [
        ("pot", "\njar", "Ink \njar"),
        ("Ink", "Dye\n", "Dye\n pot"),
        // (White space before a line break at the end is Markdown's, and not kept.)
        ("Ink", "Dye\t\n", "Dye\n pot"),
        ("Ink", "Dye\tand\n", "Dye and\n pot"),
    ] {
        let doc = fx.create(None, "| Item | Price |\n| --- | --- |\n| Ink pot | 12 |\n");
        edit(&fx, doc.id, old, new).unwrap();
        assert_eq!(
            cells(&fx.document(doc.id), 0),
            [["Item", "Price"], [cell, "12"]],
            "{old:?} -> {new:?}"
        );
    }
    // A picture or a divider has no place in a cell: refused, nothing written.
    let doc = fx.create(None, GOODS);
    let before = fx.dump();
    let message = refused(edit(&fx, doc.id, "Ink", "a\n\n---\n\nb"));
    assert!(message.contains("cannot go into a cell"), "{message}");
    assert_eq!(fx.dump(), before);
}

/// A row added or removed (with `set`, `replace-section` or a whole-table edit) is a row
/// added to or removed from the table in place: the rows that stay keep their comments,
/// their colours and the widths of the table, as the skill says.
#[test]
fn a_row_added_or_removed_keeps_the_comments_of_the_other_rows() {
    let fx = fixture();
    let (id, price, quill) = dressed(&fx);
    let before = fx.document(id);
    let ink = comment(&fx, id, "pot");
    let colour = Rgb {
        r: 200,
        g: 30,
        b: 30,
    };
    let pot_colour = |document: &Document| {
        let table = &document.blocks()[TABLE];
        let (_, cell) = table
            .cells()
            .find(|(_, range)| table.text()[range.clone()].starts_with("Ink"))
            .unwrap();
        table.attrs_at(cell.start + "Ink ".len() + 1).unwrap().color
    };
    let all_anchored = |fx: &Fixture| {
        assert_eq!(
            anchors(fx, id),
            [
                (price, Some("Price".into())),
                (ink, Some("pot".into())),
                (quill, Some("Quill".into())),
            ]
        );
    };

    // A row at the end, with `set`.
    let added = DRESSED.replace("| Quill | 7 |", "| Quill | 7 |\n| Wax | 3 |");
    let changed = replace(&fx, id, &added);
    assert!(changed.warnings.is_empty(), "{:?}", changed.warnings);
    assert_eq!(
        (changed.blocks_added, changed.blocks_removed, changed.blocks_changed),
        (0, 0, 1)
    );
    let after = fx.document(id);
    assert_eq!(
        cells(&after, TABLE),
        [["Item", "Price"], ["Ink pot shop", "12"], ["Quill", "7"], ["Wax", "3"]]
    );
    assert_eq!(after.blocks()[TABLE].id(), before.blocks()[TABLE].id());
    assert_eq!(
        after.blocks()[TABLE].as_table().unwrap().widths().to_vec(),
        [700, 300]
    );
    assert_eq!(pot_colour(&after), Some(colour));
    assert_eq!(fx.markdown(id), added);
    all_anchored(&fx);

    // A row in the middle, with a whole-table edit.
    let old = "| Item | Price |\n| --- | ---: |\n| **Ink** pot [shop](https://example.com/shop) | 12 |\n| Quill | 7 |\n| Wax | 3 |";
    let new = "| Item | Price |\n| --- | ---: |\n| **Ink** pot [shop](https://example.com/shop) | 12 |\n| Sand | 1 |\n| Quill | 7 |\n| Wax | 3 |";
    edit(&fx, id, old, new).unwrap();
    assert_eq!(
        cells(&fx.document(id), TABLE),
        [
            ["Item", "Price"],
            ["Ink pot shop", "12"],
            ["Sand", "1"],
            ["Quill", "7"],
            ["Wax", "3"]
        ]
    );
    all_anchored(&fx);

    // Rows removed, with `replace-section`.
    let removed = fx
        .library
        .replace_section(&ReplaceSectionRequest {
            document: id.into(),
            heading: "Menu".into(),
            markdown: "intro\n\n| Item | Price |\n| --- | ---: |\n| **Ink** pot [shop](https://example.com/shop) | 12 |\n| Quill | 7 |\n\nafter\n".into(),
            write: claude(),
            ..Default::default()
        })
        .unwrap();
    assert!(removed.written.changed);
    let after = fx.document(id);
    assert_eq!(
        cells(&after, TABLE),
        [["Item", "Price"], ["Ink pot shop", "12"], ["Quill", "7"]]
    );
    assert_eq!(after.blocks()[TABLE].id(), before.blocks()[TABLE].id());
    assert_eq!(pot_colour(&after), Some(colour));
    assert_eq!(fx.markdown(id), DRESSED);
    all_anchored(&fx);

    // A row changed and one removed: the row that changed is edited in place, and the
    // comment on its word that stayed stays.
    replace(&fx, id, &DRESSED.replace("| Quill | 7 |\n", "").replace("| 12 |", "| 13 |"));
    let after = fx.document(id);
    assert_eq!(cells(&after, TABLE), [["Item", "Price"], ["Ink pot shop", "13"]]);
    assert_eq!(pot_colour(&after), Some(colour));
    let kept: Vec<_> = anchors(&fx, id);
    assert!(kept.contains(&(price, Some("Price".into()))), "{kept:?}");
    assert!(kept.contains(&(ink, Some("pot".into()))), "{kept:?}");
}

/// The whole-table exception holds for a table of one column with an empty first or last
/// row: its flat text begins or ends with a line break, which is a row and not the edge of
/// the text.
#[test]
fn a_whole_table_of_one_column_with_an_empty_row_is_replaced() {
    let fx = fixture();
    for (markdown, rows) in [
        ("intro\n\n| Item |\n| --- |\n| Ink |\n|  |\n\nafter\n", 3),
        ("intro\n\n|  |\n| --- |\n|  |\n| Ink |\n\nafter\n", 2),
    ] {
        let doc = fx.create(None, markdown);
        let document = fx.document(doc.id);
        let index = document.blocks().iter().position(Block::is_table).unwrap();
        assert_eq!(document.blocks()[index].row_count(), rows, "{markdown}");
        // The table as the agent reads it.
        let read = fx.markdown(doc.id);
        let start = read.find('|').unwrap();
        let end = read.rfind('|').unwrap() + 1;
        let old = &read[start..end];
        let found = find(&fx, doc.id, old);
        assert_eq!(found.count, 1, "{old:?}");
        assert!(!found.occurrences[0].across_cells, "{old:?}");
        let changed = edit(&fx, doc.id, old, "| A | B |\n| --- | --- |\n| 1 | 2 |").unwrap();
        assert_eq!(changed.replacements, 1);
        let after = fx.document(doc.id);
        assert_eq!(cells(&after, index), [["A", "B"], ["1", "2"]], "{old:?}");
        assert_eq!(after.block_count(), document.block_count());
        assert_eq!(after.blocks()[0], document.blocks()[0]);
        assert_eq!(after.blocks()[index + 1], document.blocks()[index + 1]);
    }
}

/// An old table that went and a new one with other words that came in its place are two
/// tables: the new one does not take the widths of the old one because it has as many
/// columns. A table that keeps its words and changes an alignment keeps them.
#[test]
fn a_table_with_other_words_in_place_of_another_has_equal_columns() {
    let fx = fixture();
    let (id, _, _) = dressed(&fx);
    replace(
        &fx,
        id,
        "# Menu\n\nintro\n\n| Town | River |\n| :---: | --- |\n| Lyon | Rhone |\n| Basel | Rhine |\n\nafter\n",
    );
    let after = fx.document(id);
    let table = after.blocks()[TABLE].as_table().unwrap();
    assert_eq!(table.columns(), 2);
    assert!(!table.widths_set(), "{:?}", table.widths());
    // Its own words with another alignment keep what the writer gave it since.
    change(&fx, id, |ed| {
        ed.set_column_widths(TABLE, Some(&[600, 400]));
    });
    replace(
        &fx,
        id,
        "# Menu\n\nintro\n\n| Town | River |\n| --- | ---: |\n| Lyon | Rhone |\n| Basel | Rhine |\n\nafter\n",
    );
    let after = fx.document(id);
    let table = after.blocks()[TABLE].as_table().unwrap();
    assert_eq!(table.aligns(), [Alignment::Left, Alignment::Right]);
    assert_eq!(table.widths().to_vec(), [600, 400]);
}

/// xorshift64*, as in `innerword-core`'s `tests/random.rs`: small, deterministic, good
/// enough to make documents.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

const WORDS: [&str; 12] = [
    "ink", "quill", "paper", "wax", "seal", "lamp", "desk", "book", "Ink", "12", "7", "river",
];

/// A few words, some of them formatted as Markdown says it.
fn random_words(rng: &mut Rng, at_least: usize) -> String {
    let count = at_least + rng.below(4);
    let mut words: Vec<String> = Vec::new();
    for _ in 0..count {
        // Now and then a word of its own, which a comment can quote.
        let own = format!("w{:x}", rng.next() % 0xffff);
        let word = if rng.chance(25) {
            own.as_str()
        } else {
            WORDS[rng.below(WORDS.len())]
        };
        words.push(match rng.below(8) {
            0 => format!("**{word}**"),
            1 => format!("*{word}*"),
            2 => format!("`{word}`"),
            3 => format!("[{word}](https://example.com/{word})"),
            _ => word.to_string(),
        });
    }
    words.join(" ")
}

/// A GitHub table: 1 to 4 columns, 1 to 5 rows of cells, some empty, some with a line
/// break, a header row or none, any alignments.
fn random_table(rng: &mut Rng) -> String {
    let columns = 1 + rng.below(4);
    let rows = 1 + rng.below(5);
    let header = rng.chance(70);
    let cell = |rng: &mut Rng| -> String {
        match rng.below(6) {
            0 => String::new(),
            1 => format!("{}<br>{}", random_words(rng, 1), random_words(rng, 1)),
            _ => random_words(rng, 1),
        }
    };
    let line = |cells: Vec<String>| format!("| {} |", cells.join(" | "));
    let mut out = Vec::new();
    out.push(line(
        (0..columns)
            .map(|_| if header { random_words(rng, 1) } else { String::new() })
            .collect(),
    ));
    out.push(line(
        (0..columns)
            .map(|_| ["---", ":---", ":---:", "---:"][rng.below(4)].to_string())
            .collect(),
    ));
    for _ in 0..rows {
        out.push(line((0..columns).map(|_| cell(rng)).collect()));
    }
    out.join("\n")
}

fn random_document(rng: &mut Rng) -> String {
    let mut blocks = vec!["# Notes".to_string()];
    for _ in 0..2 + rng.below(6) {
        blocks.push(match rng.below(6) {
            0 | 1 => random_table(rng),
            2 => format!("## {}", random_words(rng, 1)),
            3 => format!("- {}\n- {}", random_words(rng, 1), random_words(rng, 1)),
            4 => format!("> {}", random_words(rng, 2)),
            _ => random_words(rng, 3),
        });
    }
    blocks.join("\n\n") + "\n"
}

/// The property of risk 6: the Markdown an agent reads of a document, written back with
/// `set`, changes nothing, whatever tables it holds (empty cells, line breaks in cells,
/// no header row, alignments, formatting, the widths a writer set, a colour, a comment in
/// a cell): no version, no write, the same document.
#[test]
fn writing_a_documents_own_markdown_back_changes_nothing() {
    let fx = fixture();
    let mut rng = Rng(0x7AB1_E5DE_C0DE_0001);
    let (mut with_tables, mut with_widths, mut with_comments) = (0, 0, 0);
    for round in 0..40 {
        let markdown = random_document(&mut rng);
        let doc = fx.create(None, &markdown);
        let document = fx.document(doc.id);
        // What a writer adds that Markdown does not say: widths on a table, a colour on
        // the first word of a cell, a comment.
        let tables: Vec<usize> = document
            .blocks()
            .iter()
            .enumerate()
            .filter(|(_, block)| block.is_table())
            .map(|(index, _)| index)
            .collect();
        if let Some(&table) = tables.first() {
            with_tables += 1;
            let columns = document.blocks()[table].column_count() as u16;
            if columns > 1 {
                with_widths += 1;
            }
            let mut widths: Vec<u16> = (0..columns).map(|_| 1000 / columns).collect();
            widths[0] += 1000 - widths.iter().sum::<u16>();
            let painted = rng.chance(50);
            change(&fx, doc.id, |ed| {
                if columns > 1 {
                    ed.set_column_widths(table, Some(&widths));
                }
                let block = ed.document().blocks()[table].clone();
                if painted
                    && let Some((_, range)) = block.cells().find(|(_, range)| !range.is_empty())
                {
                    ed.select_range(TextRange::in_block(table, range.start, range.end));
                    ed.set_text_color(Some(Rgb { r: 10, g: 120, b: 40 }));
                }
            });
        }
        let quoted = fx
            .document(doc.id)
            .blocks()
            .iter()
            .filter(|block| block.is_table())
            .flat_map(|block| {
                block
                    .cells()
                    .flat_map(|(_, range)| {
                        block.text()[range]
                            .split_whitespace()
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>()
            })
            .find(|word| word.starts_with('w') && find(&fx, doc.id, word).count == 1);
        if let Some(word) = &quoted {
            comment(&fx, doc.id, word);
            with_comments += 1;
        }
        let before = fx.document(doc.id);
        let threads = anchors(&fx, doc.id);
        let dump = fx.dump();
        let read = fx.markdown(doc.id);
        let same = replace(&fx, doc.id, &read);
        assert!(
            !same.written.changed,
            "round {round}: written back, it changed:\n{read}\n{same:?}"
        );
        assert_eq!(fx.document(doc.id), before, "round {round}:\n{read}");
        assert_eq!(anchors(&fx, doc.id), threads, "round {round}");
        assert_eq!(fx.dump(), dump, "round {round}: no version, no write");
    }
    // The documents were what the property is about.
    assert!(
        with_tables >= 25 && with_widths >= 10 && with_comments >= 10,
        "tables {with_tables}, widths {with_widths}, comments {with_comments}"
    );
}
