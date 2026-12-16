//! Tables in the text: laid out in their cells, placed on sheets row by
//! row, the header row drawn again on later sheets, painted and printed
//! (`docs/tables-design.md`, sections 4.1 to 4.4, 4.7, 4.9 and 4.10).

use gpui::TestAppContext;
use innerword_core::Document;

use super::slice::{open, setup};
use crate::EditorConfig;

/// FNV-1a over a text: a hash that is the same on every machine and every
/// version of Rust.
fn fnv(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// The documents whose placements are kept: the sample documents of the
/// other tests and the generated book, each in page view and in flow view.
fn documents_without_tables() -> Vec<(&'static str, Document)> {
    use innerword_core::DocumentSettings;
    let view = |document: Document, page_view: bool| {
        let settings = DocumentSettings {
            page_view,
            ..document.settings().clone()
        };
        document.with_settings(settings)
    };
    vec![
        ("manuscript-page", super::zoom::manuscript(true)),
        ("manuscript-flow", super::zoom::manuscript(false)),
        ("sample-page", super::zoom::sample(true)),
        ("sample-flow", super::zoom::sample(false)),
        (
            "mixed-page",
            view(Document::from_blocks(super::print::mixed()), true),
        ),
        (
            "mixed-flow",
            view(Document::from_blocks(super::print::mixed()), false),
        ),
        (
            "blocks-page",
            view(Document::from_blocks(super::pages::mixed_blocks()), true),
        ),
        ("book-page", view(super::layout::book(10_000), true)),
        ("book-flow", view(super::layout::book(10_000), false)),
    ]
}

/// Where the placements of the documents without tables are kept, as they
/// were before tables were laid out.
const PLACEMENTS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/tests/fixtures/placements.txt"
);

#[gpui::test]
fn documents_without_tables_are_placed_exactly_as_before(cx: &mut TestAppContext) {
    setup(cx);
    let mut lines = Vec::new();
    for (name, document) in documents_without_tables() {
        let blocks = document.block_count();
        let (editor, cx) = open(document, EditorConfig::full(), cx);
        let print = editor.update(cx, |editor, cx| {
            editor.finish_layout(cx);
            editor.layout.borrow_mut().placement_print()
        });
        if let Ok(dir) = std::env::var("INNER_WORD_PLACEMENTS_DUMP") {
            std::fs::write(format!("{dir}/{name}.txt"), &print).expect("the dump is written");
        }
        lines.push(format!("{name} {blocks} {:016x}", fnv(&print)));
    }
    let now = lines.join("\n") + "\n";
    if std::env::var("INNER_WORD_WRITE_PLACEMENTS").is_ok() {
        std::fs::write(PLACEMENTS, &now).expect("the fixture is written");
    }
    let kept = std::fs::read_to_string(PLACEMENTS).expect("the fixture of placements");
    assert_eq!(
        now, kept,
        "the placements of documents without tables changed \
         (INNER_WORD_PLACEMENTS_DUMP=<dir> writes them out)"
    );
}
