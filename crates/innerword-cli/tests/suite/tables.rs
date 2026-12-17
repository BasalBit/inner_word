//! Tables in the text, through the built tool: how a table reads in the three formats, and
//! what `edit` and `find` say about one (`docs/tables-design.md`, 6.6).

use serde_json::json;

use super::harness::Sandbox;

/// A paragraph, a table with a cell that holds a line break and an empty one, a paragraph.
const MENU: &str = "# Menu\n\nintro\n\n| Item | Note | Price |\n| --- | :---: | ---: |\n| **Ink** | first<br>second | 12 |\n| | [shop](https://example.com/shop) | 7 |\n\nafter\n";

fn menu() -> Sandbox {
    let sandbox = Sandbox::new();
    assert_eq!(sandbox.create("Menu", None, MENU), "doc:1");
    sandbox
}

#[test]
fn the_built_tools_get_of_a_table_in_its_three_formats() {
    let sandbox = menu();

    // Markdown: a GitHub table, with the alignments, the empty cell and the line break.
    let markdown = sandbox.ok(&["get", "doc:1"]);
    assert!(
        markdown.contains(
            "| Item | Note | Price |\n| --- | :---: | ---: |\n| **Ink** | first<br>second | 12 |\n|  | [shop](https://example.com/shop) | 7 |"
        ),
        "{markdown}"
    );

    // Plain text: a row is a line, a cell edge a tab, a line break in a cell a space.
    let text = sandbox.ok(&["get", "doc:1", "--format", "text"]);
    assert!(
        text.contains("Item\tNote\tPrice\nInk\tfirst second\t12\n\tshop\t7\n"),
        "{text:?}"
    );
    assert!(!text.contains(['\u{1f}', '\u{1e}']), "{text:?}");

    // JSON: the stored document, where the widths and the table's shape are.
    let stored = sandbox.ok(&["get", "doc:1", "--format", "json"]);
    let document: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(document["version"], 3);
    let table = document["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|block| block["type"] == "table")
        .expect("a table block");
    assert_eq!(table["header"], true);
    assert_eq!(table["columns"].as_array().unwrap().len(), 3);
    assert_eq!(table["columns"][1]["align"], "center");
    assert_eq!(table["columns"][2]["align"], "right");
    assert_eq!(table["rows"].as_array().unwrap().len(), 3);
    assert_eq!(table["rows"][1][1]["text"], "first\nsecond");
    assert!(
        !stored.contains(['\u{1f}', '\u{1e}']),
        "no separator reaches a file"
    );
    // And the same through --json, which wraps the text.
    let wrapped = sandbox.json(&["get", "doc:1", "--format", "text"]);
    assert_eq!(
        wrapped["content"],
        text.trim_end_matches('\n').to_string() + "\n"
    );
}

#[test]
fn edit_and_find_treat_a_table_as_cells() {
    let sandbox = menu();
    // Found across cells: marked, and refused with exit code 2 and what to do.
    let found = sandbox.ok(&["find", "doc:1", "Ink\tfirst second"]);
    assert!(found.contains("runs across cells of a table"), "{found}");
    let json = sandbox.json(&["find", "doc:1", "Ink\tfirst second"]);
    assert_eq!(json["occurrences"][0]["across_cells"], true);
    let before = sandbox.ok(&["get", "doc:1", "--format", "json"]);
    let message = sandbox.fail(
        &["edit", "doc:1", "--old", "Ink\tfirst second", "--new", "x"],
        2,
    );
    assert!(
        message.contains("runs across cells of a table"),
        "{message}"
    );
    assert!(
        message.contains("give the whole table as Markdown"),
        "{message}"
    );
    let message = sandbox.fail(&["edit", "doc:1", "--old", "intro\nIte", "--new", "x"], 2);
    assert!(message.contains("runs into a table"), "{message}");
    let message = sandbox.fail(&["edit", "doc:1", "--old", "7\nafter", "--new", "x"], 2);
    assert!(message.contains("runs out of a table"), "{message}");
    assert_eq!(sandbox.ok(&["get", "doc:1", "--format", "json"]), before);
    assert!(
        sandbox
            .ok(&["history", "doc:1"])
            .starts_with("No versions are kept of"),
        "no version was kept"
    );

    // A cell, quoted as it reads, is edited: the line break inside it too.
    let changed = sandbox.ok(&["edit", "doc:1", "--old", "first second", "--new", "one two"]);
    assert!(
        changed.contains("1 replacement") || changed.contains("Replaced"),
        "{changed}"
    );
    let text = sandbox.ok(&["get", "doc:1", "--format", "text"]);
    assert!(text.contains("Ink\tone two\t12"), "{text:?}");
    // And the table as a whole, given as Markdown, is replaced by another.
    sandbox.ok(&[
        "edit",
        "doc:1",
        "--old",
        "| Item | Note | Price |\n| --- | :---: | ---: |\n| **Ink** | one two | 12 |\n| | [shop](https://example.com/shop) | 7 |",
        "--new",
        "| Item | Price |\n| --- | ---: |\n| Ink | 12 |",
    ]);
    let text = sandbox.ok(&["get", "doc:1", "--format", "text"]);
    assert!(text.contains("Item\tPrice\nInk\t12\n"), "{text:?}");
    assert!(!text.contains("shop"), "{text:?}");
}

/// What the check of tables found with the built tool, run again with it: a line break
/// inside a cell quoted as `<br>` is found and kept, and quoted as the plain text reads it
/// (a space) it stays where the space stays; a whole table replaced by white space goes and
/// the tool does not panic; a table of 1000 rows rewritten keeps every row.
#[test]
fn the_built_tool_keeps_a_cells_line_break_and_every_row_of_a_long_table() {
    let sandbox = menu();
    sandbox.ok(&[
        "edit",
        "doc:1",
        "--old",
        "first<br>second",
        "--new",
        "first<br>third",
    ]);
    assert!(
        sandbox
            .ok(&["get", "doc:1"])
            .contains("| **Ink** | first<br>third | 12 |")
    );
    sandbox.ok(&[
        "edit",
        "doc:1",
        "--old",
        "first third",
        "--new",
        "first fourth",
    ]);
    let markdown = sandbox.ok(&["get", "doc:1"]);
    assert!(
        markdown.contains("| **Ink** | first<br>fourth | 12 |"),
        "{markdown}"
    );

    // The whole table, as `get` gives it, replaced by three spaces: it goes.
    let start = markdown.find("| Item").unwrap();
    let end = markdown.rfind("| 7 |").unwrap() + "| 7 |".len();
    let old = sandbox.work().join("table.md");
    std::fs::write(&old, &markdown[start..end]).unwrap();
    let run = sandbox.run(&[
        "edit",
        "doc:1",
        "--old-file",
        old.to_str().unwrap(),
        "--new",
        "   ",
    ]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    let text = sandbox.ok(&["get", "doc:1", "--format", "text"]);
    assert!(!text.contains("Item"), "{text:?}");
    assert!(text.ends_with("intro\n\nafter\n"), "{text:?}");

    // A header and 999 rows, rewritten without the first row and with one more before the
    // last: 1000 rows before and after, and the last row is still there.
    let rows = |skip: Option<usize>, extra: Option<usize>| {
        let mut out = String::from("# Long\n\n| Key | Value |\n| --- | --- |\n");
        for n in 1..=999 {
            if Some(n) == extra {
                out.push_str("| X | x |\n");
            }
            if Some(n) != skip {
                out.push_str(&format!("| r{n} | v{n} |\n"));
            }
        }
        out
    };
    let long = sandbox.work().join("long.md");
    std::fs::write(&long, rows(None, None)).unwrap();
    let created = sandbox.json(&["create", "Long", "--file", long.to_str().unwrap()]);
    let id = created["document"]["id"].as_u64().unwrap().to_string();
    let reference = format!("doc:{id}");
    let wanted = rows(Some(1), Some(999));
    std::fs::write(&long, &wanted).unwrap();
    let dry = sandbox.json(&[
        "set",
        &reference,
        "--file",
        long.to_str().unwrap(),
        "--dry-run",
    ]);
    assert_eq!(dry["words_before"], dry["words_after"], "{dry}");
    let set = sandbox.json(&["set", &reference, "--file", long.to_str().unwrap()]);
    assert_eq!(set["words_before"], set["words_after"], "{set}");
    assert_eq!(set["blocks_changed"], 1, "{set}");
    let text = sandbox.ok(&["get", &reference, "--format", "text"]);
    assert!(text.contains("r998\tv998\nX\tx\nr999\tv999"), "{text}");
    assert!(!text.contains("r1\t"), "{text}");
    assert_eq!(
        sandbox.ok(&["get", &reference]).trim_end(),
        wanted.trim_end()
    );
}

#[test]
fn the_server_says_the_same_of_a_table() {
    let sandbox = menu();
    let mut client = sandbox.mcp();
    client.initialize("2025-06-18", "tables");
    let (text, data) = client.call_ok(
        "find_in_document",
        json!({ "document": "doc:1", "text": "Ink\tfirst second" }),
    );
    assert!(text.contains("runs across cells of a table"), "{text}");
    assert_eq!(data["occurrences"][0]["across_cells"], true);
    let (message, error) = client.call_error(
        "edit_document",
        json!({ "document": "doc:1", "old_text": "Ink\tfirst second", "new_text": "x" }),
    );
    assert!(
        message.contains("runs across cells of a table"),
        "{message}"
    );
    assert_eq!(error["code"], "invalid");
    let (text, _) = client.call_ok(
        "read_document",
        json!({ "document": "doc:1", "format": "text" }),
    );
    assert!(text.contains("Ink\tfirst second\t12"), "{text:?}");
    client.close();
}

/// The same commands on a document with a table, run by the tool alone and run while an
/// app has the library open (the app carries them out): the same text after each, the same
/// refusals with the same exit codes, and the app was asked for each change.
#[test]
fn a_document_with_a_table_is_changed_by_the_app_as_the_tool_changes_it() {
    let direct = menu();
    let through = menu();
    let app = through.open_the_app();
    app.served();
    let more = "| Item | Price |\n| --- | ---: |\n| Wax | 3 |";
    let rewritten = MENU.replace("| 7 |", "| 8 |");
    let steps: Vec<(Vec<&str>, i32)> = vec![
        (
            vec!["edit", "doc:1", "--old", "first second", "--new", "one two"],
            0,
        ),
        // Refused alike: across cells, into a table, out of one.
        (
            vec!["edit", "doc:1", "--old", "Ink\tone two", "--new", "x"],
            2,
        ),
        (
            vec!["edit", "doc:1", "--old", "intro\nIte", "--new", "x"],
            2,
        ),
        (vec!["edit", "doc:1", "--old", "7\nafter", "--new", "x"], 2),
        (vec!["append", "doc:1", "--content", more], 0),
        (vec!["set", "doc:1", "--content", &rewritten], 0),
        (
            vec![
                "comment",
                "add",
                "doc:1",
                "--quote",
                "Ink",
                "--body",
                "Which ink?",
            ],
            0,
        ),
    ];
    let mut changes = Vec::new();
    for (args, code) in &steps {
        let run = |sandbox: &Sandbox| {
            let run = sandbox.run(args);
            assert_eq!(run.code, *code, "{args:?}: {}{}", run.stdout, run.stderr);
            (run.code, run.stderr.clone())
        };
        let (_, said) = run(&direct);
        let (_, said_through) = run(&through);
        assert_eq!(said_through, said, "{args:?}: the words of a refusal");
        // Everything but the time a comment was written, which is the clock's.
        let untimed = |text: String| {
            let mut out = String::new();
            let mut rest = text.as_str();
            while let Some(at) = rest.find(",\"created\":") {
                out.push_str(&rest[..at]);
                let digits = rest[at + 11..]
                    .bytes()
                    .take_while(u8::is_ascii_digit)
                    .count();
                rest = &rest[at + 11 + digits..];
            }
            out.push_str(rest);
            out
        };
        for format in ["json", "text", "markdown"] {
            assert_eq!(
                untimed(through.ok(&["get", "doc:1", "--format", format])),
                untimed(direct.ok(&["get", "doc:1", "--format", format])),
                "{args:?} as {format}"
            );
        }
        changes.extend(app.changes());
    }
    // Every command reached the app, the refused ones included: it said no itself.
    assert_eq!(
        changes,
        [
            "edit",
            "edit",
            "edit",
            "edit",
            "insert",
            "replace_document",
            "add_comment"
        ]
    );
    let text = through.ok(&["get", "doc:1", "--format", "text"]);
    // The last rewrite brought the whole text back to the first one but for a price.
    assert!(text.contains("Ink\tfirst second\t12"), "{text:?}");
    assert!(text.contains("\tshop\t8"), "{text:?}");
    assert!(!text.contains("Wax"), "{text:?}");
}
