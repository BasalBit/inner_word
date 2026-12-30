use innerword_book::{BookKind, Refusal, Unsupported};

use super::files::*;

#[test]
fn a_pdf_is_told_by_its_mark_in_the_first_1024_bytes_and_has_no_title() {
    let mut late = vec![b' '; 1000];
    late.extend(b"%PDF-1.4\n/Title (Microsoft Word - final3)");
    for bytes in [&b"%PDF-1.7\n"[..], &late] {
        let told = told(bytes).unwrap();
        assert_eq!((told.kind, told.title), (BookKind::Pdf, None));
    }
    let mut too_late = vec![b' '; 1100];
    too_late.extend(b"%PDF-1.4\n");
    assert_eq!(told(&too_late), Err(Refusal::NotABook));
}

#[test]
fn an_epub_says_its_title_its_authors_and_its_language() {
    let told = told(&epub_with(&[])).unwrap();
    assert_eq!(told.kind, BookKind::Epub);
    assert_eq!(
        told.title.as_deref(),
        Some("Alice\u{2019}s Adventures in Wonderland & more")
    );
    assert_eq!(told.authors, ["Lewis Carroll", "Another Author"]);
    assert_eq!(told.language.as_deref(), Some("en-GB"));
}

#[test]
fn an_epub_without_its_mimetype_or_without_a_word_about_itself_is_one() {
    let bare = zipped(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", b"<package/>"),
    ]);
    let told_bare = told(&bare).unwrap();
    assert_eq!((told_bare.kind, told_bare.title), (BookKind::Epub, None));
    // The container names a file that is not there: the package is found by its ending.
    let lost = zipped(&[
        ("mimetype", b"application/epub+zip\n"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("book.opf", PACKAGE.as_bytes()),
    ]);
    assert!(told(&lost).unwrap().title.is_some());
    let empty = zipped(&[("mimetype", b"application/epub+zip")]);
    assert_eq!(told(&empty), Err(Refusal::Damaged));
}

fn hidden_by(algorithm: &str) -> String {
    format!(
        r#"<encryption xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData>
           <enc:EncryptionMethod Algorithm="{algorithm}"/></enc:EncryptedData></encryption>"#
    )
}

#[test]
fn copy_protection_is_refused_and_hidden_fonts_are_not() {
    for path in [
        "META-INF/rights.xml",
        "META-INF/sinf.xml",
        "META-INF/license.lcpl",
    ] {
        assert_eq!(told(&epub_with(&[(path, b"x")])), Err(Refusal::Protected));
    }
    let hidden = |algorithm| {
        let xml = hidden_by(algorithm);
        told(&epub_with(&[("META-INF/encryption.xml", xml.as_bytes())]))
    };
    assert!(hidden("http://www.idpf.org/2008/embedding").is_ok());
    assert!(hidden("http://ns.adobe.com/pdf/enc#RC").is_ok());
    assert_eq!(
        hidden("http://www.w3.org/2001/04/xmlenc#aes128-cbc"),
        Err(Refusal::Protected)
    );
    assert_eq!(hidden(""), Err(Refusal::Protected));
    let protected = Mobi {
        protected: 2,
        ..Mobi::default()
    };
    assert_eq!(told(&protected.bytes()), Err(Refusal::Protected));
    assert_eq!(told(b"\xEADRMION\xEE\x01\x02\x03"), Err(Refusal::Protected));
    let ticket = br#"<fulfillmentToken xmlns="http://ns.adobe.com/adept"><x/></fulfillmentToken>"#;
    assert_eq!(told(ticket), Err(Refusal::Protected));
}

#[test]
fn a_kindle_book_says_its_title_and_its_authors() {
    let one = told(&Mobi::default().bytes()).unwrap();
    assert_eq!(one.kind, BookKind::Mobi);
    assert_eq!(one.title.as_deref(), Some("The long title"));
    assert_eq!(one.authors, ["Lewis Carroll", "Zo\u{eb} Q"]);
    assert_eq!(one.language.as_deref(), Some("en"));
    // The title of the extended header is the newer one; the old encoding is read too.
    let other = Mobi {
        encoding: 1252,
        fields: vec![(503, b"Caf\xe9 &amp; Bar".to_vec())],
        ..Mobi::default()
    };
    let other = told(&other.bytes()).unwrap();
    assert_eq!(other.title.as_deref(), Some("Caf\u{e9} & Bar"));
}

#[test]
fn an_fb2_says_its_title_and_its_authors_plain_and_zipped() {
    let plain = told(FB2.as_bytes()).unwrap();
    assert_eq!(plain.kind, BookKind::Fb2);
    assert_eq!(plain.title.as_deref(), Some("The Bet"));
    assert_eq!(plain.language.as_deref(), Some("en"));
    let zipped = told(&zipped(&[("bet.fb2", FB2.as_bytes())])).unwrap();
    assert_eq!(zipped.kind, BookKind::Fbz);
    for told in [plain, zipped] {
        assert_eq!(told.authors, ["Anton P. Chekhov", "helper"]);
    }
}

