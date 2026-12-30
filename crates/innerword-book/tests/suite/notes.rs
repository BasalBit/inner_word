use innerword_book::limits::{MAX_POINTS, MAX_QUOTE_CHARS, MAX_TEXT_CHARS};
use innerword_book::{Note, NoteKind, Place, Spot, Written, notes_as_markdown};
use serde_json::{Value, json};

const UID: &str = "0123456789abcdef0123456789abcdef";

fn note(kind: &str, data: Value) -> Value {
    json!({"uid": UID, "kind": kind, "place": {"page": 3, "y": 0.25, "fraction": 0.5},
           "sort": 0.5, "data": data, "quote": "", "text": ""})
}

fn read(value: &Value) -> Result<Note, innerword_book::NoteError> {
    Note::from_json(&value.to_string())
}

#[test]
fn every_kind_of_note_is_read_and_written_as_it_was() {
    let rect = json!({"page": 3, "x": 0.1, "y": 0.2, "w": 0.3, "h": 0.05});
    for (kind, data) in [
        (
            "ink",
            json!({"color": "red", "width": 0.004, "points": [[0.1, 0.2, 0.5], [0.11, 0.2, 1.0]]}),
        ),
        ("highlight", json!({"color": "yellow", "boxes": [rect]})),
        ("underline", json!({"color": "black"})),
        ("text", json!({"color": "blue", "box": rect})),
        ("text", json!({"color": "green"})),
        ("bookmark", json!({})),
    ] {
        let value = note(kind, data.clone());
        let read = read(&value).unwrap();
        assert_eq!(read.kind(), NoteKind::parse(kind).unwrap());
        assert_eq!(
            serde_json::from_str::<Value>(&read.to_json()).unwrap(),
            value
        );
        let row = Note::from_row(
            &read.uid,
            read.kind().as_str(),
            &read.place.to_json(),
            read.sort,
            &read.data_json(),
            &read.quote,
            &read.text,
        );
        assert_eq!(row.unwrap(), read);
    }
}

