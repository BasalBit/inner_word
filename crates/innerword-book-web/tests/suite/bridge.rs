//! The messages of the page, read strictly.

use innerword_book_web::Settings;
use innerword_book_web::bridge::{
    By, ErrorCode, Found, Layout, MAX_MESSAGE_BYTES, Message, Tab, Tool, parse,
};

const UID: &str = "0123456789abcdef0123456789abcdef";

fn refused(text: &str) -> String {
    match parse(text) {
        Err(why) => why,
        Ok(message) => panic!("{text} was read as {message:?}"),
    }
}

/// One of every message, as the page posts them.
fn one_of_each() -> Vec<String> {
    vec![
        r#"{"v":1,"kind":"ready","layout":"fixed","pages":340,"title":"The River","authors":["Ann"]}"#.into(),
        r#"{"v":1,"kind":"place","rev":3,"place":{"page":11,"y":0.25,"fraction":0.033},"fraction":0.033,"label":"Page 12 of 340","by":"reading"}"#.into(),
        r#"{"v":1,"kind":"place","rev":4,"place":{"cfi":"epubcfi(/6/14!/4/2)","fraction":0.3},"fraction":0.3,"label":"","by":"jump"}"#.into(),
        format!(r#"{{"v":1,"kind":"note","rev":5,"note":{{"uid":"{UID}","kind":"highlight","place":{{"page":0,"y":0.2,"fraction":0}},"sort":0.1,"data":{{"color":"yellow","boxes":[{{"page":0,"x":0.1,"y":0.2,"w":0.3,"h":0.02}}]}},"quote":"the river","text":""}}}}"#),
        format!(r#"{{"v":1,"kind":"note_gone","rev":6,"uid":"{UID}"}}"#),
        r#"{"v":1,"kind":"settings","flow":"pages","columns":1,"size":100,"font":"book","line":null,"dim":true,"zoom":"auto","ink":"red","mark":"yellow","width":"thin"}"#.into(),
        r#"{"v":1,"kind":"status","rev":7,"tool":"pencil","pointer_down":true,"editing":false,"can_undo":true,"can_redo":false,"back":"page 12","selection":false,"zoom":160,"find":{"current":2,"total":9},"side":"notes"}"#.into(),
        r#"{"v":1,"kind":"status","rev":8,"tool":"read","pointer_down":false,"editing":false,"can_undo":false,"can_redo":false,"back":null,"selection":true,"zoom":100,"find":null,"side":null}"#.into(),
        r#"{"v":1,"kind":"help"}"#.into(),
        r#"{"v":1,"kind":"error","code":"old_webkit","message":"This Mac's WebKit is too old."}"#.into(),
    ]
}

#[test]
fn every_message_is_read_and_written_as_the_page_posts_it() {
    for text in one_of_each() {
        let message = parse(&text).unwrap_or_else(|why| panic!("{text}: {why}"));
        let (written, meant): (serde_json::Value, serde_json::Value) = (
            serde_json::from_str(&message.to_json()).unwrap(),
            serde_json::from_str(&text).unwrap(),
        );
        assert_eq!(written, meant);
    }
}

#[test]
fn what_the_messages_say() {
    let mut read = one_of_each().into_iter().map(|text| parse(&text).unwrap());
    let Message::Ready(ready) = read.next().unwrap() else {
        panic!()
    };
    assert_eq!((ready.layout, ready.pages), (Layout::Fixed, 340));
    let Message::Place(placed) = read.next().unwrap() else {
        panic!()
    };
    assert_eq!((placed.rev, placed.by), (3, By::Reading));
    let place = innerword_book::Place::from_json(placed.place.get()).unwrap();
    assert_eq!(place.page(), Some(11));
    let Message::Place(placed) = read.next().unwrap() else {
        panic!()
    };
    assert_eq!(placed.by, By::Jump);
    let Message::Note { rev: 5, note } = read.next().unwrap() else {
        panic!()
    };
    let note = innerword_book::Note::from_json(note.get()).unwrap();
    assert_eq!((note.uid.as_str(), note.quote.as_str()), (UID, "the river"));
    assert!(matches!(read.next().unwrap(), Message::NoteGone { rev: 6, uid } if uid == UID));
    assert!(matches!(read.next().unwrap(), Message::Settings(s) if s == Settings::default()));
    let Message::Status(status) = read.next().unwrap() else {
        panic!()
    };
    assert_eq!(status.tool, Tool::Pencil);
    assert_eq!(status.back.as_deref(), Some("page 12"));
    assert_eq!(
        status.find,
        Some(Found {
            current: 2,
            total: 9
        })
    );
    assert_eq!(status.side, Some(Tab::Notes));
    let Message::Status(status) = read.next().unwrap() else {
        panic!()
    };
    assert_eq!((status.back, status.find, status.side), (None, None, None));
    assert!(matches!(read.next().unwrap(), Message::Help));
    assert!(matches!(
        read.next().unwrap(),
        Message::Error {
            code: ErrorCode::OldWebkit,
            ..
        }
    ));
}

/// Every field is needed, none may be added, and none may be named twice.
#[test]
fn a_message_with_a_field_too_many_or_too_few_is_refused() {
    for text in one_of_each() {
        let whole: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&text).unwrap();
        let kind = whole["kind"].as_str().unwrap();
        for name in whole.keys() {
            // The settings have a default each: one that is left out is that.
            let optional = kind == "settings"
                || (kind == "status" && ["back", "find", "side"].contains(&name.as_str()));
            if optional && name != "v" && name != "kind" {
                continue;
            }
            let mut less = whole.clone();
            less.remove(name);
            refused(&serde_json::Value::from(less).to_string());
        }
        let mut more = whole.clone();
        more.insert("run".into(), "alert(1)".into());
        refused(&serde_json::Value::from(more).to_string());
        refused(&text.replacen("{\"v\":1,", "{\"v\":1,\"v\":1,", 1));
        refused(&text.replacen("\"v\":1", "\"v\":2", 1));
    }
}

#[test]
fn what_is_no_message_is_refused() {
    for text in [
        "",
        "null",
        "[]",
        "\"help\"",
        "{}",
        r#"{"v":1}"#,
        r#"{"kind":"help"}"#,
        r#"{"v":1,"kind":"open","url":"https://example.com"}"#,
        r#"{"v":"1","kind":"help"}"#,
        r#"{"v":1,"kind":"help"} {"v":1,"kind":"help"}"#,
        r#"{"v":1,"kind":"note_gone","rev":1,"uid":"../../x"}"#,
        r#"{"v":1,"kind":"note_gone","rev":-1,"uid":"0123456789abcdef0123456789abcdef"}"#,
        r#"{"v":1,"kind":"error","code":"other","message":""}"#,
        r#"{"v":1,"kind":"place","rev":1,"place":{},"fraction":1.5,"label":"","by":"reading"}"#,
        r#"{"v":1,"kind":"place","rev":1,"place":{},"fraction":0.5,"label":"","by":"agent"}"#,
        r#"{"v":1,"kind":"settings","columns":7}"#,
    ] {
        refused(text);
    }
    let long = format!(
        r#"{{"v":1,"kind":"help"{}}}"#,
        " ".repeat(MAX_MESSAGE_BYTES)
    );
    assert!(refused(&long).starts_with("a message of "));
}

/// A book says what it is called; the app shows it in one line.
#[test]
fn the_words_of_a_book_are_cut_to_a_line() {
    let title = format!("  The\\nRiver{}", "r".repeat(5_000));
    let authors = vec!["\"A\\u0000nn\""; 50].join(",");
    let text = format!(
        r#"{{"v":1,"kind":"ready","layout":"flowing","pages":0,"title":"{title}","authors":[{authors}]}}"#
    );
    let Message::Ready(ready) = parse(&text).unwrap() else {
        panic!()
    };
    assert!(ready.title.starts_with("The River"));
    assert!(ready.title.chars().count() <= 500);
    assert_eq!(ready.authors.len(), 20);
    assert_eq!(ready.authors[0], "A nn");
}

/// The kinds are the ones the page's JavaScript posts, and none else.
#[test]
fn the_kinds_are_the_ones_the_page_posts() {
    let mut posted = std::collections::BTreeSet::new();
    for file in super::files_under(&super::web().join("src")) {
        if !file.ends_with(".js") {
            continue;
        }
        let source = std::fs::read_to_string(super::web().join("src").join(&file)).unwrap();
        for part in source.split("post({ kind: \"").skip(1) {
            posted.insert(part.split('"').next().unwrap().to_string());
        }
        for part in source.split("kind: \"error\"").skip(1) {
            let _ = part;
            posted.insert("error".into());
        }
        for part in source.split("post({\n      kind: \"").skip(1) {
            posted.insert(part.split('"').next().unwrap().to_string());
        }
    }
    let known: std::collections::BTreeSet<String> = one_of_each()
        .iter()
        .map(|text| {
            serde_json::from_str::<serde_json::Value>(text).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(posted, known);
}
