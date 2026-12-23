use innerword_update::Version;

use super::support::v;

#[test]
fn dotted_numbers_are_versions_and_nothing_else_is() {
    for text in ["0.13.0", "1.2", "12", " 10.15.7 ", "0.0.0"] {
        assert!(Version::parse(text).is_some(), "{text:?} is a version");
    }
    for text in [
        "",
        "1..2",
        ".1",
        "1.",
        "1.0-beta",
        "v1.0",
        "1.0b2",
        "1,0",
        "1234567890",
        "1.2.3.4.5.6.7.8.9",
    ] {
        assert!(Version::parse(text).is_none(), "{text:?} is no version");
    }
}

#[test]
fn versions_compare_as_numbers_part_by_part() {
    assert!(v("0.13.0") > v("0.12.1"));
    assert!(v("0.10.0") > v("0.9.9"), "10 is more than 9, not less");
    assert!(v("1.0") > v("0.99.99"));
    assert!(v("12.0") > v("10.15.7"));
    assert_eq!(v("1.2"), v("1.2.0"), "a missing part counts as 0");
    assert!(v("1.2.1") > v("1.2"));
}

#[test]
fn a_version_is_written_as_it_was_read() {
    assert_eq!(v("0.13.0").to_string(), "0.13.0");
    assert_eq!(v("10.15.7").to_string(), "10.15.7");
    assert_eq!(v(" 2.1 ").to_string(), "2.1");
}
