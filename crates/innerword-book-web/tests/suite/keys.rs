//! The reader's own keys, read as the keymap reads a key.

use std::collections::BTreeSet;

use innerword_book_web::keys::{READER_KEYS, is_reader_key};
use innerword_keymap::keystroke::{KeySequence, Keystroke};

use super::{read_json, web};

#[test]
fn every_key_is_gpui_keystroke_text_in_normal_form() {
    for key in READER_KEYS {
        assert!(
            !key.keys.is_empty() && key.what.chars().next().unwrap().is_uppercase(),
            "{key:?}"
        );
        for keys in key.keys {
            let read = Keystroke::parse(keys).unwrap_or_else(|e| panic!("{keys}: {e}"));
            assert_eq!(read.to_string(), *keys, "{keys} is not in normal form");
            KeySequence::parse_written(keys).unwrap_or_else(|e| panic!("{keys}: {e}"));
            assert!(is_reader_key(keys));
        }
    }
    assert!(!is_reader_key("q"));
}

#[test]
fn no_key_is_listed_twice() {
    let mut seen = BTreeSet::new();
    for keys in READER_KEYS.iter().flat_map(|key| key.keys) {
        assert!(seen.insert(*keys), "{keys} twice");
    }
}

/// Every chord with cmd is the app's, and option and control stay the Mac's.
#[test]
fn no_key_is_a_chord() {
    for keys in READER_KEYS.iter().flat_map(|key| key.keys) {
        for modifier in ["cmd-", "ctrl-", "alt-", "fn-"] {
            assert!(!keys.contains(modifier), "{keys}");
        }
    }
}

#[test]
fn the_list_is_the_one_the_page_reads() {
    let page: Vec<(Vec<String>, String)> = read_json(&web().join("src/keys.json"))
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let keys = row["keys"].as_array().unwrap();
            (
                keys.iter()
                    .map(|key| key.as_str().unwrap().to_string())
                    .collect(),
                row["what"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let ours: Vec<(Vec<String>, String)> = READER_KEYS
        .iter()
        .map(|key| {
            (
                key.keys.iter().map(|k| k.to_string()).collect(),
                key.what.to_string(),
            )
        })
        .collect();
    assert_eq!(page, ours);
}
