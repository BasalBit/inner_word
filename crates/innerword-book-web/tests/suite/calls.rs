//! What the app asks the page, and how its answers are read.

use innerword_book_web::bridge::{Message, Tab, Tool};
use innerword_book_web::calls::{
    Bookmarked, Call, Changed, Chosen, FindAnswer, MarkKind, Marked, Turn, Went, ZoomTo, Zoomed,
    answer, collected, done,
};
use innerword_book_web::settings::Color;
use innerword_book_web::{Settings, Theme};

fn uid() -> String {
    "0123456789abcdef0123456789abcdef".to_string()
}

fn one_of_each() -> Vec<(Call, &'static str)> {
    vec![
        (Call::Collect, "{}"),
        (
            Call::Go {
                place: r#"{"page":3,"y":0.5,"fraction":0.2}"#.into(),
            },
            r#"{"place":{"page":3,"y":0.5,"fraction":0.2}}"#,
        ),
        (Call::Turn(Turn::Next), r#"{"by":1}"#),
        (Call::Turn(Turn::Previous), r#"{"by":-1}"#),
        (Call::Turn(Turn::Left), r#"{"to":"left"}"#),
        (Call::Turn(Turn::Right), r#"{"to":"right"}"#),
        (Call::Back, "{}"),
        (Call::Furthest, "{}"),
        (Call::Tool(Tool::Pencil), r#"{"name":"pencil"}"#),
        (Call::Color(Color::Green), r#"{"name":"green"}"#),
        (Call::NoteHere, "{}"),
        (Call::Bookmark, "{}"),
        (
            Call::Mark {
                kind: MarkKind::Highlight,
                color: None,
            },
            r#"{"kind":"highlight"}"#,
        ),
        (
            Call::Mark {
                kind: MarkKind::Underline,
                color: Some(Color::Blue),
            },
            r#"{"kind":"underline","color":"blue"}"#,
        ),
        (Call::Undo, "{}"),
        (Call::Redo, "{}"),
        (Call::Zoom(ZoomTo::In), r#"{"to":"in"}"#),
        (Call::Zoom(ZoomTo::Out), r#"{"to":"out"}"#),
        (Call::Zoom(ZoomTo::Actual), r#"{"to":"actual"}"#),
        (Call::Zoom(ZoomTo::Width), r#"{"to":"width"}"#),
        (Call::Zoom(ZoomTo::Page), r#"{"to":"page"}"#),
        (Call::Zoom(ZoomTo::Percent(150)), r#"{"percent":150}"#),
        (
            Call::Find {
                query: "\"); alert(1); (\"".into(),
                backwards: true,
                case: false,
            },
            r#"{"query":"\"); alert(1); (\"","next":-1,"case":false}"#,
        ),
        (Call::Side(Some(Tab::Bookmarks)), r#"{"tab":"bookmarks"}"#),
        (Call::Side(None), r#"{"tab":null}"#),
        (Call::Theme(Theme::Paper), r#"{"theme":"paper"}"#),
        (
            Call::Settings(Settings::default()),
            r#"{"settings":{"flow":"pages","columns":1,"size":100,"font":"book","line":null,"dim":true,"zoom":"auto","ink":"red","mark":"yellow","width":"thin"}}"#,
        ),
        (
            Call::GotoNote { uid: uid() },
            r#"{"uid":"0123456789abcdef0123456789abcdef"}"#,
        ),
        (
            Call::EditNote { uid: uid() },
            r#"{"uid":"0123456789abcdef0123456789abcdef"}"#,
        ),
        (
            Call::DeleteNote { uid: uid() },
            r#"{"uid":"0123456789abcdef0123456789abcdef"}"#,
        ),
    ]
}

#[test]
fn every_call_has_its_argument_beside_the_script_never_in_it() {
    for (call, argument) in one_of_each() {
        let (made, meant): (serde_json::Value, serde_json::Value) = (
            serde_json::from_str(&call.argument()).unwrap(),
            serde_json::from_str(argument).unwrap(),
        );
        assert_eq!(made, meant, "{call:?}");
        assert_eq!(
            call.body(),
            format!(
                "return await window.innerwordBook.call(\"{}\", arg);",
                call.name()
            )
        );
    }
}

/// The calls the page answers (`main.js`, `calls()`) are the ones here.
#[test]
fn the_page_has_every_call_and_no_other() {
    let source = std::fs::read_to_string(super::web().join("src/main.js")).unwrap();
    let (_, calls) = source.split_once("\n  calls() {").unwrap();
    let (calls, _) = calls.split_once("\n  }\n").unwrap();
    let theirs: std::collections::BTreeSet<&str> = calls
        .lines()
        .filter_map(|line| {
            let name = line.strip_prefix("      ")?.split_once(": ")?.0;
            (name.bytes().all(|c| c.is_ascii_lowercase() || c == b'_')).then_some(name)
        })
        .collect();
    let ours: std::collections::BTreeSet<&str> =
        one_of_each().iter().map(|(call, _)| call.name()).collect();
    assert_eq!(theirs, ours);
}

#[test]
fn answers_are_read_and_a_reason_is_handed_on() {
    assert_eq!(done(r#"{"ok":true}"#), Ok(()));
    assert_eq!(
        done(r#"{"ok":false,"why":"the book is not open yet"}"#),
        Err("the book is not open yet".to_string())
    );
    assert!(done("undefined").is_err());
    assert!(done("").is_err());
    assert_eq!(
        answer(r#"{"ok":true,"went":false}"#),
        Ok(Went { went: false })
    );
    assert_eq!(
        answer(r#"{"ok":true,"tool":"read","why":"The pencil draws on pages."}"#),
        Ok(Chosen {
            tool: Tool::Read,
            why: Some("The pencil draws on pages.".into())
        })
    );
    assert_eq!(
        answer(r#"{"ok":true,"bookmarked":true}"#),
        Ok(Bookmarked { bookmarked: true })
    );
    assert_eq!(
        answer(r#"{"ok":true,"marked":false}"#),
        Ok(Marked {
            marked: false,
            uid: None
        })
    );
    assert_eq!(
        answer(r#"{"ok":true,"changed":2}"#),
        Ok(Changed { changed: 2 })
    );
    assert_eq!(
        answer(r#"{"ok":true,"percent":160}"#),
        Ok(Zoomed { percent: 160 })
    );
    assert_eq!(
        answer(r#"{"ok":true,"found":true,"current":1,"total":7}"#),
        Ok(FindAnswer {
            found: true,
            current: 1,
            total: 7
        })
    );
    assert!(answer::<Zoomed>(r#"{"ok":true}"#).is_err());
}

#[test]
fn what_is_collected_is_read_as_messages_and_one_bad_one_costs_only_itself() {
    let collected = collected(
        r#"{"ok":true,"messages":[{"v":1,"kind":"note_gone","rev":2,"uid":"0123456789abcdef0123456789abcdef"},{"v":1,"kind":"nothing"},{"v":1,"kind":"place","rev":3,"place":{"fraction":0.5},"fraction":0.5,"label":"","by":"reading"}]}"#,
    )
    .unwrap();
    assert_eq!(collected.messages.len(), 2);
    assert!(matches!(collected.messages[1], Message::Place(_)));
    assert_eq!(collected.unread.len(), 1);
    assert!(innerword_book_web::calls::collected(r#"{"ok":false}"#).is_err());
}