#[test]
fn a_place_is_a_page_or_a_cfi_or_a_fraction() {
    for json in [
        r#"{"page":131.0,"y":0.32,"fraction":0.33}"#,
        r#"{"cfi":"epubcfi(/6/4!/4/2,/1:0,/1:9)","fraction":0.33}"#,
        r#"{"fraction":0.33}"#,
    ] {
        let place = Place::from_json(json).unwrap();
        assert_eq!(Place::from_json(&place.to_json()).unwrap(), place);
    }
    let page = Place::from_json(r#"{"page":131,"fraction":0.33}"#).unwrap();
    assert_eq!(page.spot, Spot::Page { page: 131, y: 0.0 });
    assert_eq!(page.to_json(), r#"{"page":131,"y":0.0,"fraction":0.33}"#);
    // Next to its range a number is brought into it: the place is worth more than the rule.
    let over = Place::from_json(r#"{"page":1,"y":-0.001,"fraction":1.0000001}"#).unwrap();
    assert_eq!(
        (over.spot, over.fraction),
        (Spot::Page { page: 1, y: 0.0 }, 1.0)
    );
    for json in [
        r#"{"page":1,"cfi":"epubcfi(/6)","fraction":0}"#,
        r#"{"page":-1,"fraction":0}"#,
        r#"{"page":1.5,"fraction":0}"#,
        r#"{"page":1e12,"fraction":0}"#,
        r#"{"cfi":"javascript:x","fraction":0}"#,
        r#"{"fraction":null}"#,
        r#"{"page":1}"#,
        "[]",
    ] {
        assert!(Place::from_json(json).is_err(), "{json}");
    }
}

#[test]
fn what_a_view_may_not_post_is_refused() {
    let ink = |points: Value| {
        note(
            "ink",
            json!({"color": "red", "width": 0.004, "points": points}),
        )
    };
    let mut bad_uid = note("bookmark", json!({}));
    bad_uid["uid"] = json!("ABC");
    let mut long = note("text", json!({"color": "red"}));
    long["text"] = json!("x".repeat(MAX_TEXT_CHARS + 1));
    let mut no_place = note("bookmark", json!({}));
    no_place["place"] = Value::Null;
    for value in [
        bad_uid,
        long,
        no_place,
        note("scribble", json!({})),
        note("highlight", json!({"color": "mauve"})),
        note("highlight", json!({"color": "red", "boxes": [{"page": 1}]})),
        note("highlight", json!({"color": "red", "onclick": "x"})),
        note(
            "ink",
            json!({"color": "red", "width": 0, "points": [[0, 0, 0]]}),
        ),
        ink(json!([])),
        ink(json!([[0.1, 0.2]])),
        ink(json!([[0.1, null, 0.2]])),
        ink(json!(vec![[0.1, 0.1, 0.1]; MAX_POINTS + 1])),
    ] {
        let error = read(&value).unwrap_err().to_string();
        assert!(error.starts_with("this is not a note that can be kept: "));
    }
    assert!(read(&ink(json!(vec![[0.1, 0.1, 0.1]; MAX_POINTS]))).is_ok());
}

#[test]
fn what_lies_past_the_edge_of_a_page_is_brought_onto_it() {
    let value = note(
        "ink",
        json!({"color": "red", "width": 0.004, "points": [[-0.2, 1.7, 2.0]]}),
    );
    let Written::Ink(ink) = read(&value).unwrap().written else {
        panic!("a stroke");
    };
    assert_eq!(ink.points, [[0.0, 1.0, 1.0]]);
    let value = note(
        "text",
        json!({"color": "red", "box": {"page": 0, "x": 0.75, "y": 0.5, "w": 0.5, "h": 9}}),
    );
    let Written::Text(text) = read(&value).unwrap().written else {
        panic!("a typed note");
    };
    let rect = text.rect.unwrap();
    assert_eq!((rect.w, rect.h), (0.25, 0.5));
}

#[test]
fn a_quote_that_is_too_long_is_cut_once() {
    let mut value = note("underline", json!({"color": "red"}));
    value["quote"] = json!("é".repeat(MAX_QUOTE_CHARS + 50));
    let once = read(&value).unwrap();
    assert_eq!(once.quote.chars().count(), MAX_QUOTE_CHARS + 1);
    assert_eq!(Note::from_json(&once.to_json()).unwrap(), once);
}

#[test]
fn the_notes_become_a_text() {
    let at = |kind: &str, page: u32, quote: &str, text: &str| {
        let data = match kind {
            "ink" => json!({"color": "red", "width": 0.01, "points": [[0, 0, 0]]}),
            "bookmark" => json!({}),
            _ => json!({"color": "red"}),
        };
        let mut value = note(kind, data);
        value["place"]["page"] = json!(page);
        value["quote"] = json!(quote);
        value["text"] = json!(text);
        read(&value).unwrap()
    };
    let mut flowing = at("highlight", 0, "Curiouser", "");
    flowing.place = Place::from_json(r#"{"cfi":"epubcfi(/6/4)","fraction":0.334}"#).unwrap();
    let notes = [
        at("ink", 0, "", ""),
        at("ink", 0, "", ""),
        at("highlight", 1, "1984. *Was* it\nso?", "Yes, it was."),
        at("bookmark", 1, "", ""),
        at("ink", 1, "", ""),
        flowing,
    ];
    assert_eq!(
        notes_as_markdown("A *book*", &["Ann".into(), "Bob".into()], &notes),
        "# A \\*book\\*\n\nAnn, Bob\n\n## Page 1\n\n(2 pencil strokes)\n\n## Page 2\n\n> 1984\\. \\*Was\\* it\n> so?\n\nYes, it was.\n\nBookmark\n\n(1 pencil stroke)\n\n## 33 %\n\n> Curiouser\n"
    );
    assert_eq!(notes_as_markdown("Empty", &[], &[]), "# Empty\n");
}
