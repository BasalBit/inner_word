//! Files made to do harm, and files that are only broken: whatever stands in one, the answer
//! is a book or a refusal, soon, and never a panic.

use std::io::Cursor;
use std::time::{Duration, Instant};

use innerword_book::{BookKind, Refusal};

use super::files::*;

/// Numbers that are the same at every run (xorshift).
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end.max(1) as u64) as usize
    }
}

fn every_kind() -> Vec<Vec<u8>> {
    let encryption: &[u8] =
        br#"<EncryptionMethod Algorithm="http://www.idpf.org/2008/embedding"/>"#;
    vec![
        epub_with(&[("META-INF/encryption.xml", encryption)]),
        zipped(&[("a.fb2", FB2.as_bytes())]),
        zipped(&[
            ("1.jpg", &b"x"[..]),
            ("ComicInfo.xml", b"<ComicInfo><Title>A</Title></ComicInfo>"),
        ]),
        Mobi::default().bytes(),
        FB2.as_bytes().to_vec(),
        b"%PDF-1.7 and more".to_vec(),
    ]
}

#[test]
fn ten_thousand_damaged_books_panic_nowhere() {
    let seed = std::env::var("INNER_WORD_BOOK_SEED")
        .ok()
        .and_then(|seed| seed.parse().ok())
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut numbers = Numbers(seed);
    let books = every_kind();
    let mut still_books = 0;
    for _ in 0..10_000 {
        let mut bytes = books[numbers.below(books.len())].clone();
        for _ in 0..=numbers.below(8) {
            let at = numbers.below(bytes.len());
            match numbers.below(5) {
                0 => bytes[at] = numbers.next() as u8,
                1 => bytes[at] ^= 1 << numbers.below(8),
                // The numbers that break sums: all ones, all zeros.
                2 => bytes.iter_mut().skip(at).take(4).for_each(|b| *b = 0xff),
                3 => bytes.iter_mut().skip(at).take(4).for_each(|b| *b = 0),
                _ => bytes.truncate(at.max(1)),
            }
        }
        still_books += usize::from(told(&bytes).is_ok());
    }
    assert!(still_books > 100, "the damage left {still_books} books");
}

#[test]
fn random_bytes_behind_every_mark_panic_nowhere() {
    let mut numbers = Numbers(7);
    for mark in [
        &b""[..],
        b"PK\x03\x04",
        b"PK\x05\x06",
        b"<FictionBook>",
        b"<?xml encoding=\"",
        b"<!",
        b"&#",
    ] {
        for _ in 0..300 {
            let mut bytes = mark.to_vec();
            bytes.extend((0..numbers.below(3_000)).map(|_| numbers.next() as u8));
            let _ = told(&bytes);
            if bytes.len() > 100 {
                bytes[60..68].copy_from_slice(b"BOOKMOBI");
                let _ = told(&bytes);
            }
        }
    }
}

#[test]
fn a_book_cut_off_anywhere_is_told_or_refused() {
    for book in every_kind() {
        for end in 0..book.len() {
            let _ = told(&book[..end]);
        }
    }
    let epub = epub_with(&[]);
    assert_eq!(told(&epub[..epub.len() - 30]), Err(Refusal::Damaged));
    assert_eq!(told(&Mobi::default().bytes()[..90]), Err(Refusal::Damaged));
}

/// 300 MB of blanks in 300 KB: only the first megabytes of it are ever unpacked.
#[test]
fn a_zip_bomb_is_not_unpacked() {
    let mut package = PACKAGE.as_bytes().to_vec();
    package.resize(300 * 1024 * 1024, b' ');
    let bomb = zipped(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("META-INF/encryption.xml", &package),
        ("OEBPS/content.opf", &package),
    ]);
    drop(package);
    assert!(bomb.len() < 2 * 1024 * 1024);
    let begun = Instant::now();
    assert_eq!(told(&bomb).unwrap().kind, BookKind::Epub);
    assert!(begun.elapsed() < Duration::from_secs(5));
}

#[test]
fn entities_are_never_expanded() {
    let mut text = String::from("<!DOCTYPE FictionBook [<!ENTITY a \"aaaaaaaaaa\">");
    for n in 1..30 {
        text.push_str(&format!("<!ENTITY a{n} \"&a{};&a{};\">", n - 1, n - 1));
    }
    text.push_str("]><FictionBook><title-info><book-title>&a29;&lt;</book-title></title-info>");
    let told = told(text.as_bytes()).unwrap();
    assert_eq!(told.title.as_deref(), Some("&a29;<"));
}

/// Texts on which a careless reader takes the square of their length.
#[test]
fn a_megabyte_of_nonsense_is_read_in_a_moment() {
    let begun = Instant::now();
    for unit in [
        "<a>",
        "<",
        "<!--",
        "<![CDATA[",
        "&",
        "&#",
        "<a b='",
        "a=\"\" ",
        "</",
        "<author>",
        "<first-name>a</first-name>",
        "<!DOCTYPE [",
    ] {
        let text = format!(
            "<FictionBook><title-info><book-title>{}",
            unit.repeat(1_000_000 / unit.len())
        );
        assert_eq!(told(text.as_bytes()).unwrap().kind, BookKind::Fb2);
        let package = format!("<metadata><creator {}", unit.repeat(1_000_000 / unit.len()));
        let epub = zipped(&[
            ("mimetype", &b"application/epub+zip"[..]),
            ("a.opf", package.as_bytes()),
        ]);
        assert!(told(&epub).is_ok());
    }
    assert!(begun.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_directory_that_lies_about_its_size_is_not_believed() {
    let epub = epub_with(&[]);
    let end = epub.len() - 22;
    for at in [end + 12, end + 16] {
        for lie in [0u32, 1, 0x7fff_ffff, 0xffff_ffff] {
            let mut bytes = epub.clone();
            bytes[at..at + 4].copy_from_slice(&lie.to_le_bytes());
            let _ = told(&bytes);
        }
    }
}

/// A file that says it is longer than a book may be, without a gigabyte to read.
#[test]
fn a_file_over_a_gigabyte_is_refused() {
    struct Large(Cursor<Vec<u8>>);
    impl std::io::Read for Large {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buffer)
        }
    }
    impl std::io::Seek for Large {
        fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
            match to {
                std::io::SeekFrom::End(_) => Ok(1024 * 1024 * 1024 + 1),
                other => self.0.seek(other),
            }
        }
    }
    let mut file = Large(Cursor::new(b"%PDF-1.7".to_vec()));
    assert_eq!(innerword_book::sniff(&mut file), Err(Refusal::TooLarge));
}
