//! Small books made when a test runs.

use std::io::{Cursor, Write};

use innerword_book::{Refusal, Sniffed, sniff};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub fn told(bytes: &[u8]) -> Result<Sniffed, Refusal> {
    sniff(&mut Cursor::new(bytes))
}

/// An archive of these files, each packed.
pub fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        let method = if *name == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let options = SimpleFileOptions::default().compression_method(method);
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

pub const CONTAINER: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;

pub const PACKAGE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE package PUBLIC "+//ISBN 0-9673008-1-9//DTD OEB 1.2 Package//EN" "oeb12.dtd" [ <!ENTITY big "x"> ]>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
    <!-- <dc:title>Not this</dc:title> -->
    <dc:title id="t">Alice&#8217;s Adventures
       in Wonderland &amp; more</dc:title>
    <dc:title>A second title</dc:title>
    <dc:creator opf:role="aut">Lewis Carroll</dc:creator>
    <dc:creator opf:role="ill">John Tenniel</dc:creator>
    <dc:creator>Another Author</dc:creator>
    <dc:language>en-GB</dc:language>
  </metadata>
  <manifest><item id="c" href="title.xhtml"/></manifest>
</package>"#;

pub fn epub_with(more: &[(&str, &[u8])]) -> Vec<u8> {
    let mut files: Vec<(&str, &[u8])> = vec![
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", PACKAGE.as_bytes()),
        ("OEBPS/title.xhtml", b"<html/>"),
    ];
    files.extend_from_slice(more);
    zipped(&files)
}

pub const FB2: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0">
<description><title-info><genre>prose</genre>
<author><first-name>Anton</first-name><middle-name>P.</middle-name><last-name>Chekhov</last-name></author>
<author><nickname>helper</nickname></author>
<book-title>The Bet</book-title><lang>en</lang>
<translator><first-name>Constance</first-name><last-name>Garnett</last-name></translator></title-info>
<src-title-info><book-title>Pari</book-title><author><first-name>X</first-name></author></src-title-info>
</description><body><section><p>It was a dark night.</p></section></body></FictionBook>"#;

/// A Kindle book of two records: the header with these fields, and a text.
pub struct Mobi {
    pub protected: u16,
    pub encoding: u32,
    pub title: Vec<u8>,
    pub fields: Vec<(u32, Vec<u8>)>,
}

impl Default for Mobi {
    fn default() -> Self {
        Mobi {
            protected: 0,
            encoding: 65_001,
            title: b"The long title".to_vec(),
            fields: vec![
                (100, b"Lewis Carroll".to_vec()),
                (100, "Zo\u{eb} Q".as_bytes().to_vec()),
                (524, b"en".to_vec()),
            ],
        }
    }
}

impl Mobi {
    pub fn bytes(&self) -> Vec<u8> {
        let mut record = vec![0u8; 248];
        record[12..14].copy_from_slice(&self.protected.to_be_bytes());
        record[16..20].copy_from_slice(b"MOBI");
        record[20..24].copy_from_slice(&232u32.to_be_bytes());
        record[28..32].copy_from_slice(&self.encoding.to_be_bytes());
        record[128..132].copy_from_slice(&0x40u32.to_be_bytes());
        let mut fields = Vec::new();
        for (kind, bytes) in &self.fields {
            fields.extend(kind.to_be_bytes());
            fields.extend((bytes.len() as u32 + 8).to_be_bytes());
            fields.extend(bytes);
        }
        record.extend(b"EXTH");
        record.extend((fields.len() as u32 + 12).to_be_bytes());
        record.extend((self.fields.len() as u32).to_be_bytes());
        record.extend(fields);
        let title_at = record.len() as u32;
        record[84..88].copy_from_slice(&title_at.to_be_bytes());
        record[88..92].copy_from_slice(&(self.title.len() as u32).to_be_bytes());
        record.extend(&self.title);

        let mut file = vec![0u8; 60];
        file.extend(b"BOOKMOBI");
        file.extend([0; 8]);
        file.extend(2u16.to_be_bytes());
        let first = 78 + 2 * 8 + 2;
        for at in [first, first + record.len() as u32] {
            file.extend(at.to_be_bytes());
            file.extend([0; 4]);
        }
        file.extend([0; 2]);
        file.extend(record);
        file.extend(b"the text of the book");
        file
    }
}
