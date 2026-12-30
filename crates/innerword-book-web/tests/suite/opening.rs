//! What the page is given, and the settings that are kept.

use innerword_book_web::settings::{Color, Fit, Flow, Font, Width, Zoom};
use innerword_book_web::{Opening, Settings, Theme};

#[test]
fn a_book_is_given_with_its_place_and_its_notes_as_they_are_kept() {
    let authors = ["Ann".to_string(), "Bob \"B\"".to_string()];
    let notes = [
        r#"{"uid":"0123456789abcdef0123456789abcdef","kind":"bookmark"}"#.to_string(),
        "not json".to_string(),
        r#"{"uid":"1123456789abcdef0123456789abcdef","kind":"text","text":"</script>"}"#
            .to_string(),
    ];
    let settings = Settings::default();
    let opening = Opening {
        kind: "pdf",
        title: "The \u{201c}River\u{201d}",
        authors: &authors,
        name: "river.pdf",
        len: 1 << 40,
        place: Some(r#"{"page":3,"y":0.25,"fraction":0.1}"#),
        furthest: Some("{"),
        notes: &notes,
        settings: &settings,
        theme: Theme::Night,
    };
    let json: serde_json::Value = serde_json::from_str(&opening.to_json()).unwrap();
    assert_eq!(json["book"]["kind"], "pdf");
    assert_eq!(json["book"]["title"], "The \u{201c}River\u{201d}");
    assert_eq!(json["book"]["authors"][1], "Bob \"B\"");
    assert_eq!(json["book"]["name"], "river.pdf");
    assert_eq!(json["book"]["len"], 1u64 << 40);
    assert_eq!(json["place"]["page"], 3);
    // What cannot be read takes nothing else with it.
    assert!(json["furthest"].is_null());
    assert_eq!(json["notes"].as_array().unwrap().len(), 2);
    assert_eq!(json["theme"], "night");
    assert_eq!(json["settings"]["zoom"], "auto");
    assert_eq!(json.as_object().unwrap().len(), 6);
}

#[test]
fn settings_come_back_as_they_were_kept() {
    let changed = Settings {
        flow: Flow::Scroll,
        columns: 2,
        size: 140,
        font: Font::Charter,
        line: Some(1.8),
        dim: false,
        zoom: Zoom::Percent(175),
        ink: Color::Blue,
        mark: Color::Green,
        width: Width::Thick,
    };
    for settings in [Settings::default(), changed] {
        assert_eq!(Settings::from_json(&settings.to_json()), Ok(settings));
    }
    // A version that has more settings keeps the others.
    let some = Settings::from_json(r#"{"zoom":"width"}"#).unwrap();
    assert_eq!(some.zoom, Zoom::Fit(Fit::Width));
    assert_eq!(some.size, 100);
}

#[test]
fn settings_the_reader_does_not_have_are_refused() {
    for wrong in [
        r#"{"columns":3}"#,
        r#"{"size":20}"#,
        r#"{"size":100.5}"#,
        r#"{"line":9}"#,
        r#"{"zoom":"wide"}"#,
        r#"{"zoom":5}"#,
        r#"{"font":"Comic Sans"}"#,
        r#"{"ink":"pink"}"#,
        r#"{"script":"x"}"#,
        "[]",
        "",
    ] {
        assert!(Settings::from_json(wrong).is_err(), "{wrong}");
    }
}

/// The defaults of the page (`main.js`, `DEFAULTS`) are the ones here.
#[test]
fn the_page_begins_with_the_same_settings() {
    let source = std::fs::read_to_string(super::web().join("src/main.js")).unwrap();
    for (name, value) in serde_json::from_str::<serde_json::Value>(&Settings::default().to_json())
        .unwrap()
        .as_object()
        .unwrap()
    {
        assert!(
            source.contains(&format!("{name}: {value}")),
            "{name}: {value}"
        );
    }
}
