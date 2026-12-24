use std::fs;
use std::time::{Duration, SystemTime};

use innerword_update::{FileSettings, MachineSettings, MemorySettings, Stored};

#[test]
fn the_question_is_due_from_the_second_launch_until_it_is_answered() {
    let mut stored = Stored::default();
    stored.count_launch();
    assert!(!stored.question_due(), "the first launch is left alone");
    stored.count_launch();
    assert!(stored.question_due(), "the second asks");
    stored.count_launch();
    assert!(
        stored.question_due(),
        "a later one asks while there is no answer"
    );
    stored.automatic = Some(false);
    assert!(
        !stored.question_due(),
        "an answer is an answer, no as well as yes"
    );
    let launches = stored.launches;
    stored.count_launch();
    assert_eq!(
        stored.launches, launches,
        "launches are not counted after an answer"
    );
    assert!(!stored.looks_automatically());
    stored.automatic = Some(true);
    assert!(stored.looks_automatically());
}

#[test]
fn the_last_look_is_kept_in_seconds() {
    let mut stored = Stored::default();
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    stored.set_last_look(time + Duration::from_millis(400));
    assert_eq!(stored.last_look, Some(1_800_000_000));
    assert_eq!(stored.last_look_time(), Some(time));
}

#[test]
fn a_kept_time_no_clock_can_show_counts_as_none() {
    // A damaged file or user default must not stop a launch.
    let stored = Stored {
        last_look: Some(u64::MAX),
        ..Stored::default()
    };
    assert_eq!(stored.last_look_time(), None);
}

#[test]
fn settings_in_memory_are_what_was_written() {
    let settings = MemorySettings::default();
    assert_eq!(settings.read(), Stored::default());
    let stored = Stored {
        automatic: Some(true),
        launches: 2,
        last_look: Some(5),
        last_run_version: Some("0.14.0".into()),
    };
    settings.write(&stored);
    assert_eq!(settings.read(), stored);
}

#[test]
fn a_settings_file_keeps_what_it_does_not_know_and_survives_damage() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("inner-word").join("updates.json");
    let settings = FileSettings::at(path.clone());
    assert_eq!(settings.read(), Stored::default(), "no file is no settings");

    let stored = Stored {
        automatic: Some(false),
        launches: 3,
        last_look: Some(1_800_000_000),
        last_run_version: Some("0.14.0".into()),
    };
    settings.write(&stored);
    assert_eq!(
        settings.read(),
        stored,
        "the folder is made and the file read back"
    );

    // A later version's name is kept when this one writes.
    let mut text: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("written")).expect("json");
    text["channel"] = serde_json::Value::String("beta".into());
    fs::write(&path, serde_json::to_vec(&text).expect("json")).expect("written");
    settings.write(&Stored {
        launches: 4,
        ..stored.clone()
    });
    let text: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("written")).expect("json");
    assert_eq!(text["channel"], "beta");
    assert_eq!(text["launches"], 4);

    // A value taken away is taken out of the file.
    settings.write(&Stored {
        automatic: None,
        ..stored.clone()
    });
    assert_eq!(settings.read().automatic, None);

    fs::write(&path, b"{ not json").expect("written");
    assert_eq!(
        settings.read(),
        Stored::default(),
        "a damaged file is no settings"
    );
    assert!(
        !path.with_extension("json.new").exists(),
        "nothing is left beside the file"
    );
}
