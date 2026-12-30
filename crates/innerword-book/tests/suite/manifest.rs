use innerword_book::limits::PART_BYTES;
use innerword_book::{BookKind, Manifest, ManifestError, Pieces, Refusal, Stopped, write_out};
use sha2::{Digest, Sha256};

use super::files::told;

/// A PDF of two whole pieces and some bytes, no two pieces alike.
fn large() -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut n = 0u64;
    while bytes.len() < 2 * PART_BYTES + 1234 {
        bytes.extend(n.to_le_bytes());
        n += 1;
    }
    bytes.truncate(2 * PART_BYTES + 1234);
    bytes
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn cut(bytes: &[u8]) -> (Pieces, Vec<(String, Vec<u8>)>) {
    let mut stored = Vec::new();
    let pieces = Pieces::read(bytes, |piece| {
        stored.push((piece.file.to_owned(), piece.bytes.to_vec()));
        Ok::<_, ()>(())
    })
    .unwrap();
    (pieces, stored)
}

#[test]
fn a_file_is_cut_into_pieces_and_put_together_again() {
    let bytes = large();
    let (pieces, stored) = cut(&bytes);
    assert_eq!(pieces.parts.len(), 3);
    assert_eq!(pieces.len, bytes.len() as u64);
    assert_eq!(pieces.sha256, hex(&Sha256::digest(&bytes)));
    for (name, piece) in &stored {
        assert_eq!(*name, hex(&Sha256::digest(piece)[..16]));
    }
    let manifest = Manifest::new("A long one.PDF", told(&bytes).unwrap(), pieces);
    assert_eq!(manifest.title, "A long one");
    let read = |name: &str| {
        Ok(stored
            .iter()
            .find(|(stored, _)| stored == name)
            .map(|(_, bytes)| bytes.clone()))
    };
    let mut out = Vec::new();
    write_out(&manifest, read, &mut out).unwrap();
    assert!(out == bytes);

    // A piece that is gone, one that is another one.
    assert!(write_out(&manifest, |_| Ok(None), &mut Vec::new()).is_err());
    let first = stored[0].1.clone();
    let swapped = |name: &str| {
        Ok(if name == stored[1].0 {
            Some(first.clone())
        } else {
            read(name)?
        })
    };
    assert!(write_out(&manifest, swapped, &mut Vec::new()).is_err());
}

#[test]
fn a_file_that_ends_with_a_whole_piece_has_no_empty_one_after_it() {
    let bytes = vec![7; PART_BYTES * 2];
    let (pieces, _) = cut(&bytes);
    assert_eq!(pieces.parts.len(), 2);
    assert_eq!(pieces.parts[1].len, PART_BYTES as u64);
}

#[test]
fn the_reading_stops_where_the_caller_says_and_refuses_nothing_at_all() {
    let mut seen = 0;
    let stopped = Pieces::read(&large()[..], |piece| {
        seen += 1;
        if piece.read > PART_BYTES as u64 {
            Err("cancelled")
        } else {
            Ok(())
        }
    });
    assert_eq!((stopped, seen), (Err(Stopped::ByCaller("cancelled")), 2));
    assert_eq!(
        Pieces::read(&b""[..], |_| Ok::<_, ()>(())),
        Err(Stopped::Refused(Refusal::Empty))
    );
}

const STORED: &str = r#"{"format":"innerword-book","version":1,"kind":"epub","name":"alice.epub","len":19,"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","part":8,"parts":[{"file":"00000000000000000000000000000001","len":8},{"file":"00000000000000000000000000000002","len":8},{"file":"00000000000000000000000000000003","len":3}],"title":"Alice's Adventures in Wonderland","authors":["Lewis Carroll"],"language":"en"}"#;

/// The form in the libraries of readers: this text never changes.
#[test]
fn the_stored_form_is_read_and_written_as_it_is() {
    let manifest = Manifest::from_json(STORED).unwrap();
    assert_eq!(manifest.kind, BookKind::Epub);
    assert_eq!(manifest.to_json(), STORED);
}

#[test]
fn unknown_fields_are_kept() {
    let more = STORED.replace(r#""language":"en""#, r#""language":"en","series":{"n":3}"#);
    assert_eq!(Manifest::from_json(&more).unwrap().to_json(), more);
}

#[test]
fn the_piece_of_a_byte_is_found() {
    let manifest = Manifest::from_json(STORED).unwrap();
    let found = [0, 7, 8, 15, 16, 18, 19, u64::MAX].map(|at| manifest.part_of(at));
    assert_eq!(
        found,
        [
            Some((0, 0)),
            Some((0, 7)),
            Some((1, 0)),
            Some((1, 7)),
            Some((2, 0)),
            Some((2, 2)),
            None,
            None
        ]
    );
}

#[test]
fn a_manifest_that_does_not_agree_with_itself_is_refused() {
    for (from, to) in [
        (r#""len":19"#, r#""len":20"#),
        (r#""part":8"#, r#""part":0"#),
        (r#""part":8"#, r#""part":7"#),
        (r#""len":3}"#, r#""len":0}"#),
        ("0000001", "000000G"),
        (r#""sha256":"a"#, r#""sha256":"A"#),
        ("innerword-book", "innerword-page"),
    ] {
        let broken = STORED.replacen(from, to, 1);
        assert_ne!(broken, STORED);
        assert!(
            matches!(Manifest::from_json(&broken), Err(ManifestError::Broken(_))),
            "{to}"
        );
    }
    let newer = r#"{"format":"innerword-book","version":2,"all":"different"}"#;
    assert!(matches!(
        Manifest::from_json(newer),
        Err(ManifestError::TooNew)
    ));
    assert!(matches!(
        Manifest::from_json("{}"),
        Err(ManifestError::Json(_))
    ));
}

#[test]
fn a_title_comes_from_the_name_of_the_file_without_the_ending_of_a_book() {
    for (name, title) in [
        ("war and peace.fb2.zip", "war and peace"),
        ("v1.2 draft.pdf", "v1.2 draft"),
        ("no ending", "no ending"),
        (".pdf", ".pdf"),
        ("Mr. Fox", "Mr. Fox"),
        ("é.pdf", "é"),
    ] {
        let (pieces, _) = cut(b"%PDF-1.7");
        let manifest = Manifest::new(name, told(b"%PDF-1.7").unwrap(), pieces);
        assert_eq!(manifest.title, title);
        assert_eq!(manifest.name, name);
    }
}