#[test]
fn an_fb2_in_another_encoding_is_read() {
    // "Пари" in windows-1251.
    let mut bytes = b"<?xml version=\"1.0\" encoding=\"windows-1251\"?><FictionBook><description><title-info><book-title>".to_vec();
    bytes.extend([0xCF, 0xE0, 0xF0, 0xE8]);
    bytes.extend(b"</book-title></title-info></description></FictionBook>");
    assert_eq!(told(&bytes).unwrap().title.as_deref(), Some("Пари"));
    let mut wide = vec![0xFF, 0xFE];
    wide.extend(FB2.encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(told(&wide).unwrap().title.as_deref(), Some("The Bet"));
}

#[test]
fn a_comic_is_an_archive_of_pictures() {
    let info: &[u8] = b"<ComicInfo><Series>Tintin</Series><Number>3</Number><Writer>Herge, Another</Writer><LanguageISO>fr</LanguageISO></ComicInfo>";
    let comic = told(&zipped(&[
        ("a/001.jpg", &b"x"[..]),
        ("a/002.PNG", b"x"),
        ("a/Thumbs.db", b"x"),
        ("__MACOSX/a/._001.jpg", b"x"),
        ("ComicInfo.xml", info),
    ]))
    .unwrap();
    assert_eq!(comic.kind, BookKind::Cbz);
    assert_eq!(comic.title.as_deref(), Some("Tintin 3"));
    assert_eq!(comic.authors, ["Herge", "Another"]);
    assert_eq!(comic.language.as_deref(), Some("fr"));
    let bare = told(&zipped(&[("1.webp", b"x")])).unwrap();
    assert_eq!((bare.kind, bare.title), (BookKind::Cbz, None));
}

#[test]
fn an_archive_of_anything_else_is_no_book() {
    for files in [
        &[("word/document.xml", &b"x"[..]), ("word/media/1.png", b"x")][..],
        &[("a.fb2", b"x"), ("b.fb2", b"x")],
        &[("readme.txt", b"x")],
        &[],
    ] {
        assert_eq!(told(&zipped(files)), Err(Refusal::NotABook));
    }
}

/// The flag of a password, set in the directory of an archive whose files are not hidden.
fn locked(mut bytes: Vec<u8>) -> Vec<u8> {
    for at in 0..bytes.len() - 10 {
        if bytes[at..].starts_with(b"PK\x01\x02") {
            bytes[at + 8] |= 1;
        }
    }
    bytes
}

#[test]
fn an_archive_with_a_password_says_so() {
    for bytes in [
        epub_with(&[]),
        zipped(&[("1.jpg", b"x")]),
        zipped(&[("a.fb2", FB2.as_bytes())]),
    ] {
        assert_eq!(told(&locked(bytes)), Err(Refusal::Password));
    }
}

#[test]
fn the_formats_that_are_not_read_are_named() {
    let kfx = zipped(&[("book.kfx", b"x")]);
    for (bytes, format, words) in [
        (&b"CONT\x02\x00abc"[..], Unsupported::Kfx, "KFX"),
        (&kfx, Unsupported::Kfx, "KFX"),
        (b"TPZ0abc", Unsupported::Topaz, "Topaz"),
        (b"Rar!\x1A\x07\x00", Unsupported::Cbr, "CBR"),
        (b"7z\xBC\xAF\x27\x1C\x00", Unsupported::Cb7, "CB7"),
        (b"AT&TFORM....DJVU", Unsupported::Djvu, "DjVu"),
    ] {
        let refusal = told(bytes).unwrap_err();
        assert_eq!(refusal, Refusal::Unsupported(format));
        let sentence = refusal.sentence("My book.xyz");
        assert!(sentence.contains(words), "{sentence}");
        assert!(sentence.starts_with("\u{201c}My book.xyz\u{201d} "));
    }
    assert_eq!(told(b""), Err(Refusal::Empty));
    for bytes in [&b"Just a text."[..], b"<html><body/></html>", b"<", b"PK"] {
        assert_eq!(told(bytes), Err(Refusal::NotABook));
    }
}

#[test]
fn what_stands_before_an_archive_moves_its_places_along() {
    let mut bytes = zipped(&[("a.fb2", FB2.as_bytes())]);
    // Something in front that begins like an archive: the numbers inside are all too small.
    let mut moved = b"PK\x03\x04 and forty bytes of something else....".to_vec();
    moved.append(&mut bytes);
    assert_eq!(told(&moved).unwrap().title.as_deref(), Some("The Bet"));
}

/// The end of an archive as one with 64-bit numbers has it: the short fields full, the
/// numbers in the two records before.
#[test]
fn an_archive_with_64_bit_numbers_is_read() {
    let bytes = zipped(&[("a.fb2", FB2.as_bytes())]);
    let end = bytes.len() - 22;
    let number = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let (size, start) = (u64::from(number(end + 12)), u64::from(number(end + 16)));
    let mut wide = bytes[..end].to_vec();
    wide.extend(b"PK\x06\x06");
    wide.extend(44u64.to_le_bytes());
    wide.extend([45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    wide.extend(1u64.to_le_bytes());
    wide.extend(1u64.to_le_bytes());
    wide.extend(size.to_le_bytes());
    wide.extend(start.to_le_bytes());
    wide.extend(b"PK\x06\x07\0\0\0\0");
    wide.extend((end as u64).to_le_bytes());
    wide.extend(1u32.to_le_bytes());
    wide.extend(b"PK\x05\x06\0\0\0\0\xff\xff\xff\xff");
    wide.extend([0xff; 8]);
    wide.extend([0, 0]);
    assert_eq!(told(&wide).unwrap().title.as_deref(), Some("The Bet"));
}

/// Real books, by hand: `INNER_WORD_BOOK_FILES=<folder> cargo test -p innerword-book --
/// --ignored --nocapture real_books`.
#[test]
#[ignore = "reads the folder INNER_WORD_BOOK_FILES names"]
fn real_books_in_a_folder_are_told() {
    let Some(folder) = std::env::var_os("INNER_WORD_BOOK_FILES") else {
        eprintln!("INNER_WORD_BOOK_FILES is not set: nothing looked at");
        return;
    };
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let begun = std::time::Instant::now();
            let told = innerword_book::sniff(&mut std::fs::File::open(&path).unwrap());
            println!("{}: {told:?} in {:?}", path.display(), begun.elapsed());
        }
    }
}
