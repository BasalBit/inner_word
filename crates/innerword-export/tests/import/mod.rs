//! Import tests: a corpus of hand-written Markdown with the blocks it must
//! give, and the round trips with the exporter (a document that is
//! exported and imported comes back; Markdown that is imported and
//! exported is stable from the second pass on).
//!
//! A submodule of the Markdown export tests, whose generators and
//! comparison it shares.

use super::*;
use innerword_core::{DocumentSettings, Margins, PageSetup, PaperSize};
use innerword_export::{
    ImageProblem, ImageResolution, ImageResolver, ImportWarningKind, Imported, KnownImages,
    MarkdownFrontMatter, MarkdownImportOptions, MarkdownLeadingHeading, MarkdownSoftBreaks,
    from_markdown, from_markdown_with_images, image_reference, markdown_image_sources,
    summarize_warnings,
};

// ----- a readable form of a document ------------------------------------------------------

fn describe_block(b: &Block) -> String {
    let mut head = match b.kind() {
        BlockKind::Paragraph => "p".to_string(),
        BlockKind::Heading { level } => format!("h{level}"),
        BlockKind::BulletItem => "bullet".to_string(),
        BlockKind::NumberedItem => "numbered".to_string(),
        BlockKind::TodoItem { checked: true } => "todo[x]".to_string(),
        BlockKind::TodoItem { checked: false } => "todo[ ]".to_string(),
        BlockKind::Quote => "quote".to_string(),
        BlockKind::CodeBlock { language: None } => "code".to_string(),
        BlockKind::CodeBlock { language: Some(l) } => format!("code({l})"),
        BlockKind::Divider => "divider".to_string(),
        BlockKind::PageBreak => "pagebreak".to_string(),
        // The first digits of the id and the width in thousandths; the
        // description is shown as the text of the block.
        BlockKind::Image(image) => format!(
            "image({} {})",
            &image.id.to_string()[..4],
            image.width.thousandths()
        ),
        // Rows by columns, whether the first row is a header, the
        // alignment of each column (l, c, r), and the widths when set.
        BlockKind::Table(table) => format!(
            "table({}x{}{} {}{})",
            b.row_count(),
            table.columns(),
            if table.header() { " header" } else { "" },
            table
                .aligns()
                .iter()
                .map(|a| match a {
                    Alignment::Center => 'c',
                    Alignment::Right => 'r',
                    _ => 'l',
                })
                .collect::<String>(),
            if table.widths_set() {
                format!(" widths {:?}", table.widths())
            } else {
                String::new()
            }
        ),
    };
    if b.indent() > 0 {
        head.push_str(&format!("+{}", b.indent()));
    }
    if b.alignment() != Alignment::Left {
        head.push_str(&format!(" ({})", b.alignment().name()));
    }
    if let Some(image) = b.as_image().filter(|i| !i.description.is_empty()) {
        return format!("{head}: {}", image.description);
    }
    if b.text().is_empty() {
        return head;
    }
    let mut out = format!("{head}: ");
    for (_, text, a) in b.text_spans() {
        // (The edges of a table's cells and rows, made visible.)
        let text = text
            .replace('\n', "\\n")
            .replace('\t', "\\t")
            .replace(CELL_END, "¦")
            .replace(ROW_END, "⏎");
        let mut tags: Vec<String> = Vec::new();
        for (on, tag) in [
            (a.bold, "B"),
            (a.italic, "I"),
            (a.strikethrough, "S"),
            (a.underline, "U"),
            (a.code, "C"),
        ] {
            if on {
                tags.push(tag.to_string());
            }
        }
        match a.highlight {
            Some(Highlight::Yellow) => tags.push("H".to_string()),
            Some(h) => tags.push(format!("H={}", h.name())),
            None => {}
        }
        if let Some(c) = a.color {
            tags.push(format!("K={}", c.to_hex()));
        }
        if let Some(f) = &a.font {
            tags.push(format!("F={f}"));
        }
        if let Some(l) = &a.link {
            tags.push(format!("L={l}"));
        }
        if tags.is_empty() {
            out.push_str(&text);
        } else {
            out.push_str(&format!("[{}|{text}]", tags.join(" ")));
        }
    }
    out
}

fn describe(imported: &Imported) -> Vec<String> {
    if imported.is_empty() {
        return Vec::new();
    }
    imported
        .document
        .blocks()
        .iter()
        .map(describe_block)
        .collect()
}

fn import_with(markdown: &str, options: &MarkdownImportOptions) -> Imported {
    let imported = from_markdown(markdown, options);
    imported
        .document
        .check_invariants()
        .unwrap_or_else(|e| panic!("{e}\nfor:\n{markdown}"));
    assert_eq!(imported.document.settings(), &options.settings);
    assert_eq!(
        imported.is_empty(),
        imported.fragment().blocks().is_empty(),
        "{markdown:?}"
    );
    assert_eq!(imported.blocks().len(), imported.fragment().blocks().len());
    imported
}

fn import(markdown: &str) -> Imported {
    import_with(markdown, &MarkdownImportOptions::default())
}

/// The blocks of Markdown that must import without a warning.
#[track_caller]
fn blocks(markdown: &str) -> Vec<String> {
    let imported = import(markdown);
    assert_eq!(imported.warnings, [], "for:\n{markdown}");
    describe(&imported)
}

/// The blocks and the kinds of the warnings.
fn warned(markdown: &str) -> (Vec<String>, Vec<ImportWarningKind>) {
    let imported = import(markdown);
    let kinds = imported.warnings.iter().map(|w| w.kind).collect();
    (describe(&imported), kinds)
}

fn export(doc: &Document) -> String {
    to_markdown(&ExportSource::from(doc), &MarkdownOptions::default())
}

// ----- the corpus: what agents typically write --------------------------------------------

#[test]
fn nothing() {
    for empty in ["", "\n", "   \n\t\n", "\r\n\r\n", "\u{feff}", "\u{feff}\n"] {
        let imported = import(empty);
        assert!(imported.is_empty(), "{empty:?}");
        assert_eq!(imported.document, Document::new());
        assert_eq!(imported.title, None);
        assert_eq!(imported.front_matter, None);
        assert_eq!(imported.warnings, []);
        assert!(imported.fragment().blocks().is_empty());
        assert_eq!(export(&imported.document), "");
    }
}

#[test]
fn a_heading_and_paragraphs() {
    let md = "# The Salt Road\n\nIt rained for *three* days.\n\nOn the fourth, **nothing**.\n";
    assert_eq!(
        blocks(md),
        [
            "h1: The Salt Road",
            "p: It rained for [I|three] days.",
            "p: On the fourth, [B|nothing].",
        ]
    );
    let imported = import(md);
    assert_eq!(imported.title.as_deref(), Some("The Salt Road"));
    assert_eq!(imported.document.title().as_deref(), Some("The Salt Road"));
    assert_eq!(export(&imported.document), md);
    // Every level, both spellings, closing hashes.
    assert_eq!(
        blocks("# 1\n## 2\n### 3\n#### 4\n##### 5\n###### 6 ######\n####### 7\n\nA\n=\n\nB\n-\n"),
        [
            "h1: 1",
            "h2: 2",
            "h3: 3",
            "h4: 4",
            "h5: 5",
            "h6: 6",
            "p: ####### 7",
            "h1: A",
            "h2: B"
        ]
    );
    assert_eq!(blocks("#\n\n## \n"), ["h1", "h2"]);
    assert_eq!(
        blocks("#hashtag and # in text"),
        ["p: #hashtag and # in text"]
    );
}

#[test]
fn inline_formatting() {
    assert_eq!(
        blocks("**bold** *italic* _italic_ __bold__ ~~gone~~ `code` ***both***"),
        ["p: [B|bold] [I|italic] [I|italic] [B|bold] [S|gone] [C|code] [B I|both]"]
    );
    assert_eq!(
        blocks("**bold with *italic* and `code` inside**"),
        ["p: [B|bold with ][B I|italic][B| and ][B C|code][B| inside]"]
    );
    assert_eq!(
        blocks("a*b*c snake_case_name 2 * 3 * 4 \\*literal\\* \\# &amp; &copy; &#35;"),
        ["p: a[I|b]c snake_case_name 2 * 3 * 4 *literal* # & © #"]
    );
    assert_eq!(
        blocks("`` a`b `` and ` ` and `  x  `"),
        ["p: [C|a`b] and [C| ] and [C| x ]"]
    );
}

#[test]
fn links() {
    assert_eq!(
        blocks("See [the *full* report](https://example.com/r?a=1&b=2) now."),
        [
            "p: See [L=https://example.com/r?a=1&b=2|the ][I L=https://example.com/r?a=1&b=2|full][L=https://example.com/r?a=1&b=2| report] now."
        ]
    );
    assert_eq!(
        blocks("**[bold link](u:1)** and [`code`](u:2)"),
        ["p: [B L=u:1|bold link] and [C L=u:2|code]"]
    );
    assert_eq!(
        blocks("<https://example.com> and <me@example.com>"),
        [
            "p: [L=https://example.com|https://example.com] and [L=mailto:me@example.com|me@example.com]"
        ]
    );
    assert_eq!(
        blocks(
            "[ref][1] and [collapsed][] and [shortcut]\n\n[1]: /one\n[collapsed]: /two\n[shortcut]: </three four>\n"
        ),
        ["p: [L=/one|ref] and [L=/two|collapsed] and [L=/three four|shortcut]"]
    );
    assert_eq!(
        blocks("[not a link] and [empty]() and bare https://example.com"),
        ["p: [not a link] and empty and bare https://example.com"]
    );
    let (b, w) = warned("[titled](https://example.com \"The title\")");
    assert_eq!(b, ["p: [L=https://example.com|titled]"]);
    assert_eq!(w, [ImportWarningKind::LinkTitle]);
}

#[test]
fn line_breaks() {
    let md = "one\ntwo  \nthree\\\nfour\n";
    assert_eq!(blocks(md), ["p: one two\\nthree\\nfour"]);
    let lines = MarkdownImportOptions {
        soft_breaks: MarkdownSoftBreaks::LineBreak,
        ..Default::default()
    };
    assert_eq!(
        describe(&import_with(md, &lines)),
        ["p: one\\ntwo\\nthree\\nfour"]
    );
    assert_eq!(
        describe(&import_with(
            "> Roses are red\n> Violets are blue\n",
            &lines
        )),
        ["quote: Roses are red\\nViolets are blue"]
    );
    assert_eq!(blocks("a<br>b<br/>c <BR />\nd"), ["p: a\\nb\\nc\\nd"]);
    assert_eq!(blocks("One\\\ntwo\n==="), ["h1: One\\ntwo"]);
}

#[test]
fn bullet_lists_nest_by_indent() {
    let md = "- one\n- two\n  - two a\n  - two b\n    - deep\n- three\n";
    assert_eq!(
        blocks(md),
        [
            "bullet: one",
            "bullet: two",
            "bullet+1: two a",
            "bullet+1: two b",
            "bullet+2: deep",
            "bullet: three"
        ]
    );
    assert_eq!(export(&import(md).document), md);
    // Every marker, and a list that is loose.
    assert_eq!(
        blocks("* a\n\n* b\n\n+ c\n"),
        ["bullet: a", "bullet: b", "p", "bullet: c"]
    );
    // Four spaces and tabs nest too.
    assert_eq!(
        blocks("- a\n    - b\n\t- c\n"),
        ["bullet: a", "bullet+1: b", "bullet+1: c"]
    );
}

#[test]
fn numbered_lists() {
    let md = "1. first\n2. second\n   1. inner\n   2. inner two\n3. third\n";
    assert_eq!(
        blocks(md),
        [
            "numbered: first",
            "numbered: second",
            "numbered+1: inner",
            "numbered+1: inner two",
            "numbered: third"
        ]
    );
    assert_eq!(export(&import(md).document), md);
    // Lazy numbering is renumbered by the document without a warning.
    assert_eq!(
        blocks("1. a\n1. b\n1. c\n"),
        ["numbered: a", "numbered: b", "numbered: c"]
    );
    assert_eq!(
        export(&import("1. a\n1. b\n1) c\n").document),
        "1. a\n2. b\n\n1) c\n"
    );
    let (b, w) = warned("7. seven\n8. eight\n");
    assert_eq!(b, ["numbered: seven", "numbered: eight"]);
    assert_eq!(w, [ImportWarningKind::ListStart]);
    // A list that goes on after a paragraph starts again at 1.
    let (b, w) = warned("1. a\n\ntext\n\n2. b\n");
    assert_eq!(b, ["numbered: a", "p: text", "numbered: b"]);
    assert_eq!(w, [ImportWarningKind::ListStart]);
    // Mixed kinds.
    assert_eq!(
        blocks("1. a\n   - b\n   - c\n2. d\n\n- e\n"),
        [
            "numbered: a",
            "bullet+1: b",
            "bullet+1: c",
            "numbered: d",
            "bullet: e"
        ]
    );
}

#[test]
fn task_lists() {
    let md = "- [ ] open\n- [x] done\n- [X] also done\n  - [ ] nested\n- plain\n";
    assert_eq!(
        blocks(md),
        [
            "todo[ ]: open",
            "todo[x]: done",
            "todo[x]: also done",
            "todo[ ]+1: nested",
            "bullet: plain"
        ]
    );
    assert_eq!(blocks("1. [x] numbered task\n"), ["todo[x]: numbered task"]);
    assert_eq!(
        blocks("- [ ] loose\n\n- [x] list\n"),
        ["todo[ ]: loose", "todo[x]: list"]
    );
    assert_eq!(
        blocks("- [ ]\n- [y] not a task"),
        ["todo[ ]", "bullet: [y] not a task"]
    );
    // The exporter's filler for an empty to-do with children.
    assert_eq!(
        blocks("- [ ] <!-- -->\n  - child\n"),
        ["todo[ ]", "bullet+1: child"]
    );
}

#[test]
fn separate_lists_stay_separate() {
    // Two lists of one sort in a row: the document would run them
    // together, so an empty paragraph keeps them apart.
    assert_eq!(
        blocks("1. a\n2. b\n\n1) c\n2) d\n"),
        [
            "numbered: a",
            "numbered: b",
            "p",
            "numbered: c",
            "numbered: d"
        ]
    );
    assert_eq!(blocks("- a\n\n* b\n"), ["bullet: a", "p", "bullet: b"]);
    assert_eq!(
        blocks("- x\n  1. a\n  \n  1) b\n- y\n"),
        [
            "bullet: x",
            "numbered+1: a",
            "p+1",
            "numbered+1: b",
            "bullet: y"
        ]
    );
    // Different sorts need nothing.
    assert_eq!(
        blocks("- a\n1. b\n- c\n"),
        ["bullet: a", "numbered: b", "bullet: c"]
    );
    // And the export keeps them apart again.
    let md = "1. a\n\n1) b\n";
    assert_eq!(export(&import(md).document), md);
}

#[test]
fn blocks_inside_list_items() {
    let md = "1. Install\n\n   ```sh\n   brew install x\n   ```\n\n   Then restart.\n\n   > Careful.\n\n2. Run\n";
    assert_eq!(
        blocks(md),
        [
            "numbered: Install",
            "code(sh)+1: brew install x",
            "p+1: Then restart.",
            "quote+1: Careful.",
            "numbered: Run",
        ]
    );
    assert_eq!(export(&import(md).document), md);
    // A tight item whose text goes on after a nested block.
    assert_eq!(
        blocks("- a\n  ```\n  c\n  ```\n  more\n- b\n"),
        ["bullet: a", "code+1: c", "p+1: more", "bullet: b"]
    );
    // An item that opens with something that is not a paragraph.
    assert_eq!(
        blocks("- ```\n  c\n  ```\n- # h\n-\n  text\n"),
        ["bullet", "code+1: c", "bullet", "h1+1: h", "bullet: text"]
    );
    assert_eq!(
        blocks("- a\n\n  b\n\n  - c\n\n    d\n\n  e\n"),
        ["bullet: a", "p+1: b", "bullet+1: c", "p+2: d", "p+1: e"]
    );
}

#[test]
fn quotes() {
    assert_eq!(
        blocks("> One\n> still one\n>\n> Two with **bold**\n\n> Three\n"),
        [
            "quote: One still one",
            "quote: Two with [B|bold]",
            "p",
            "quote: Three"
        ]
    );
    // Two quotes stay two when exported again; one stays one.
    for md in ["> a\n\n> b\n", "> a\n>\n> b\n"] {
        assert_eq!(export(&import(md).document), md);
    }
    assert_eq!(
        blocks(">lazy\ncontinuation\n"),
        ["quote: lazy continuation"]
    );
    let (b, w) = warned("> # Heading\n> - item\n>\n> ```\n> code\n> ```\n> text\n> > nested\n");
    assert_eq!(
        b,
        [
            "h1: Heading",
            "bullet: item",
            "code: code",
            "quote: text",
            "quote: nested"
        ]
    );
    assert_eq!(
        w,
        [
            ImportWarningKind::QuotedBlock,
            ImportWarningKind::QuotedBlock,
            ImportWarningKind::QuotedBlock,
            ImportWarningKind::NestedQuote
        ]
    );
    // A paragraph of a list item inside a quote belongs to the item.
    let (b, _) = warned("> - item\n>\n>   more\n");
    assert_eq!(b, ["bullet: item", "p+1: more"]);
}

#[test]
fn code_blocks() {
    let md = "```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n";
    assert_eq!(
        blocks(md),
        ["code(rust): fn main() {\\n    println!(\"hi\");\\n}"]
    );
    assert_eq!(export(&import(md).document), md);
    assert_eq!(blocks("```\n```\n"), ["code"]);
    assert_eq!(
        blocks("~~~ python title=x\n\ta = 1\n\n~~~\n"),
        ["code(python): \\ta = 1\\n"]
    );
    assert_eq!(
        blocks("    indented\n      more\n\ntext"),
        ["code: indented\\n  more", "p: text"]
    );
    assert_eq!(
        blocks("````md\n```\n# not a heading\n*not italic* <b>\n```\n````\n"),
        ["code(md): ```\\n# not a heading\\n*not italic* <b>\\n```"]
    );
    // Unclosed: the rest of the text.
    assert_eq!(blocks("```\na\n\nb"), ["code: a\\n\\nb"]);
}

#[test]
fn dividers_and_page_breaks() {
    assert_eq!(
        blocks("a\n\n---\n\n***\n\n_ _ _\n\nb\n\n<!-- pagebreak -->\n\nc\n"),
        [
            "p: a",
            "divider",
            "divider",
            "divider",
            "p: b",
            "pagebreak",
            "p: c"
        ]
    );
    assert_eq!(
        blocks(
            "<!--PageBreak-->\n\n<!-- page-break -->\n\n<div style=\"page-break-after: always\"></div>\n\n<div class=\"page-break\"></div>\n"
        ),
        ["pagebreak", "pagebreak", "pagebreak", "pagebreak"]
    );
    let md = "a\n\n---\n\n<!-- pagebreak -->\n\nb\n";
    assert_eq!(export(&import(md).document), md);
}

#[test]
fn the_exporters_html_is_read_back() {
    assert_eq!(
        blocks(
            "<u>under</u> <mark>marked</mark> <strong>b</strong><em>i</em><del>s</del> <code>a\\*b &lt;c&gt;</code>"
        ),
        ["p: [U|under] [H|marked] [B|b][I|i][S|s] [C|a*b <c>]"]
    );
    assert_eq!(
        blocks(
            "<b>b</b> <i>i</i> <s>s</s> <ins>u</ins> <kbd>Cmd</kbd> <a href=\"https://example.com/?a=1&amp;b=2\">link</a>"
        ),
        ["p: [B|b] [I|i] [S|s] [U|u] [C|Cmd] [L=https://example.com/?a=1&b=2|link]"]
    );
    assert_eq!(
        blocks(
            "<span style=\"color:#102030\">ink</span> <span style=\"font-family:'Gill Sans'\">font</span> <span style=\"color:#0a141e;font-family:'Menlo'\">both</span>"
        ),
        ["p: [K=#102030|ink] [F=Gill Sans|font] [K=#0a141e F=Menlo|both]"]
    );
    assert_eq!(
        blocks(
            "<span style=\"font-weight: bold; text-decoration: underline line-through\">x</span> <span style=\"background-color: green; color: red\">y</span> <mark class=\"blue\">z</mark>"
        ),
        ["p: [B S U|x] [H=green K=#ff0000|y] [H=blue|z]"]
    );
    // Tags nest with Markdown and with each other, in any order.
    assert_eq!(
        blocks("**<u>a *b*</u>** <u><mark>c</u>d</mark> e"),
        ["p: [B U|a ][B I U|b] [U H|c][H|d] e"]
    );
    // An unclosed tag ends with its block.
    assert_eq!(blocks("<u>a\n\nb"), ["p: [U|a]", "p: b"]);
    assert_eq!(
        blocks(
            "<div align=\"center\">\n\n# Title\n\nBy me\n\n</div>\n\n<div align=\"right\">\n\nSigned\n\n</div>\n\nBody\n"
        ),
        [
            "h1 (center): Title",
            "p (center): By me",
            "p (right): Signed",
            "p: Body"
        ]
    );
    let options = MarkdownOptions {
        colors: true,
        fonts: true,
        alignment: true,
        ..Default::default()
    };
    let md = "<div align=\"center\">\n\n<u>a</u> <mark>b</mark> <span style=\"color:#102030\">c</span>\n\n</div>\n";
    let doc = import(md).document;
    assert_eq!(to_markdown(&ExportSource::from(&doc), &options), md);
}

#[test]
fn highlight_with_equals_signs() {
    let md = "==marked== and a == b == c and ==two words==, x==y, ==== and `==code==`";
    assert_eq!(
        blocks(md),
        [format!("p: {}", md.replace("`==code==`", "[C|==code==]"))]
    );
    let options = MarkdownImportOptions {
        highlight_equals: true,
        ..Default::default()
    };
    assert_eq!(
        describe(&import_with(md, &options)),
        ["p: [H|marked] and a == b == c and [H|two words], x==y, ==== and [C|==code==]"]
    );
    assert_eq!(
        describe(&import_with(
            "==**bold** and plain== ==open\n\n== x ==",
            &options
        )),
        ["p: [B H|bold][H| and plain] ==open", "p: == x =="]
    );
    let doc = import_with("a ==b== c", &options).document;
    let equals = MarkdownOptions {
        highlight: MarkdownHighlight::Equals,
        ..Default::default()
    };
    assert_eq!(
        to_markdown(&ExportSource::from(&doc), &equals),
        "a ==b== c\n"
    );
}

/// Two blocks that are the same table: kind, text and the formatting of
/// every character.
#[track_caller]
fn same_table(a: &Block, b: &Block) {
    assert!(
        a.kind() == b.kind() && a.text() == b.text() && cells(a) == cells(b),
        "{} came back as {}",
        describe_block(a),
        describe_block(b)
    );
}

#[test]
fn a_gfm_table_becomes_a_table() {
    let (b, w) = warned(
        "| Name | Qty | Note |\n|:--|--:|:-:|\n| Apple | 3 | **fresh** |\n| Fig `x` | 12 | [link](u:1) \\| ok |\n| short |\n",
    );
    assert_eq!(
        b,
        [
            "table(4x3 header lrc): Name¦Qty¦Note⏎Apple¦3¦[B|fresh]⏎Fig [C|x]¦12¦[L=u:1|link] | ok⏎short¦¦"
        ]
    );
    assert_eq!(w, []);
    // In its place among the blocks around it.
    let (b, w) = warned("text\n\n| a |\n|---|\n\nmore\n");
    assert_eq!(b, ["p: text", "table(1x1 header l): a", "p: more"]);
    assert_eq!(w, []);
    // A line break in a cell, and a table with a body.
    assert_eq!(
        blocks("| a<br>b | c |\n|---|---|\n| d | e |"),
        ["table(2x2 header ll): a\\nb¦c⏎d¦e"]
    );
    // A header row with nothing in it is no header, and no row.
    assert_eq!(
        blocks("|  |  |\n|--|--|\n| d | e |\n| f | g |"),
        ["table(2x2 ll): d¦e⏎f¦g"]
    );
    // Not a table without its rule.
    assert_eq!(blocks("| a | b |\n| c | d |"), ["p: | a | b | | c | d |"]);
    // Cells are inline text: markup in them is read as in a paragraph.
    assert_eq!(
        blocks("| *a* ~~b~~ | <u>c</u> `d` |\n|---|---|\n| [e](https://x.y) | <mark>f</mark> |"),
        ["table(2x2 header ll): [I|a] [S|b]¦[U|c] [C|d]⏎[L=https://x.y|e]¦[H|f]"]
    );
    // The document it is in is in order.
    let imported = import("| a | b |\n|---|---|\n| c | d |\n");
    imported.document.check_invariants().unwrap();
    let table = &imported.document.blocks()[0];
    assert_eq!(table.indent(), 0);
    assert_eq!(table.alignment(), Alignment::Left);
}

#[test]
fn a_markdown_table_comes_in_without_widths() {
    let imported = import("| a | b | c |\n|:--|:-:|--:|\n| 1 | 2 | 3 |\n");
    let table = imported.document.blocks()[0].as_table().unwrap();
    assert!(!table.widths_set());
    assert_eq!(table.widths().as_ref(), [333, 333, 334]);
    // Whatever the length of the cells: no width is guessed.
    let imported = import("| a | a much longer heading than the other |\n|---|---|\n| 1 | 2 |\n");
    let table = imported.document.blocks()[0].as_table().unwrap();
    assert!(!table.widths_set());
    assert_eq!(table.widths().as_ref(), [500, 500]);
    // And so a table of the document, set to widths, is written without them
    // and comes back equal.
    let set = Table::new(2, true).with_widths(Some(&[700, 300]));
    let wide = Block::table_with_cells(
        set,
        vec![
            vec![Block::paragraph("a"), Block::paragraph("b")],
            vec![Block::paragraph("c"), Block::paragraph("d")],
        ],
    );
    let markdown = export(&Document::from_blocks(vec![wide]));
    assert_eq!(markdown, "| a | b |\n| --- | --- |\n| c | d |\n");
    let back = import(&markdown);
    assert!(!back.document.blocks()[0].as_table().unwrap().widths_set());
}

/// What an agent gets when it reads a table and what it writes back is the
/// same table: kind, text, formatting, alignment and header; the widths are
/// the one thing Markdown has no place for.
#[test]
fn a_table_round_trips_through_markdown() {
    let doc = Document::from_blocks(vec![
        Block::paragraph("Costs:"),
        table_of(
            vec![
                vec![Block::paragraph("Item"), Block::paragraph("Price")],
                vec![
                    p(&[("Ink ", plain()), ("black", bold())]),
                    p(&[("12", plain())]),
                ],
            ],
            "lr",
            true,
        ),
        Block::paragraph("Thanks."),
    ]);
    let markdown = export(&doc);
    assert_eq!(
        markdown,
        "Costs:\n\n| Item | Price |\n| --- | ---: |\n| Ink **black** | 12 |\n\nThanks.\n"
    );
    let imported = import(&markdown);
    assert_eq!(imported.warnings, []);
    assert_eq!(imported.document.block_count(), 3);
    for (a, b) in doc.blocks().iter().zip(imported.document.blocks()) {
        same_table_or_text(a, b);
    }
    assert_eq!(export(&imported.document), markdown);
    // Two tables in a row stay two.
    let two = Document::from_blocks(vec![
        grid(&[&["a", "b"], &["c", "d"]], "lc", true),
        grid(&[&["e"]], "r", false),
    ]);
    let markdown = export(&two);
    assert_eq!(
        markdown,
        "| a | b |\n| --- | :---: |\n| c | d |\n\n|  |\n| ---: |\n| e |\n"
    );
    let back = import(&markdown);
    assert_eq!(back.document.block_count(), 2);
    for (a, b) in two.blocks().iter().zip(back.document.blocks()) {
        same_table(a, b);
    }
}

#[track_caller]
fn same_table_or_text(a: &Block, b: &Block) {
    if a.is_table() {
        same_table(a, b);
    } else {
        assert_eq!((a.kind(), a.text()), (b.kind(), b.text()));
    }
}

#[test]
fn a_headerless_table_is_written_with_an_empty_header_and_read_back_without_one() {
    let table = grid(&[&["a", "b"], &["c", "d"]], "lr", false);
    let markdown = export(&Document::from_blocks(vec![table.clone()]));
    assert_eq!(markdown, "|  |  |\n| --- | ---: |\n| a | b |\n| c | d |\n");
    let imported = import(&markdown);
    assert_eq!(imported.warnings, []);
    assert_eq!(describe(&imported), ["table(2x2 lr): a¦b⏎c¦d"]);
    same_table(&table, &imported.document.blocks()[0]);
    // The header it did have is kept.
    let with = grid(&[&["a", "b"], &["c", "d"]], "lr", true);
    let back = import(&export(&Document::from_blocks(vec![with.clone()])));
    same_table(&with, &back.document.blocks()[0]);
}

#[test]
fn pipes_line_breaks_and_formatting_in_cells_round_trip() {
    let attrs = |a: InlineAttrs| a;
    let table = table_of(
        vec![
            vec![
                p(&[("a | b", plain())]),
                p(&[("c ", plain()), ("d | e", code())]),
                p(&[("f", plain()), ("\ng", plain())]),
            ],
            vec![
                p(&[("a back\\|slash", plain())]),
                p(&[("x\\|y", code())]),
                p(&[("pipe ", plain()), ("in a link", link("https://x.y/a|b"))]),
            ],
            vec![
                p(&[
                    ("bold ", attrs(bold())),
                    ("both", attrs(bold().with(InlineStyle::Italic))),
                ]),
                p(&[("under", underline()), (" ", plain()), ("struck", strike())]),
                p(&[("1.", plain())]),
            ],
            vec![
                p(&[("- x", plain())]),
                p(&[("# y", plain())]),
                p(&[("> z", plain())]),
            ],
            vec![
                p(&[("|", plain())]),
                p(&[("||", plain())]),
                p(&[("---", plain())]),
            ],
        ],
        "lcr",
        true,
    );
    let doc = Document::from_blocks(vec![Block::paragraph("Before"), table.clone()]);
    let markdown = export(&doc);
    // A row is one line.
    let lines: Vec<&str> = markdown.lines().collect();
    assert_eq!(lines.len(), 2 + 2 + 4, "{markdown}");
    assert!(lines[2].contains("f<br>g"), "{markdown}");
    let imported = import(&markdown);
    assert_eq!(imported.warnings, [], "{markdown}");
    same_table(&table, &imported.document.blocks()[1]);
    assert_eq!(export(&imported.document), markdown);
    // As a parser reads it, too.
    round_trip(doc.blocks().to_vec());
}

/// A link whose text is its own address is written `<url>` elsewhere; in a
/// cell, an address with a pipe is written `[text](dest)`, because the pipe
/// is escaped there and a parser keeps the backslash in an autolink. Each
/// round trip gave the text and the link one more backslash.
#[test]
fn a_link_that_is_its_own_address_with_a_pipe_round_trips_in_a_cell() {
    let fonts = "https://fonts.googleapis.com/css?family=Roboto|Open+Sans";
    let mail = "mailto:a|b@example.com";
    let plain_url = "https://example.com/x";
    let table = table_of(
        vec![
            vec![p(&[(fonts, link(fonts))]), p(&[(mail, link(mail))])],
            vec![
                p(&[(plain_url, link(plain_url))]),
                p(&[("see ", plain()), (fonts, link(fonts))]),
            ],
        ],
        "ll",
        true,
    );
    let doc = Document::from_blocks(vec![table.clone()]);
    let markdown = export(&doc);
    // Without a pipe the address is still an autolink.
    assert!(markdown.contains(&format!("<{plain_url}>")), "{markdown}");
    assert!(!markdown.contains("<https://fonts"), "{markdown}");
    let mut current = markdown.clone();
    for round in 0..3 {
        let imported = import(&current);
        assert_eq!(imported.warnings, [], "round {round}: {current}");
        same_table(&table, &imported.document.blocks()[0]);
        current = export(&imported.document);
        assert_eq!(current, markdown, "round {round}");
    }
    // Outside a table such an address stays an autolink.
    let outside = export(&Document::from_blocks(vec![p(&[(fonts, link(fonts))])]));
    assert_eq!(outside, format!("<{fonts}>\n"));
}

/// A header whose cells hold white space only (a no-break space, a space,
/// a line break) is a header: it is written so that it is not read as the
/// empty header row that says "no header". Its no-break spaces are kept;
/// the rest of its white space is lost as in any cell, a cell that had
/// some keeping one no-break space.
#[test]
fn a_header_of_white_space_keeps_its_row() {
    for (head, back) in [
        ("\u{a0}", "\u{a0}"),
        ("\u{a0}\u{a0}", "\u{a0}\u{a0}"),
        (" ", "\u{a0}"),
        ("\n", "\u{a0}"),
        (" \u{a0}\t", "\u{a0}"),
    ] {
        let table = |head: &str| {
            table_of(
                vec![
                    vec![Block::paragraph(head), Block::paragraph("")],
                    vec![Block::paragraph("c"), Block::paragraph("d")],
                ],
                "lr",
                true,
            )
        };
        let markdown = export(&Document::from_blocks(vec![table(head)]));
        assert_eq!(
            markdown.lines().next(),
            Some(format!("| {} |  |", "&nbsp;".repeat(back.chars().count())).as_str())
        );
        let imported = import(&markdown);
        assert_eq!(imported.warnings, [], "{markdown}");
        same_table(&table(back), &imported.document.blocks()[0]);
        assert_eq!(export(&imported.document), markdown);
    }
    // A header row with nothing in it is kept too (with its mark, below).
    let empty = grid(&[&["", ""], &["c", "d"]], "ll", true);
    let back = import(&export(&Document::from_blocks(vec![empty.clone()])));
    same_table(&empty, &back.document.blocks()[0]);
}

/// A header row whose cells are all empty (what Insert Table makes) is
/// written with a mark in its first cell, an HTML comment a renderer does
/// not show, so that it is not read as the empty header row that says "no
/// header": an agent that writes back what it read, and a Markdown file
/// imported again, keep the row and the flag. No cell gets a character it
/// did not have. Without the mark an empty header row is still no header,
/// as Markdown from elsewhere means it (the review's R1-F1).
#[test]
fn an_empty_header_row_is_written_with_a_mark_and_kept() {
    let table = grid(&[&["", ""], &["c", "d"]], "lr", true);
    let doc = Document::from_blocks(vec![
        Block::paragraph("intro"),
        table.clone(),
        Block::paragraph("outro"),
    ]);
    let markdown = export(&doc);
    assert_eq!(
        markdown,
        format!("intro\n\n| {EMPTY_HEADER_ROW_MARK} |  |\n| --- | ---: |\n| c | d |\n\noutro\n")
    );
    assert_eq!(EMPTY_HEADER_ROW_MARK, "<!-- header row -->");
    let imported = import(&markdown);
    assert_eq!(imported.warnings, [], "{markdown}");
    same_table(&table, &imported.document.blocks()[1]);
    assert_eq!(describe(&imported)[1], "table(2x2 header lr): ¦⏎c¦d");
    assert_eq!(export(&imported.document), markdown);
    // A table of one column and one row: its header row is all there is.
    let one = grid(&[&[""]], "l", true);
    let markdown = export(&Document::from_blocks(vec![one.clone()]));
    assert_eq!(markdown, format!("| {EMPTY_HEADER_ROW_MARK} |\n| --- |\n"));
    same_table(&one, &import(&markdown).document.blocks()[0]);
    // An empty header row without the mark: no header and no row.
    assert_eq!(
        blocks("|  |  |\n|---|---|\n| c | d |\n"),
        ["table(1x2 ll): c¦d"]
    );
    // The mark in any cell of the head, with or without spaces around it.
    assert_eq!(
        blocks("|  | <!--header row--> |\n|---|---|\n| c | d |\n"),
        ["table(2x2 header ll): ¦⏎c¦d"]
    );
    // Beside text in the head it says nothing more, and leaves nothing.
    assert_eq!(
        blocks(&format!(
            "| a {EMPTY_HEADER_ROW_MARK} | b |\n|---|---|\n| c | d |\n"
        )),
        ["table(2x2 header ll): a¦b⏎c¦d"]
    );
    // Anywhere else it is the HTML comment it is.
    let (b, w) = warned(&format!(
        "| a | b |\n|---|---|\n| {EMPTY_HEADER_ROW_MARK} | d |\n"
    ));
    assert_eq!(b, ["table(2x2 header ll): a¦b⏎¦d"]);
    assert_eq!(w, [ImportWarningKind::HtmlComment]);
    // A table kept as text does not show it.
    let (b, w) = warned(&format!(
        "- item\n\n  | {EMPTY_HEADER_ROW_MARK} |\n  |---|\n  | c |\n"
    ));
    assert!(!b[1].contains("header row"), "{b:?}");
    assert_eq!(w, [ImportWarningKind::Table]);
    // Cells of white space keep their no-break spaces, not the mark.
    let spaced = grid(&[&["\u{a0}", ""], &["c", "d"]], "ll", true);
    assert!(!export(&Document::from_blocks(vec![spaced])).contains("<!--"));
    // A table without a header row is written as before.
    let none = grid(&[&["c", "d"]], "ll", false);
    assert_eq!(
        export(&Document::from_blocks(vec![none])),
        "|  |  |\n| --- | --- |\n| c | d |\n"
    );
}

/// GFM drops the cells of a row past the header's width. Reading never
/// drops a cell's text (`docs/tables-design.md`, 2.4): the table is
/// widened to its widest row, the new columns left aligned with empty
/// cells where a row has none, and a warning says the rows were ragged.
#[test]
fn a_row_wider_than_the_header_widens_the_table() {
    let (b, w) = warned("| Name | Age |\n|---|---|\n| Ada | 36 | London |\n");
    assert_eq!(b, ["table(2x3 header lll): Name¦Age¦⏎Ada¦36¦London"]);
    assert_eq!(w, [ImportWarningKind::RaggedTable]);
    // A short row and a long one; the alignments of the header's columns stay.
    let (b, w) = warned("| a | b |\n|--:|:-:|\n| c |\n| d | e | f |\n");
    assert_eq!(b, ["table(3x3 header rcl): a¦b¦⏎c¦¦⏎d¦e¦f"]);
    assert_eq!(w, [ImportWarningKind::RaggedTable]);
    // Without the pipes at the ends, with formatting and an escaped pipe in
    // the extra cells, and two more cells than the header has.
    let (b, w) = warned("a | b\n--|--\nc | d | **e** \\| f | `g`\n");
    assert_eq!(b, ["table(2x4 header llll): a¦b¦¦⏎c¦d¦[B|e] | f¦[C|g]"]);
    assert_eq!(w, [ImportWarningKind::RaggedTable]);
    // Without a header: still none, and the row is whole.
    let (b, _) = warned("|  |\n|---|\n| x | y |\n");
    assert_eq!(b, ["table(1x2 ll): x¦y"]);
    // The line of the warning is the table's.
    let imported = import("Before.\n\n| a |\n|---|\n| b | c |\n");
    assert_eq!(
        imported
            .warnings
            .iter()
            .map(|w| (w.kind, w.line))
            .collect::<Vec<_>>(),
        [(ImportWarningKind::RaggedTable, 3)]
    );
    assert!(summarize_warnings(&imported.warnings)[0].contains("widened"));
    // Past the limit of columns it is kept as text, with every cell.
    let header = format!(
        "| {} |\n|{}\n",
        vec!["h"; 20].join(" | "),
        "---|".repeat(20)
    );
    let (b, w) = warned(&format!(
        "{header}| {} | last |\n",
        vec!["c"; 20].join(" | ")
    ));
    assert_eq!(b.len(), 1);
    assert!(b[0].starts_with("code: | h"), "{b:?}");
    assert!(b[0].contains("last"), "{b:?}");
    assert_eq!(w, [ImportWarningKind::Table]);
    // A table kept as text in a quote keeps them too.
    let (b, w) = warned("> | a |\n> |---|\n> | b | c |\n");
    assert_eq!(b.len(), 1);
    assert!(b[0].contains('c'), "{b:?}");
    assert!(w.contains(&ImportWarningKind::Table));
    // The images of the extra cells are listed for whoever prepares them.
    assert_eq!(
        markdown_image_sources("| a |\n|---|\n| b | ![x](one.png) |\n"),
        ["one.png"]
    );
    // A row as wide as the header says nothing.
    let (_, w) = warned("| a | b |\n|---|---|\n| c | d |\n| e |\n");
    assert_eq!(w, []);
}

#[test]
fn a_table_in_a_list_or_a_quote_stays_text_with_a_warning() {
    // Inside a list item: a block of the item, as before there were tables.
    let (b, w) = warned("- item\n\n  | a | b |\n  |---|---|\n  | 1 | 2 |\n- next\n");
    assert_eq!(
        b,
        [
            "bullet: item",
            "code+1: | a   | b   |\\n| --- | --- |\\n| 1   | 2   |",
            "bullet: next",
        ]
    );
    assert_eq!(w, [ImportWarningKind::Table]);
    // Inside a quote.
    let (b, w) = warned("> | a | b |\n> |---|---|\n> | 1 | 2 |\n");
    assert_eq!(b, ["code: | a   | b   |\\n| --- | --- |\\n| 1   | 2   |"]);
    assert_eq!(
        w,
        [ImportWarningKind::Table, ImportWarningKind::QuotedBlock]
    );
    // Its images are links, as everywhere else.
    let (b, w) = warned("> | ![x](a.png) |\n> |---|\n");
    assert_eq!(b.len(), 1);
    assert!(b[0].starts_with("code: "), "{b:?}");
    assert!(w.contains(&ImportWarningKind::Table));
    // The line of the warning is the table's.
    let imported = import("x\n\n- item\n\n  | a |\n  |---|\n");
    assert_eq!(imported.warnings.len(), 1);
    assert_eq!(imported.warnings[0].line, 5);
}

#[test]
fn a_table_past_the_limits_stays_text_with_a_warning() {
    // More columns than a table has.
    let columns = 21;
    let row = |cell: &str| format!("| {} |\n", vec![cell; columns].join(" | "));
    let rule = format!("|{}\n", "---|".repeat(columns));
    let markdown = format!("{}{rule}{}", row("h"), row("c"));
    let imported = import(&markdown);
    let described = describe(&imported);
    assert_eq!(described.len(), 1);
    assert!(described[0].starts_with("code: | h"), "{described:?}");
    assert_eq!(
        imported
            .warnings
            .iter()
            .map(|w| (w.kind, w.line))
            .collect::<Vec<_>>(),
        [(ImportWarningKind::Table, 1)]
    );
    // Twenty columns are a table.
    let twenty = format!(
        "| {} |\n|{}\n| {} |\n",
        vec!["h"; 20].join(" | "),
        "---|".repeat(20),
        vec!["c"; 20].join(" | ")
    );
    let described = describe(&import(&twenty));
    assert!(
        described[0].starts_with("table(2x20 header"),
        "{described:?}"
    );
    // More rows than a table has (the header is one of them).
    let mut rows = String::from("| a |\n|---|\n");
    for i in 0..1000 {
        rows.push_str(&format!("| {i} |\n"));
    }
    let imported = import(&rows);
    assert!(describe(&imported)[0].starts_with("code: | a"));
    assert_eq!(imported.warnings.len(), 1);
    assert_eq!(imported.warnings[0].kind, ImportWarningKind::Table);
    // A thousand rows are a table.
    let mut rows = String::from("| a |\n|---|\n");
    for i in 0..999 {
        rows.push_str(&format!("| {i} |\n"));
    }
    let imported = import(&rows);
    assert_eq!(imported.warnings, []);
    assert!(describe(&imported)[0].starts_with("table(1000x1 header l)"));
    // What is kept as text is never lost.
    let text = imported.document.plain_text();
    assert!(text.contains("998"));
    // An empty header row is no row of the table: under one, a thousand
    // rows are a table.
    let mut rows = String::from("|  |\n|---|\n");
    for i in 0..1000 {
        rows.push_str(&format!("| {i} |\n"));
    }
    let imported = import(&rows);
    assert_eq!(imported.warnings, []);
    assert!(describe(&imported)[0].starts_with("table(1000x1 l)"));
    // A table past the limits says what a table in a list says: that it
    // is text, and nothing about what its cells held, although they were
    // read as cells until its end. The resolver hears of its images all
    // the same.
    let mut rows = String::from(
        "| ![a](gone.png) [^n] <b>x</b> |\n|---|\n| ![b](drawing.svg) |\n| ![c](harbour.jpg) |\n",
    );
    for i in 0..1000 {
        rows.push_str(&format!("| {i} |\n"));
    }
    rows.push_str("\nafter ![d](gone.png)\n");
    let mut library = Library::default();
    let imported = import_images_with(&rows, &MarkdownImportOptions::default(), &mut library);
    let described = describe(&imported);
    assert_eq!(described.len(), 2, "{described:?}");
    assert!(described[0].starts_with("code: "), "{described:?}");
    assert_eq!(
        imported.warnings.iter().map(|w| w.kind).collect::<Vec<_>>(),
        [ImportWarningKind::Table, ImportWarningKind::ImageNotFound]
    );
    assert_eq!(
        imported
            .image_problems
            .iter()
            .map(|p| p.source.as_str())
            .collect::<Vec<_>>(),
        ["gone.png"]
    );
    assert_eq!(imported.image_problems[0].line, 1006);
    assert_eq!(
        library.asked,
        ["gone.png", "drawing.svg", "harbour.jpg", "gone.png"]
    );
}

#[test]
fn images_become_links() {
    let (b, w) = warned(
        "![A cat](cat.png) and ![](https://example.com/x.png) and [![badge](b.svg)](https://ci)",
    );
    assert_eq!(
        b,
        [
            "p: [L=cat.png|A cat] and [L=https://example.com/x.png|https://example.com/x.png] and [L=b.svg|badge]"
        ]
    );
    assert_eq!(w, [ImportWarningKind::Image]);
    let (b, w) = warned("text\n\n![*styled* alt](a.png \"title\")\n");
    assert_eq!(b, ["p: text", "p: [I L=a.png|styled][L=a.png| alt]"]);
    assert_eq!(w, [ImportWarningKind::Image]);
}

// ----- images -----------------------------------------------------------------------------

/// A library for the tests: what a caller of the importer knows about the
/// destinations of images, and a record of what it was asked.
#[derive(Default)]
struct Library {
    /// The images of the document that is being written into.
    known: KnownImages,
    asked: Vec<String>,
}

/// A photograph, 1600 × 1067 pixels at 144 to the inch: wider than a page.
fn harbour() -> Image {
    Image::new(image_id("3f2a"), (1600, 1067), 144)
}

/// 800 × 500 pixels at 144 to the inch: 400 × 250 points.
fn drawing() -> Image {
    Image::new(image_id("00ff"), (800, 500), 144)
}

/// A screenshot of a phone, 1170 × 2532 pixels: as wide as a page it
/// would be taller than one.
fn phone() -> Image {
    Image::new(image_id("abcd"), (1170, 2532), 144)
}

const SVG: &str =
    "drawing.svg is an SVG file. Images can be PNG, JPEG, GIF, HEIC, TIFF, WebP or BMP.";

impl ImageResolver for Library {
    fn resolve(&mut self, source: &str) -> ImageResolution {
        self.asked.push(source.to_string());
        if let Some(known) = self.known.known(source) {
            return known;
        }
        let stored = |image: Image| ImageResolution::Stored {
            image,
            width: None,
            alignment: None,
        };
        match source {
            "harbour.jpg" | "my pictures/harbour (1).jpg" => stored(harbour()),
            "drawing.png" => stored(drawing()),
            "phone.png" => stored(phone()),
            // A resolver that knows how the image should be shown.
            "placed.png" => ImageResolution::Stored {
                image: Image {
                    description: "What the library says it shows".into(),
                    ..drawing()
                },
                width: Some(ImageWidth::from_percent(40)),
                alignment: Some(Alignment::Center),
            },
            "gone.png" | "/Users/someone/gone.png" => ImageResolution::NotFound,
            "drawing.svg" => ImageResolution::Unsupported(SVG.to_string()),
            _ => ImageResolution::Remote,
        }
    }
}

fn import_images_with(
    markdown: &str,
    options: &MarkdownImportOptions,
    resolver: &mut dyn ImageResolver,
) -> Imported {
    let imported = from_markdown_with_images(markdown, options, resolver);
    imported
        .document
        .check_invariants()
        .unwrap_or_else(|e| panic!("{e}\nfor:\n{markdown}"));
    assert_eq!(imported.document.settings(), &options.settings);
    assert_eq!(imported.is_empty(), imported.fragment().blocks().is_empty());
    assert_eq!(imported.blocks().len(), imported.fragment().blocks().len());
    imported
}

/// The blocks and the kinds of the warnings of Markdown imported with the
/// test library, which must have been asked for every image in order.
#[track_caller]
fn with_library(markdown: &str) -> (Vec<String>, Vec<ImportWarningKind>) {
    let mut library = Library::default();
    let imported = import_images_with(markdown, &MarkdownImportOptions::default(), &mut library);
    assert_eq!(
        library.asked,
        markdown_image_sources(markdown),
        "{markdown}"
    );
    let kinds = imported.warnings.iter().map(|w| w.kind).collect();
    (describe(&imported), kinds)
}

#[test]
fn an_image_alone_in_its_paragraph_is_an_image() {
    let (b, w) = with_library("Before.\n\n![The harbour at dusk](harbour.jpg)\n\nAfter.\n");
    assert_eq!(
        b,
        [
            "p: Before.",
            "image(3f2a 1000): The harbour at dusk",
            "p: After."
        ]
    );
    assert_eq!(w, []);
    // The only thing in the text; without a description; with spaces and
    // line ends around it.
    assert_eq!(with_library("![](harbour.jpg)").0, ["image(3f2a 1000)"]);
    assert_eq!(
        with_library("\n\n   ![ The harbour ](harbour.jpg)   \n\n").0,
        ["image(3f2a 1000): The harbour"]
    );
    // Markup around it and inside its description leaves nothing behind.
    let (b, w) = with_library("**![The *harbour* at `dusk`](harbour.jpg)**\n");
    assert_eq!(b, ["image(3f2a 1000): The harbour at dusk"]);
    assert_eq!(w, []);
    // Two paragraphs, two images; one image used twice.
    assert_eq!(
        with_library("![a](harbour.jpg)\n\n![b](drawing.png)\n\n![c](harbour.jpg)\n").0,
        [
            "image(3f2a 1000): a",
            "image(00ff 886): b",
            "image(3f2a 1000): c"
        ]
    );
    // A destination in angle brackets, with a space and brackets in it.
    let (b, w) = with_library("![Harbour](<my pictures/harbour (1).jpg>)\n");
    assert_eq!(b, ["image(3f2a 1000): Harbour"]);
    assert_eq!(w, []);
    // A reference-style image.
    let (b, w) = with_library("![Harbour][h]\n\n[h]: harbour.jpg\n");
    assert_eq!(b, ["image(3f2a 1000): Harbour"]);
    assert_eq!(w, []);
    // The blocks around it are what they were.
    let (b, w) = with_library(
        "# Title\n\n![a](harbour.jpg)\n\n- one\n- two\n\n![b](harbour.jpg)\n\n- three\n\n> quote\n\n![c](harbour.jpg)\n\n---\n",
    );
    assert_eq!(
        b,
        [
            "h1: Title",
            "image(3f2a 1000): a",
            "bullet: one",
            "bullet: two",
            "image(3f2a 1000): b",
            "bullet: three",
            "quote: quote",
            "image(3f2a 1000): c",
            "divider"
        ]
    );
    assert_eq!(w, []);
}

#[test]
fn an_image_inside_a_line_of_text_goes_onto_a_line_of_its_own() {
    let (b, w) = with_library("See ![the harbour](harbour.jpg) at dusk.\n");
    assert_eq!(
        b,
        ["p: See", "image(3f2a 1000): the harbour", "p: at dusk."]
    );
    assert_eq!(w, [ImportWarningKind::ImageInText]);
    // Text only before it, and only after it.
    let (b, w) = with_library("Figure 1: ![the harbour](harbour.jpg)\n");
    assert_eq!(b, ["p: Figure 1:", "image(3f2a 1000): the harbour"]);
    assert_eq!(w, [ImportWarningKind::ImageInText]);
    let (b, w) = with_library("![the harbour](harbour.jpg)\nFigure 1\n");
    assert_eq!(b, ["image(3f2a 1000): the harbour", "p: Figure 1"]);
    assert_eq!(w, [ImportWarningKind::ImageInText]);
    // Two images in one line, and the formatting that runs across them.
    let (b, w) = with_library("**a ![x](harbour.jpg) b ![y](drawing.png) c**\n");
    assert_eq!(
        b,
        [
            "p: [B|a]",
            "image(3f2a 1000): x",
            "p: [B|b]",
            "image(00ff 886): y",
            "p: [B|c]"
        ]
    );
    assert_eq!(w, [ImportWarningKind::ImageInText]);
    // Two images side by side with nothing else: two images, no text.
    let (b, w) = with_library("![x](harbour.jpg) ![y](drawing.png)\n");
    assert_eq!(b, ["image(3f2a 1000): x", "image(00ff 886): y"]);
    assert_eq!(w, []);
    // An aligned paragraph keeps its alignment on both sides, and gives it
    // to the image.
    let (b, w) = with_library("<div align=\"center\">\n\nleft ![x](harbour.jpg) right\n\n</div>\n");
    assert_eq!(
        b,
        [
            "p (center): left",
            "image(3f2a 1000) (center): x",
            "p (center): right"
        ]
    );
    assert_eq!(w, [ImportWarningKind::ImageInText]);
    // The lines of the warnings are the lines of the images.
    let mut library = Library::default();
    let imported = import_images_with(
        "text\n\na ![x](harbour.jpg)\nb ![y](harbour.jpg) c\n\n![alone](harbour.jpg)\n\nd ![z](harbour.jpg)\n",
        &MarkdownImportOptions::default(),
        &mut library,
    );
    let lines: Vec<(ImportWarningKind, usize)> =
        imported.warnings.iter().map(|w| (w.kind, w.line)).collect();
    assert_eq!(
        lines,
        [
            (ImportWarningKind::ImageInText, 3),
            (ImportWarningKind::ImageInText, 4),
            (ImportWarningKind::ImageInText, 8)
        ]
    );
    assert_eq!(
        summarize_warnings(&imported.warnings),
        ["3 images inside lines of text were put on lines of their own: lines 3, 4 and 8"]
    );
}

#[test]
fn an_image_in_a_list_item() {
    // All the item holds: the image stands in its place.
    let (b, w) = with_library("- one\n- ![x](harbour.jpg)\n- three\n");
    assert_eq!(b, ["bullet: one", "image(3f2a 1000): x", "bullet: three"]);
    assert_eq!(w, []);
    let (b, w) = with_library("1. ![x](harbour.jpg)\n");
    assert_eq!(b, ["image(3f2a 1000): x"]);
    assert_eq!(w, []);
    // With text in the item: the item keeps what came before the image,
    // and what came after is a paragraph under it.
    let (b, w) = with_library("- one ![x](harbour.jpg) more\n- two\n");
    assert_eq!(
        b,
        [
            "bullet: one",
            "image(3f2a 1000): x",
            "p+1: more",
            "bullet: two"
        ]
    );
    assert_eq!(w, [ImportWarningKind::ImageInText]);
    // A to-do keeps its box, and the caller is told that the image left it.
    let (b, w) = with_library("- [x] ![x](harbour.jpg)\n");
    assert_eq!(b, ["todo[x]", "image(3f2a 1000): x"]);
    assert_eq!(w, [ImportWarningKind::ImageInText]);
    // A paragraph of its own inside an item: the item stays, the image
    // has no indent.
    let (b, w) = with_library("- one\n\n  ![x](harbour.jpg)\n\n  more\n- two\n");
    assert_eq!(
        b,
        [
            "bullet: one",
            "image(3f2a 1000): x",
            "p+1: more",
            "bullet: two"
        ]
    );
    assert_eq!(w, []);
    // An item that was empty before any image came stays what it was.
    let (b, w) = with_library("-\n\n![x](harbour.jpg)\n");
    assert_eq!(b, ["bullet", "image(3f2a 1000): x"]);
    assert_eq!(w, []);
}

#[test]
fn an_image_where_none_can_stand_stays_a_link() {
    // A heading, a quote, a table: as before there were images, whatever
    // the library knows.
    let (b, w) = with_library("# Title ![logo](harbour.jpg)\n");
    assert_eq!(b, ["h1: Title [L=harbour.jpg|logo]"]);
    assert_eq!(w, [ImportWarningKind::Image]);
    let (b, w) = with_library("> ![in a quote](harbour.jpg)\n");
    assert_eq!(b, ["quote: [L=harbour.jpg|in a quote]"]);
    assert_eq!(w, [ImportWarningKind::Image]);
    let (b, w) = with_library("| a | b |\n|---|---|\n| ![cell](harbour.jpg) | x |\n");
    assert_eq!(b, ["table(2x2 header ll): a¦b⏎[L=harbour.jpg|cell]¦x"]);
    assert_eq!(w, [ImportWarningKind::Image]);
    // An image inside the description of an image is part of the
    // description.
    let (b, w) = with_library("![outer ![inner](drawing.png) text](harbour.jpg)\n");
    assert_eq!(b, ["image(3f2a 1000): outer inner text"]);
    assert_eq!(w, []);
    // Inside a list in a quote the quote is gone already, and the image
    // can stand.
    let (b, w) = with_library("> - ![x](harbour.jpg)\n");
    assert_eq!(b, ["image(3f2a 1000): x"]);
    assert_eq!(w, [ImportWarningKind::QuotedBlock]);
    assert_eq!(
        summarize_warnings(&from_markdown("# ![a](b.png)", &Default::default()).warnings),
        [
            "an image was kept as a link to it (it is at an address on the network, or inside a heading, a quote or a table): line 1"
        ]
    );
}

#[test]
fn a_link_around_an_image_is_left_out() {
    let (b, w) = with_library("[![The harbour](harbour.jpg)](https://example.com)\n");
    assert_eq!(b, ["image(3f2a 1000): The harbour"]);
    assert_eq!(w, [ImportWarningKind::ImageLink]);
    // The text of the link keeps the link.
    let (b, w) = with_library("[see ![The harbour](harbour.jpg) here](https://example.com)\n");
    assert_eq!(
        b,
        [
            "p: [L=https://example.com|see]",
            "image(3f2a 1000): The harbour",
            "p: [L=https://example.com|here]"
        ]
    );
    assert_eq!(
        w,
        [ImportWarningKind::ImageLink, ImportWarningKind::ImageInText]
    );
    let (b, w) = with_library("<a href=\"https://example.com\">![x](harbour.jpg)</a>\n");
    assert_eq!(b, ["image(3f2a 1000): x"]);
    assert_eq!(w, [ImportWarningKind::ImageLink]);
    // An image that stays a link inside a link is the link it was before.
    let (b, w) = with_library("[![badge](https://ci/badge.svg)](https://ci)\n");
    assert_eq!(b, ["p: [L=https://ci/badge.svg|badge]"]);
    assert_eq!(w, [ImportWarningKind::Image]);
}

#[test]
fn the_description_of_an_imported_image() {
    // The alternative text; the title when there is no other; what the
    // library says when the text says nothing.
    assert_eq!(
        with_library("![Alt text](drawing.png)").0,
        ["image(00ff 886): Alt text"]
    );
    let (b, w) = with_library("![](drawing.png \"A title\")");
    assert_eq!(b, ["image(00ff 886): A title"]);
    assert_eq!(w, []);
    let (b, w) = with_library("![Alt text](drawing.png \"A title\")");
    assert_eq!(b, ["image(00ff 886): Alt text"]);
    assert_eq!(w, [ImportWarningKind::LinkTitle]);
    assert_eq!(
        with_library("![](placed.png)").0,
        ["image(00ff 400) (center): What the library says it shows"]
    );
    assert_eq!(
        with_library("![What the text says](placed.png)").0,
        ["image(00ff 400) (center): What the text says"]
    );
    // One line, whatever the Markdown has: a line end, a hard break, a tag.
    assert_eq!(
        with_library("![two\nlines](drawing.png)").0,
        ["image(00ff 886): two lines"]
    );
    assert_eq!(
        with_library("![hard\\\nbreak and<br>a tag <b>bold</b>](drawing.png)").0,
        ["image(00ff 886): hard break and a tag bold"]
    );
    // Escapes and entities are read as in any text.
    assert_eq!(
        with_library("![a \\] b \\[ c &amp; \\*d\\*](drawing.png)").0,
        ["image(00ff 886): a ] b [ c & *d*"]
    );
    // Longer than a description can be: cut by the block.
    let long = "word ".repeat(400);
    let mut library = Library::default();
    let imported = import_images_with(
        &format!("![{long}](drawing.png)"),
        &MarkdownImportOptions::default(),
        &mut library,
    );
    let description = &imported.document.blocks()[0]
        .as_image()
        .unwrap()
        .description;
    assert_eq!(
        description.chars().count(),
        Image::MAX_DESCRIPTION_CHARS - 1
    );
    assert!(description.ends_with("word"));
}

#[test]
fn an_image_without_a_width_gets_its_original_size_on_the_page() {
    let width_on = |source: &str, page: PageSetup| {
        let options = MarkdownImportOptions {
            settings: DocumentSettings {
                page,
                ..DocumentSettings::default()
            },
            ..Default::default()
        };
        let mut library = Library::default();
        let imported = import_images_with(&format!("![]({source})"), &options, &mut library);
        let block = &imported.document.blocks()[0];
        // Left, unless the resolver says where.
        let expected = if source == "placed.png" {
            Alignment::Center
        } else {
            Alignment::Left
        };
        assert_eq!(block.alignment(), expected);
        block.as_image().unwrap().width.thousandths()
    };
    let a4 = PageSetup::default();
    // 400 points in a column of 451.276.
    assert_eq!(width_on("drawing.png", a4), 886);
    assert_eq!(drawing().original_width(&a4).thousandths(), 886);
    // Wider than the column: the column.
    assert_eq!(width_on("harbour.jpg", a4), 1000);
    // As wide as the column it would be taller than the page: the share at
    // which it fits.
    assert_eq!(width_on("phone.png", a4), 713);
    assert_eq!(phone().max_width(&a4).thousandths(), 713);
    // Another page, another share: US Letter with half-inch margins has a
    // column of 540 points and a text area 720 high.
    let letter = PageSetup {
        paper: PaperSize::UsLetter,
        margins: Margins::uniform(36.0),
        ..PageSetup::default()
    };
    assert_eq!(width_on("drawing.png", letter), 741);
    assert_eq!(width_on("phone.png", letter), 616);
    assert_eq!(phone().original_width(&letter).thousandths(), 616);
    // A resolver that says the width is taken at its word.
    assert_eq!(width_on("placed.png", a4), 400);
    assert_eq!(width_on("placed.png", letter), 400);
}

#[test]
fn images_that_could_not_be_used_stay_links_and_say_why() {
    let markdown = "![Gone](gone.png)\n\n![A drawing](drawing.svg) in text\n\n![Far](https://example.com/far.png)\n\n\
                    ![Unknown](image:3f2a0000000000000000000000000000)\n\n![](</Users/someone/gone.png>)\n";
    let mut library = Library::default();
    let imported = import_images_with(markdown, &MarkdownImportOptions::default(), &mut library);
    assert_eq!(
        describe(&imported),
        [
            "p: [L=gone.png|Gone]",
            "p: [L=drawing.svg|A drawing] in text",
            "p: [L=https://example.com/far.png|Far]",
            "p: [L=image:3f2a0000000000000000000000000000|Unknown]",
            "p: [L=/Users/someone/gone.png|/Users/someone/gone.png]",
        ]
    );
    let warnings: Vec<(ImportWarningKind, usize)> =
        imported.warnings.iter().map(|w| (w.kind, w.line)).collect();
    assert_eq!(
        warnings,
        [
            (ImportWarningKind::ImageNotFound, 1),
            (ImportWarningKind::ImageUnsupported, 3),
            (ImportWarningKind::Image, 5),
            (ImportWarningKind::Image, 7),
            (ImportWarningKind::ImageNotFound, 9),
        ]
    );
    assert_eq!(
        imported.image_problems,
        [
            ImageProblem {
                source: "gone.png".into(),
                line: 1,
                sentence: None
            },
            ImageProblem {
                source: "drawing.svg".into(),
                line: 3,
                sentence: Some(SVG.into())
            },
            ImageProblem {
                source: "/Users/someone/gone.png".into(),
                line: 9,
                sentence: None
            },
        ]
    );
    assert_eq!(
        summarize_warnings(&imported.warnings),
        [
            "2 image files were not found and were kept as links: lines 1 and 9",
            "an image file could not be used and was kept as a link: line 3",
            "2 images were kept as links to them (they are at addresses on the network, or inside headings, quotes or tables): lines 5 and 7",
        ]
    );
    assert_eq!(library.asked, markdown_image_sources(markdown));
    // Without a resolver every image is a link and nothing is a problem.
    let plain = import(markdown);
    assert_eq!(describe(&plain), describe(&imported));
    assert!(
        plain
            .warnings
            .iter()
            .all(|w| w.kind == ImportWarningKind::Image)
    );
    assert_eq!(plain.image_problems, []);
    // A file that is not found in a heading is still a file that is not
    // found.
    let mut library = Library::default();
    let imported = import_images_with("# ![x](gone.png)", &Default::default(), &mut library);
    assert_eq!(imported.warnings[0].kind, ImportWarningKind::ImageNotFound);
    assert_eq!(imported.image_problems.len(), 1);
}

#[test]
fn the_images_of_a_text_are_listed_as_the_resolver_is_asked() {
    let markdown = "![a](one.png) and ![b](<my pictures/two (2).jpg>) and ![c](three\\(3\\).gif \"title\")\n\n\
                    # ![d](image:00ff0000000000000000000000000000)\n\n> ![e](https://example.com/e.png?x=1&amp;y=2)\n\n\
                    | ![f](in/a/table.png) |\n|---|\n\n- [![g](linked.png)](https://example.com)\n\n\
                    ![h ![i](inner.png)](outer.png)\n\n![j][ref] and ![k](one.png)\n\n```\n![not](code.png)\n```\n\n\
                    `![not](code-span.png)` \\![not](escaped.png) <img src=\"not.png\">\n\n[ref]: by/reference.png\n";
    let expected = [
        "one.png",
        "my pictures/two (2).jpg",
        "three(3).gif",
        "image:00ff0000000000000000000000000000",
        "https://example.com/e.png?x=1&y=2",
        "in/a/table.png",
        "linked.png",
        "outer.png",
        "inner.png",
        "by/reference.png",
        "one.png",
    ];
    assert_eq!(markdown_image_sources(markdown), expected);
    // The resolver hears the same, whatever becomes of each image.
    let mut library = Library::default();
    import_images_with(markdown, &MarkdownImportOptions::default(), &mut library);
    assert_eq!(library.asked, expected);
    // Line ends of every kind, a byte order mark, front matter.
    assert_eq!(
        markdown_image_sources(
            "\u{feff}---\r\ntitle: ![no](front.png)\r\n---\r\n\r\n![yes](body.png)\r\n"
        ),
        ["body.png"]
    );
    assert_eq!(markdown_image_sources(""), Vec::<String>::new());
    assert_eq!(
        markdown_image_sources("no images [here](link.png)"),
        Vec::<String>::new()
    );
    assert_eq!(image_reference(expected[3]), Some(image_id("00ff")));
}

/// A document with every way an image can be held, as an agent meets it.
fn album() -> Document {
    let small = Image {
        width: ImageWidth::from_percent(25),
        description: "The harbour, small".into(),
        ..harbour()
    };
    let large = Image {
        width: ImageWidth::from_percent(75),
        description: "The harbour, large".into(),
        ..harbour()
    };
    let plain = Image {
        width: ImageWidth::from_percent(50),
        ..drawing()
    };
    Document::from_blocks(vec![
        Block::with_text(BlockKind::heading(1), "Album"),
        Block::image(small),
        Block::paragraph("Between."),
        Block::image(large).with_alignment(Alignment::Center),
        Block::image(plain).with_alignment(Alignment::Right),
    ])
}

#[test]
fn an_image_the_document_holds_comes_back_as_it_was() {
    let doc = album();
    let markdown = export(&doc);
    assert_eq!(
        markdown,
        "# Album\n\n![The harbour, small](image:3f2a0000000000000000000000000000)\n\nBetween.\n\n\
         ![The harbour, large](image:3f2a0000000000000000000000000000)\n\n![](image:00ff0000000000000000000000000000)\n"
    );
    // Width, alignment and description are in no Markdown; the pixel size
    // and the density neither.
    let mut known = KnownImages::of(&doc);
    let imported = import_images_with(&markdown, &MarkdownImportOptions::default(), &mut known);
    assert_eq!(imported.warnings, []);
    assert_eq!(
        describe(&imported),
        [
            "h1: Album",
            "image(3f2a 250): The harbour, small",
            "p: Between.",
            "image(3f2a 750) (center): The harbour, large",
            "image(00ff 500) (right)"
        ]
    );
    for (before, after) in doc.blocks().iter().zip(imported.document.blocks()) {
        assert_eq!(before.kind(), after.kind());
        assert_eq!(before.alignment(), after.alignment());
    }

    // The same picture twice: the first reference is the first use, the
    // second the second, and a third the second again.
    let rewritten = "![](image:3f2a0000000000000000000000000000)\n\n![Now described](image:3f2a0000000000000000000000000000)\n\n\
                     New text.\n\n![](image:3f2a0000000000000000000000000000)\n";
    known.rewind();
    let imported = import_images_with(rewritten, &MarkdownImportOptions::default(), &mut known);
    assert_eq!(
        describe(&imported),
        [
            // No description in the text: the one it had.
            "image(3f2a 250): The harbour, small",
            "image(3f2a 750) (center): Now described",
            "p: New text.",
            "image(3f2a 750) (center): The harbour, large",
        ]
    );
    assert_eq!(imported.warnings, []);

    // The two in the other order are the two in the other order: what the
    // n-th reference is goes by the document, not by the description.
    let swapped = "![The harbour, large](image:3f2a0000000000000000000000000000)\n\n![The harbour, small](image:3f2a0000000000000000000000000000)\n";
    known.rewind();
    let imported = import_images_with(swapped, &MarkdownImportOptions::default(), &mut known);
    assert_eq!(
        describe(&imported),
        [
            "image(3f2a 250): The harbour, large",
            "image(3f2a 750) (center): The harbour, small"
        ]
    );

    // An id the document does not hold is not this resolver's to answer.
    let imported = import_images_with(
        "![Other](image:abcd0000000000000000000000000000)",
        &MarkdownImportOptions::default(),
        &mut known,
    );
    assert_eq!(
        describe(&imported),
        ["p: [L=image:abcd0000000000000000000000000000|Other]"]
    );
    assert_eq!(imported.warnings[0].kind, ImportWarningKind::Image);
}

#[test]
fn what_the_text_says_about_alignment_wins_and_a_text_that_says_nothing_keeps_it() {
    let doc = album();
    let reference = "![x](image:3f2a0000000000000000000000000000)";
    let centred = "![x](image:00ff0000000000000000000000000000)";
    let alignments = |markdown: &str| -> Vec<&'static str> {
        let mut known = KnownImages::of(&doc);
        let imported = import_images_with(markdown, &MarkdownImportOptions::default(), &mut known);
        assert_eq!(imported.warnings, [], "{markdown}");
        imported
            .document
            .blocks()
            .iter()
            .filter(|b| b.kind().is_image())
            .map(|b| b.alignment().name())
            .collect()
    };
    // Nothing said: left, centre as the document had them (the first and
    // the second use of the harbour), right for the drawing.
    assert_eq!(
        alignments(&format!("{reference}\n\n{reference}\n\n{centred}\n")),
        ["left", "center", "right"]
    );
    // A div around a known image says where it stands now.
    assert_eq!(
        alignments(&format!(
            "<div align=\"right\">\n\n{reference}\n\n</div>\n\n<div align=\"left\">\n\n{reference}\n\n</div>\n\n\
             <div align=\"center\">\n\n{centred}\n\n</div>\n"
        )),
        ["right", "left", "center"]
    );
    // The image the document had centred, with a div that says right.
    assert_eq!(
        alignments(&format!(
            "{reference}\n\n<div align=\"right\">\n\n{reference}\n\n</div>\n"
        )),
        ["left", "right"]
    );
    // An image cannot be justified: a div that says so says nothing.
    assert_eq!(
        alignments(&format!(
            "<div align=\"justify\">\n\n{reference}\n\n{reference}\n\n</div>\n"
        )),
        ["left", "center"]
    );
    // What the exporter writes with alignment kept reads back.
    let options = MarkdownOptions {
        alignment: true,
        ..Default::default()
    };
    let markdown = to_markdown(&ExportSource::from(&doc), &options);
    assert!(markdown.contains("<div align=\"center\">\n\n![The harbour, large]"));
    assert_eq!(alignments(&markdown), ["left", "center", "right"]);
}

/// Inserts images between the top-level blocks of `doc`: where the
/// exporter writes them and a reader finds them again.
fn with_images(doc: &Document, rng: &mut Rng) -> Document {
    let mut blocks: Vec<Block> = Vec::new();
    let image = |rng: &mut Rng| {
        let base = [harbour(), drawing(), phone()][rng.below(3)].clone();
        let pieces = rng.below(4);
        let description = match rng.below(3) {
            0 => String::new(),
            1 => clean_words(rng, pieces.max(1)),
            _ => adv_text(rng, pieces),
        };
        let alignment = [Alignment::Left, Alignment::Center, Alignment::Right][rng.below(3)];
        Block::image(Image {
            width: ImageWidth::new(50 + rng.below(951) as u16),
            description,
            ..base
        })
        .with_alignment(alignment)
    };
    for block in doc.blocks() {
        if block.indent() == 0 {
            while rng.chance(30) {
                blocks.push(image(rng));
            }
        }
        blocks.push(block.clone());
    }
    while rng.chance(40) {
        blocks.push(image(rng));
    }
    Document::from_blocks(blocks)
}

/// A document with images that is exported and imported, with the
/// document's own images known, comes back block for block: every image
/// with its id, pixel size, density, width, alignment and description.
#[test]
fn exported_documents_with_images_come_back() {
    for seed in 1..=seeds(3000) {
        let mut rng = Rng(seed.wrapping_mul(0xD6E8_FEB8_6659_FD93) | 1);
        let doc = with_images(&clean_document(&mut rng), &mut rng);
        // With the alignment written, and without (where the text blocks
        // lose theirs and the images keep it through what is known).
        let written = seed % 2 == 0;
        let options = MarkdownOptions {
            alignment: written,
            ..full_options()
        };
        let markdown = to_markdown(&ExportSource::from(&doc), &options);
        let mut known = KnownImages::of(&doc);
        let imported = import_images_with(&markdown, &MarkdownImportOptions::default(), &mut known);
        let back = &imported.document;
        let fail = |what: &str| -> ! {
            panic!(
                "seed {seed}: {what}\n--- markdown ---\n{markdown}\n--- document ---\n{}\n--- came back ---\n{}",
                doc.blocks()
                    .iter()
                    .map(describe_block)
                    .collect::<Vec<_>>()
                    .join("\n"),
                back.blocks()
                    .iter()
                    .map(describe_block)
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        };
        if !imported.warnings.is_empty() {
            fail(&format!("warnings {:?}", imported.warnings));
        }
        if back.block_count() != doc.block_count() {
            fail("another number of blocks");
        }
        for (a, b) in doc.blocks().iter().zip(back.blocks()) {
            let aligned = written || a.kind().is_image();
            if a.kind() != b.kind()
                || a.indent() != b.indent()
                || (aligned && a.alignment() != b.alignment())
                || a.text() != b.text()
                || cells(a) != cells(b)
            {
                fail(&format!(
                    "{} came back as {}",
                    describe_block(a),
                    describe_block(b)
                ));
            }
        }
        let again = to_markdown(&ExportSource::from(back), &options);
        if again != markdown {
            fail(&format!("exported again:\n{again}"));
        }
    }
}

/// A resolver for which every destination is a stored image, named after
/// the destination: every image of a text that can stand becomes one.
#[derive(Default)]
struct Everything {
    asked: Vec<String>,
}

impl ImageResolver for Everything {
    fn resolve(&mut self, source: &str) -> ImageResolution {
        self.asked.push(source.to_string());
        let mut id = [0u8; 16];
        for (i, byte) in source.bytes().enumerate() {
            id[i % 16] = id[i % 16].wrapping_mul(31).wrapping_add(byte);
        }
        ImageResolution::Stored {
            image: Image::new(ImageId::from_bytes(id), (640, 480), 72),
            width: None,
            alignment: None,
        }
    }
}

/// Markdown of every shape with images in every place, all of them
/// resolved: the resolver is asked for each image once and in order, the
/// result is a valid document, and writing it and reading it again (with
/// the images it holds known) is stable.
#[test]
fn markdown_with_images_everywhere_is_stable_from_the_second_pass() {
    for seed in 1..=seeds(3000) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut source = markdown_soup(&mut rng);
        // More images than the soup has by itself, in more places.
        for _ in 0..rng.below(4) {
            let image = rng.pick(&[
                "![x](a.png)",
                "\n\n![alone](b.png)\n\n",
                "- ![in an item](c.png)\n",
                "[![linked](d.png)](u:2)",
                "![](<e f.png>)",
                "> ![quoted](g.png)\n",
                "# ![heading](h.png)\n",
                "![a ![b](i.png) c](j.png \"t\")",
                "<div align=\"right\">\n\n![r](k.png)\n\n</div>\n\n",
                "![*styled* `alt`](l.png) text",
            ]);
            let mut at = rng.below(source.len() + 1);
            while !source.is_char_boundary(at) {
                at -= 1;
            }
            source.insert_str(at, image);
        }
        let mut everything = Everything::default();
        let first = import_images_with(&source, &MarkdownImportOptions::default(), &mut everything);
        assert_eq!(
            everything.asked,
            markdown_image_sources(&source),
            "seed {seed}:\n{source}"
        );
        assert_eq!(first.image_problems, [], "seed {seed}");
        let once = export(&first.document);
        let mut known = KnownImages::of(&first.document);
        let second = import_images_with(&once, &MarkdownImportOptions::default(), &mut known);
        let twice = export(&second.document);
        if once != twice {
            panic!(
                "seed {seed}: not stable\n--- source ---\n{source}\n--- first pass ---\n{once}\n--- second pass ---\n{twice}\n--- first document ---\n{}\n--- second document ---\n{}",
                describe(&first).join("\n"),
                describe(&second).join("\n"),
            );
        }
        // Every image of the first document is in the second as it was.
        let images = |imported: &Imported| -> Vec<(Image, Alignment)> {
            imported
                .blocks()
                .iter()
                .filter_map(|b| Some((b.as_image()?.clone(), b.alignment())))
                .collect()
        };
        assert_eq!(
            images(&first),
            images(&second),
            "seed {seed}:\n{source}\n---\n{once}"
        );
        // Without a resolver the same text has no image and is what it
        // always was.
        let plain = import(&source);
        assert!(plain.blocks().iter().all(|b| !b.kind().is_image()));
    }
}

/// Any string is some Markdown, also for an importer that is told that
/// every image is stored: text made of the characters of image syntax
/// imports to a valid document, the resolver hears of every image the
/// listing names, and what comes out is stable from the second pass on.
#[test]
fn arbitrary_text_with_images_imports() {
    const CHARS: &[&str] = &[
        "!",
        "!",
        "[",
        "[",
        "]",
        "]",
        "(",
        "(",
        ")",
        ")",
        "<",
        ">",
        " ",
        " ",
        "\n",
        "\n",
        "a",
        "b",
        "\"",
        "\\",
        "-",
        "#",
        "> ",
        "*",
        "|",
        "`",
        "![",
        "](",
        "![](",
        "x.png",
        ")\n",
        "\n\n",
        "1. ",
        "- ",
        "---",
        "é",
        "\t",
        "\r\n",
        "</div>",
        "<div align=\"center\">",
    ];
    for seed in 1..=seeds(3000) {
        let mut rng = Rng(seed.wrapping_mul(0xC2B2_AE3D_27D4_EB4F) | 1);
        let source: String = (0..rng.below(60)).map(|_| rng.pick(CHARS)).collect();
        let mut everything = Everything::default();
        let first = import_images_with(&source, &MarkdownImportOptions::default(), &mut everything);
        assert_eq!(
            everything.asked,
            markdown_image_sources(&source),
            "seed {seed}: {source:?}"
        );
        let once = export(&first.document);
        let mut known = KnownImages::of(&first.document);
        let second = import_images_with(&once, &MarkdownImportOptions::default(), &mut known);
        let twice = export(&second.document);
        assert_eq!(once, twice, "seed {seed}: {source:?}");
        // The second document is the first as far as Markdown can tell (a
        // paragraph of a list item that an image came before is no longer
        // under the item), and it stays.
        known.rewind();
        let third = import_images_with(&twice, &MarkdownImportOptions::default(), &mut known);
        assert_eq!(
            describe(&second),
            describe(&third),
            "seed {seed}: {source:?}\n{once}"
        );
    }
}

#[test]
fn footnotes_become_text() {
    let (b, w) = warned(
        "Claim[^1] and another[^note].\n\n[^1]: The source.\n\n    More of it.\n\n[^note]:\n    - a list\n\nAfter.\n",
    );
    assert_eq!(
        b,
        [
            "p: Claim[^1] and another[^note].",
            "p: [^1]: The source.",
            "p: More of it.",
            "p: [^note]:",
            "bullet: a list",
            "p: After.",
        ]
    );
    assert!(w.iter().all(|k| *k == ImportWarningKind::Footnote));
    assert_eq!(w.len(), 3);
    // Stable once exported.
    let once = export(&import("Claim[^1].\n\n[^1]: The source.\n").document);
    assert_eq!(export(&import(&once).document), once);
    assert_eq!(import(&once).warnings, []);
}

#[test]
fn raw_html() {
    let (b, w) = warned("<details>\n<summary>More</summary>\n\nHidden *text*.\n\n</details>\n");
    assert_eq!(
        b,
        [
            "code(html): <details>\\n<summary>More</summary>",
            "p: Hidden [I|text].",
            "code(html): </details>"
        ]
    );
    assert_eq!(
        w,
        [ImportWarningKind::HtmlBlock, ImportWarningKind::HtmlBlock]
    );
    let (b, w) =
        warned("H<sub>2</sub>O and x<sup>2</sup> <span class=\"x\">y</span> <unknown-tag> </u>");
    assert_eq!(
        b,
        ["p: H<sub>2</sub>O and x<sup>2</sup> <span class=\"x\">y</span> <unknown-tag> </u>"]
    );
    assert_eq!(w, [ImportWarningKind::InlineHtml]);
    let (b, w) =
        warned("<!-- a note to self -->\n\ntext <!-- inline --> more\n\n<!--\nmany\nlines\n-->\n");
    assert_eq!(b, ["p: text  more"]);
    assert_eq!(
        w,
        [
            ImportWarningKind::HtmlComment,
            ImportWarningKind::HtmlComment,
            ImportWarningKind::HtmlComment
        ]
    );
    // Stable once exported.
    for md in [
        "H<sub>2</sub>O",
        "<details>\nx\n</details>\n",
        "<p align=\"center\">x</p>",
    ] {
        let once = export(&import(md).document);
        let twice = import(&once);
        assert_eq!(twice.warnings, [], "{once}");
        assert_eq!(export(&twice.document), once);
    }
}

#[test]
fn front_matter() {
    let md = "---\ntitle: \"The Salt Road\"\ntags: [a, b]\n---\n\n# Chapter one\n\nText.\n";
    let imported = import(md);
    assert_eq!(describe(&imported), ["h1: Chapter one", "p: Text."]);
    assert_eq!(
        imported.front_matter.as_deref(),
        Some("title: \"The Salt Road\"\ntags: [a, b]")
    );
    assert_eq!(imported.title.as_deref(), Some("The Salt Road"));
    assert_eq!(imported.warnings.len(), 1);
    assert_eq!(imported.warnings[0].kind, ImportWarningKind::FrontMatter);
    assert_eq!(imported.warnings[0].line, 1);

    let keep = MarkdownImportOptions {
        front_matter: MarkdownFrontMatter::CodeBlock,
        leading_heading: MarkdownLeadingHeading::Title,
        ..Default::default()
    };
    let imported = import_with(md, &keep);
    assert_eq!(
        describe(&imported),
        [
            "code(yaml): title: \"The Salt Road\"\\ntags: [a, b]",
            "p: Text."
        ]
    );
    assert_eq!(imported.title.as_deref(), Some("Chapter one"));
    assert_eq!(imported.warnings, []);
    assert!(imported.front_matter.is_some());

    let raw = MarkdownImportOptions {
        front_matter: MarkdownFrontMatter::Markdown,
        ..Default::default()
    };
    let imported = import_with(md, &raw);
    assert_eq!(
        describe(&imported),
        [
            "divider",
            "h2: title: \"The Salt Road\" tags: [a, b]",
            "h1: Chapter one",
            "p: Text."
        ]
    );
    assert_eq!(imported.front_matter, None);

    // TOML, and titles in their spellings.
    let imported = import("+++\ntitle = 'Plain'\n+++\nBody\n");
    assert_eq!(describe(&imported), ["p: Body"]);
    assert_eq!(imported.title.as_deref(), Some("Plain"));
    for (line, title) in [
        ("title: Plain words # a comment", Some("Plain words")),
        ("Title:   spaced   out  ", Some("spaced out")),
        ("title: 'it''s'", Some("it")),
        ("title: |", None),
        ("title:", None),
        ("subtitle: x", None),
    ] {
        let imported = import(&format!("---\n{line}\n---\n"));
        assert_eq!(imported.title.as_deref(), title, "{line}");
        assert!(imported.is_empty());
    }

    // Not front matter: a rule and a heading, a rule alone, no closing
    // line, not at the start.
    for md in [
        "---\nJust a line\n---\n",
        "---\n\n---\n",
        "---\n---\n",
        "---\ntitle: x\n",
        "\n---\ntitle: x\n---\n",
        "text\n\n---\ntitle: x\n---\n",
    ] {
        let imported = import(md);
        assert_eq!(imported.front_matter, None, "{md:?}");
        assert_eq!(imported.warnings, [], "{md:?}");
    }
}

#[test]
fn leading_heading_as_title() {
    let take = MarkdownImportOptions {
        leading_heading: MarkdownLeadingHeading::Title,
        ..Default::default()
    };
    let imported = import_with("# A *styled*  title\n\nBody\n", &take);
    assert_eq!(imported.title.as_deref(), Some("A styled title"));
    assert_eq!(describe(&imported), ["p: Body"]);
    // Only a level-1 heading that comes first.
    for md in ["## Two\n\nBody", "Body\n\n# Late", "- # in a list"] {
        let imported = import_with(md, &take);
        assert_eq!(imported.title, None, "{md}");
        assert_eq!(describe(&imported), describe(&import(md)));
    }
    assert_eq!(import("Body\n\n# Late").title, None);
    // A heading alone leaves an empty document.
    let imported = import_with("# Only", &take);
    assert_eq!(imported.title.as_deref(), Some("Only"));
    assert!(imported.is_empty());
    assert_eq!(imported.document, Document::new());
    // The heading wins over the front matter when it is the one taken out.
    let md = "---\ntitle: Front\n---\n# Heading\n";
    assert_eq!(import_with(md, &take).title.as_deref(), Some("Heading"));
    assert_eq!(import(md).title.as_deref(), Some("Front"));
}

#[test]
fn settings_are_the_ones_given() {
    let mut settings = innerword_core::DocumentSettings {
        page_view: true,
        ..Default::default()
    };
    settings.typography.line_height = 2.0;
    settings.spelling_language = innerword_core::SpellingLanguage::language("de");
    let options = MarkdownImportOptions {
        settings: settings.clone(),
        ..Default::default()
    };
    assert_eq!(import_with("text", &options).document.settings(), &settings);
    assert_eq!(import_with("", &options).document.settings(), &settings);
}

#[test]
fn line_endings_tabs_and_scripts() {
    let unix = "# T\n\n- a\n- b\n\n```\ncode\n\tx\n```\n\nline one\\\nline two\n";
    let expected = blocks(unix);
    assert_eq!(
        expected,
        [
            "h1: T",
            "bullet: a",
            "bullet: b",
            "code: code\\n\\tx",
            "p: line one\\nline two"
        ]
    );
    assert_eq!(blocks(&unix.replace('\n', "\r\n")), expected);
    assert_eq!(blocks(&unix.replace('\n', "\r")), expected);
    assert_eq!(blocks(&format!("\u{feff}{unix}")), expected);
    assert_eq!(
        blocks("a\tb\n\n-\ttabbed item\n"),
        ["p: a\\tb", "bullet: tabbed item"]
    );
    assert_eq!(
        blocks("😀 **👨‍👩‍👧** café naïve 日本語 `🎉`\n\n# שלום עולם\n\n- مرحبا **بالعالم**\n"),
        [
            "p: 😀 [B|👨‍👩‍👧] café naïve 日本語 [C|🎉]",
            "h1: שלום עולם",
            "bullet: مرحبا [B|بالعالم]"
        ]
    );
    // Control characters cannot be in a document.
    assert_eq!(blocks("a\u{0}b\u{7}c\u{1b}[0m"), ["p: abc[0m"]);
}

#[test]
fn long_lines_and_large_texts() {
    let sentence = "The quick brown fox jumps over the lazy dog. ";
    let long = sentence.repeat(2_000);
    let got = blocks(&long);
    assert_eq!(got, [format!("p: {}", long.trim_end())]);
    // A book: a few thousand blocks of every sort, well under a second.
    let mut md = String::new();
    for i in 0..3_000 {
        md.push_str(&format!(
            "## Chapter {i}\n\nSome *text* with a [link](https://example.com/{i}).\n\n- one\n  - two\n\n1. first\n2. second\n\n> quote\n\n```rust\nfn f{i}() {{}}\n```\n\n"
        ));
    }
    let start = std::time::Instant::now();
    let imported = import(&md);
    let took = start.elapsed();
    println!(
        "imported {} bytes, {} blocks in {took:?}",
        md.len(),
        3_000 * 8
    );
    assert_eq!(imported.document.block_count(), 3_000 * 8);
    assert_eq!(imported.warnings, []);
    assert!(took.as_secs() < 20, "importing took {took:?}");
    assert_eq!(export(&imported.document), md.trim_end().to_string() + "\n");
}

#[test]
fn hostile_shapes_do_not_hang_or_panic() {
    let cases = [
        ">".repeat(20_000),
        "> ".repeat(5_000) + "x",
        "- ".repeat(5_000) + "x",
        "*".repeat(20_000),
        "[".repeat(20_000),
        "<u>".repeat(5_000) + "x",
        "</u>".repeat(5_000),
        "<!--".repeat(5_000),
        "|".repeat(5_000) + "\n" + &"|-".repeat(2_500) + "\n",
        "==".repeat(5_000),
        "a==".repeat(5_000),
        "---\n".repeat(5_000),
        "---\na:\n".to_string() + &"x\n".repeat(20_000),
        "`".repeat(9_999),
        "\\\n".repeat(5_000),
        "<br>".repeat(5_000),
        "![".repeat(3_000) + &"](x)".repeat(3_000),
        "1. ".repeat(200) + "x",
        "\u{0}\u{1}\u{2}".repeat(1_000),
    ];
    let equals = MarkdownImportOptions {
        highlight_equals: true,
        soft_breaks: MarkdownSoftBreaks::LineBreak,
        front_matter: MarkdownFrontMatter::CodeBlock,
        leading_heading: MarkdownLeadingHeading::Title,
        ..Default::default()
    };
    for case in &cases {
        let start = std::time::Instant::now();
        let a = import(case);
        let b = import_with(case, &equals);
        let took = start.elapsed();
        println!(
            "{:?}... ({} bytes): {took:?}",
            &case[..12.min(case.len())],
            case.len()
        );
        assert!(
            took.as_secs() < 20,
            "{:?}... took {took:?}",
            &case[..20.min(case.len())]
        );
        // Whatever came out can be exported and read again.
        for imported in [a, b] {
            let once = export(&imported.document);
            import(&once);
        }
    }
}

#[test]
fn deep_nesting_is_clamped() {
    let mut md = String::new();
    for depth in 0..12 {
        md.push_str(&format!("{}- level {depth}\n", "  ".repeat(depth)));
    }
    let (b, w) = warned(&md);
    assert_eq!(b.len(), 12);
    assert_eq!(b[8], "bullet+8: level 8");
    assert_eq!(b[11], "bullet+8: level 11");
    assert_eq!(w, [ImportWarningKind::NestingTooDeep; 3]);
    // Stable from there.
    let once = export(&import(&md).document);
    assert_eq!(export(&import(&once).document), once);
}

#[test]
fn warnings_carry_lines_and_summaries() {
    let md = "---\ntitle: x\n---\n\n![a](a.png)\n\n- x\n\n  | t |\n  |---|\n\n<div>\nraw\n</div>\n\nx<sup>2</sup>\n\n![b](b.png)\n";
    let imported = import(md);
    let got: Vec<(ImportWarningKind, usize)> =
        imported.warnings.iter().map(|w| (w.kind, w.line)).collect();
    assert_eq!(
        got,
        [
            (ImportWarningKind::FrontMatter, 1),
            (ImportWarningKind::Image, 5),
            (ImportWarningKind::Table, 9),
            (ImportWarningKind::HtmlBlock, 12),
            (ImportWarningKind::InlineHtml, 16),
            (ImportWarningKind::Image, 18),
        ]
    );
    assert_eq!(
        imported.warnings[2].to_string(),
        "line 9: a table was kept as text in a code block (it was inside a list, a quote or a footnote, or had more than 20 columns or 1,000 rows)"
    );
    let summary = summarize_warnings(&imported.warnings);
    assert_eq!(summary.len(), 5);
    assert_eq!(
        summary[1],
        "2 images were kept as links to them (they are at addresses on the network, or inside headings, quotes or tables): lines 5 and 18"
    );
    // The same lines with Windows line ends.
    let crlf = import(&md.replace('\n', "\r\n"));
    assert_eq!(crlf.warnings, imported.warnings);
}

#[test]
fn fragments() {
    let imported = import("Just a line with **bold**.");
    let fragment = imported.fragment();
    assert!(fragment.is_inline());
    assert_eq!(fragment.to_plain_text(), "Just a line with bold.");
    let imported = import("## Section\n\n- a\n- b\n");
    let fragment = imported.fragment();
    assert_eq!(fragment.blocks().len(), 3);
    assert!(!fragment.is_inline());
    // Inserted into a document that exists, as whole blocks.
    let mut editor = EditorState::new(Document::from_blocks(vec![
        Block::with_text(BlockKind::heading(1), "Title"),
        Block::paragraph("End."),
    ]));
    editor.insert_blocks_at(1, &fragment);
    let texts: Vec<&str> = editor.document().blocks().iter().map(Block::text).collect();
    assert_eq!(texts, ["Title", "Section", "a", "b", "End."]);
    assert_eq!(editor.document().blocks()[2].kind(), &BlockKind::BulletItem);
    editor.document().check_invariants().unwrap();
}

#[test]
fn things_that_become_text_keep_their_place() {
    // Inside a list item they are blocks of the item.
    let (b, w) = warned(
        "- item\n\n  | a | b |\n  |---|---|\n  | 1 | 2 |\n\n  <div>\n  raw\n  </div>\n\n  ## Heading\n\n  ---\n- next\n",
    );
    assert_eq!(
        b,
        [
            "bullet: item",
            "code+1: | a   | b   |\\n| --- | --- |\\n| 1   | 2   |",
            "code(html)+1: <div>\\nraw\\n</div>",
            "h2+1: Heading",
            "divider+1",
            "bullet: next",
        ]
    );
    assert_eq!(w, [ImportWarningKind::Table, ImportWarningKind::HtmlBlock]);
    let once = export(
        &import("- item\n\n  | a | b |\n  |---|---|\n\n  ## Heading\n\n  ---\n- next\n").document,
    );
    assert_eq!(
        once,
        "- item\n\n  ```\n  | a   | b   |\n  | --- | --- |\n  ```\n\n  ## Heading\n\n  ---\n\n- next\n"
    );
    assert_eq!(export(&import(&once).document), once);
    // A footnote that opens with a code block, and one with nothing.
    let (b, _) = warned("[^a]:\n    ```\n    code\n    ```\n\n[^b]:\n\nText[^a][^b]\n");
    assert_eq!(b, ["p: [^a]:", "code: code", "p: [^b]:", "p: Text[^a][^b]"]);
}

#[test]
fn white_space_that_is_meant_stays() {
    // A paragraph of a no-break space is someone's spacer.
    assert_eq!(blocks("a\n\n&nbsp;\n\nb"), ["p: a", "p: \u{a0}", "p: b"]);
    assert_eq!(
        blocks("a&nbsp;&nbsp;b\u{3000}c"),
        ["p: a\u{a0}\u{a0}b\u{3000}c"]
    );
    // Tabs and runs of spaces inside a line are kept; the edges are not.
    assert_eq!(blocks("a  b\tc \n  d"), ["p: a  b\\tc d"]);
    assert_eq!(blocks("a <br> b<br>"), ["p: a\\nb"]);
    assert_eq!(blocks("`  two  `"), ["p: [C| two ]"]);
    // The line separators of Unicode are line breaks, in code as a space.
    assert_eq!(blocks("a\u{2028}b `c\u{2028}d`"), ["p: a\\nb [C|c d]"]);
}

#[test]
fn a_byte_order_mark_never_comes_back() {
    for md in [
        "\u{feff}text",
        "&#xFEFF;text",
        " \u{a0}\u{feff} text",
        "\u{feff}\u{feff}text",
    ] {
        assert_eq!(blocks(md), ["p: text"], "{md:?}");
    }
    // Elsewhere the character is text like any other.
    assert_eq!(
        blocks("a\u{feff}b\n\n- \u{feff}c"),
        ["p: a\u{feff}b", "bullet: \u{feff}c"]
    );
    assert_eq!(blocks("**\u{feff}b**"), ["p: [B|\u{feff}b]"]);
}

// ----- round trips ------------------------------------------------------------------------

/// Text that Markdown keeps as it is: no white space at the edges, no
/// doubled or unusual spaces.
fn clean_words(rng: &mut Rng, pieces: usize) -> String {
    const PIECES: &[&str] = &[
        "word",
        "two words",
        "a",
        "I",
        "x",
        "é",
        "naïve",
        "日本語",
        "שלום",
        "مرحبا",
        "😀",
        "👨‍👩‍👧",
        "€",
        "5",
        "42",
        "*",
        "_",
        "`",
        "[x]",
        "<b>",
        "&amp;",
        "#",
        "1.",
        "-",
        "~~",
        "a_b",
        "2*3",
        "\\",
        "|",
        "$",
        "==",
        "!",
        "(y)",
        "https://x.y/z",
        "a@b.c",
        "[^1]",
        ">",
    ];
    let mut s = String::new();
    for i in 0..pieces.max(1) {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(rng.pick(PIECES));
    }
    s
}

fn clean_attrs(rng: &mut Rng) -> InlineAttrs {
    let mut a = plain();
    if rng.chance(45) {
        return a;
    }
    a.bold = rng.chance(30);
    a.italic = rng.chance(30);
    a.strikethrough = rng.chance(15);
    a.underline = rng.chance(15);
    a.code = rng.chance(15);
    if rng.chance(12) {
        a.highlight = Some(Highlight::Yellow);
    }
    if rng.chance(10) {
        a.color = Some(Rgb::new(10, 20, 30));
    }
    if rng.chance(10) {
        a.font = Some(
            rng.pick(&["Menlo", "Gill Sans", "Iowan Old Style"])
                .to_string(),
        );
    }
    if rng.chance(20) {
        a.link = Some(
            rng.pick(&[
                "https://example.com",
                "u:1",
                "/path/a_b*c",
                "#frag",
                "https://x.y/(z)?a=1&b=2",
            ])
            .to_string(),
        );
    }
    a
}

/// A document that uses only what Markdown can say, in the form Markdown
/// keeps: no empty text blocks, clean white space, list levels that go one
/// step at a time, blocks inside an item one level below it.
fn clean_document(rng: &mut Rng) -> Document {
    let mut blocks: Vec<Block> = Vec::new();
    // The indent of the open list items, outermost first.
    let mut open: Vec<u8> = Vec::new();
    let n = 1 + rng.below(12);
    for _ in 0..n {
        let kind = match rng.below(20) {
            0..=4 => BlockKind::Paragraph,
            5 => BlockKind::heading(1 + rng.below(6) as u8),
            6..=8 => BlockKind::BulletItem,
            9..=11 => BlockKind::NumberedItem,
            12 | 13 => BlockKind::TodoItem {
                checked: rng.chance(50),
            },
            14 | 15 => BlockKind::Quote,
            16 | 17 => BlockKind::CodeBlock {
                language: rng
                    .chance(60)
                    .then(|| rng.pick(&["rust", "c++", "sh"]).to_string()),
            },
            18 => BlockKind::Divider,
            _ => BlockKind::PageBreak,
        };
        // Where the block goes: out of some of the open items, then
        // perhaps one level into the innermost one.
        while !open.is_empty() && rng.chance(35) {
            open.pop();
        }
        let indent = open.len() as u8;
        let mut block = Block::new(kind.clone()).with_indent(indent);
        if kind.is_code() {
            let lines: Vec<&str> = (0..rng.below(4))
                .map(|_| {
                    rng.pick(&[
                        "fn main() {",
                        "    indented",
                        "}",
                        "",
                        "# x",
                        "```",
                        "a  b",
                        "\tt",
                    ])
                })
                .collect();
            block = block.with_span(&lines.join("\n"), plain());
        } else if !kind.is_void() {
            let spans = 1 + rng.below(4);
            for i in 0..spans {
                if i > 0 {
                    let gap = if rng.chance(15) && kind.heading_level().is_none() {
                        "\n"
                    } else {
                        " "
                    };
                    block = block.with_span(gap, plain());
                }
                let pieces = 1 + rng.below(3);
                let text = clean_words(rng, pieces);
                block = block.with_span(&text, clean_attrs(rng));
            }
        }
        if kind.is_list_item() && indent < 8 {
            open.push(indent);
        }
        blocks.push(block);
    }
    // Alignment, where the exporter writes it: paragraphs and headings
    // outside lists.
    let mut in_list = false;
    for block in &mut blocks {
        if block.indent() == 0 {
            in_list = block.kind().is_list_item();
        }
        let top = block.indent() == 0 && !in_list;
        if top
            && matches!(
                block.kind(),
                BlockKind::Paragraph | BlockKind::Heading { .. }
            )
            && rng.chance(15)
        {
            let alignment = [Alignment::Center, Alignment::Right, Alignment::Justify][rng.below(3)];
            *block = block.clone().with_alignment(alignment);
        }
    }
    Document::from_blocks(blocks)
}

/// The characters of a block with their formatting, the formatting of
/// white space left out (it cannot be seen and Markdown does not keep it).
fn cells(block: &Block) -> Vec<(char, InlineAttrs)> {
    let mut out = Vec::new();
    for (_, text, attrs) in block.text_spans() {
        for c in text.chars() {
            let attrs = if c.is_whitespace() && !attrs.code {
                InlineAttrs::default()
            } else {
                attrs.clone()
            };
            out.push((c, attrs));
        }
    }
    out
}

fn full_options() -> MarkdownOptions {
    MarkdownOptions {
        colors: true,
        fonts: true,
        alignment: true,
        ..Default::default()
    }
}

/// Exporting a document that uses only what Markdown can express and
/// importing it gives the same blocks: kind, indent, alignment, text and
/// the formatting of every character.
#[test]
fn exported_documents_come_back() {
    let options = full_options();
    for seed in 1..=seeds(3000) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let doc = clean_document(&mut rng);
        let markdown = to_markdown(&ExportSource::from(&doc), &options);
        let imported = import(&markdown);
        let back = &imported.document;
        let fail = |what: &str| -> ! {
            panic!(
                "seed {seed}: {what}\n--- markdown ---\n{markdown}\n--- document ---\n{}\n--- came back ---\n{}",
                doc.blocks()
                    .iter()
                    .map(describe_block)
                    .collect::<Vec<_>>()
                    .join("\n"),
                back.blocks()
                    .iter()
                    .map(describe_block)
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        };
        if !imported.warnings.is_empty() {
            fail(&format!("warnings {:?}", imported.warnings));
        }
        if back.block_count() != doc.block_count() {
            fail("another number of blocks");
        }
        for (a, b) in doc.blocks().iter().zip(back.blocks()) {
            if a.kind() != b.kind()
                || a.indent() != b.indent()
                || a.alignment() != b.alignment()
                || a.text() != b.text()
                || cells(a) != cells(b)
            {
                fail(&format!(
                    "{} came back as {}",
                    describe_block(a),
                    describe_block(b)
                ));
            }
        }
        // And the Markdown of what came back is the same Markdown.
        let again = to_markdown(&ExportSource::from(back), &options);
        if again != markdown {
            fail(&format!("exported again:\n{again}"));
        }
    }
}

/// The other ways the exporter can be asked to write: each comes back
/// with everything that way of writing keeps.
#[test]
fn every_export_option_comes_back() {
    let variants = [
        MarkdownOptions::strict(),
        MarkdownOptions {
            page_break: MarkdownPageBreak::Html,
            ..Default::default()
        },
        MarkdownOptions {
            highlight: MarkdownHighlight::Equals,
            ..Default::default()
        },
        MarkdownOptions {
            underline_html: false,
            highlight: MarkdownHighlight::Drop,
            page_break: MarkdownPageBreak::Omit,
            ..full_options()
        },
    ];
    for seed in 1..=seeds(3000) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let doc = clean_document(&mut rng);
        let options = &variants[(seed % 4) as usize];
        let equals = options.highlight == MarkdownHighlight::Equals;
        if equals && doc.plain_text().contains("==") {
            // Equals signs that are text cannot be told from the
            // delimiters in that way of writing.
            continue;
        }
        let markdown = to_markdown(&ExportSource::from(&doc), options);
        let imported = import_with(
            &markdown,
            &MarkdownImportOptions {
                highlight_equals: equals,
                ..Default::default()
            },
        );
        // With the equals signs the comparison takes the highlight as
        // written; the exporter's own comparison knows it only as HTML.
        let compare = MarkdownOptions {
            highlight: if equals {
                MarkdownHighlight::Html
            } else {
                options.highlight
            },
            ..options.clone()
        };
        let want = expected(&doc, &compare);
        let got = expected(&imported.document, &compare);
        assert!(
            want == got && imported.warnings.is_empty(),
            "seed {seed}: warnings {:?}\n--- markdown ---\n{markdown}\n--- want ---\n{want:#?}\n--- got ---\n{got:#?}",
            imported.warnings
        );
        let again = to_markdown(&ExportSource::from(&imported.document), options);
        assert_eq!(again, markdown, "seed {seed}");
    }
}

/// Comments are not read back, but their text does not get into the way.
#[test]
fn exported_comments() {
    let doc = commented();
    let html = MarkdownOptions {
        comments: MarkdownComments::HtmlComments,
        ..Default::default()
    };
    let imported = import(&to_markdown(&ExportSource::from(&doc), &html));
    assert_eq!(
        describe(&imported),
        [
            "p: The quick brown fox.",
            "code: let x = 1;",
            "p: Last words"
        ]
    );
    assert_eq!(
        imported
            .warnings
            .iter()
            .map(|w| (w.kind, w.line))
            .collect::<Vec<_>>(),
        [
            (ImportWarningKind::HtmlComment, 1),
            (ImportWarningKind::HtmlComment, 7),
            (ImportWarningKind::HtmlComment, 9)
        ]
    );
    let notes = MarkdownOptions {
        comments: MarkdownComments::Footnotes,
        ..Default::default()
    };
    let imported = import(&to_markdown(&ExportSource::from(&doc), &notes));
    let got = describe(&imported);
    assert_eq!(got[0], "p: The quick[^1] brown fox.");
    assert_eq!(got[1], "code: let x = 1;");
    assert_eq!(got[3], "p: Last[^3] words");
    assert!(
        got[4].starts_with("p: [^1]: [B|Ada (resolved):] Is it"),
        "{got:?}"
    );
    assert!(
        imported
            .warnings
            .iter()
            .all(|w| w.kind == ImportWarningKind::Footnote)
    );
}

/// The same for documents as hostile as the exporter's own tests make
/// them, in the form the exporter normalises them to: its tests compare
/// what a parser reads with [`expected`], and here the imported document
/// must have the same.
#[test]
fn hostile_documents_come_back_in_normal_form() {
    for seed in 1..=seeds(3000) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let n = 1 + rng.below(8);
        let hostile = seed % 2 == 0;
        let blocks: Vec<Block> = (0..n)
            .map(|_| {
                if hostile {
                    adv_block(&mut rng)
                } else {
                    random_block(&mut rng)
                }
            })
            .collect();
        let doc = Document::from_blocks(blocks);
        let options = if hostile {
            adv_options(&mut rng)
        } else {
            MarkdownOptions::default()
        };
        let markdown = to_markdown(&ExportSource::from(&doc), &options);
        // A text that opens with U+FEFF opens with a byte order mark as
        // far as any reader of a file can tell, and the importer leaves
        // the character out (also when only a colour or a font is on it,
        // which most exports do not write).
        let mut opening = markdown.as_str();
        while opening.starts_with("<span ") {
            opening = &opening[opening.find('>').map_or(0, |i| i + 1)..];
        }
        if opening.starts_with('\u{feff}') {
            continue;
        }
        let imported = import(&markdown);
        let want = expected(&doc, &options);
        let got = expected(&imported.document, &options);
        if want != got || !imported.warnings.is_empty() {
            let mut msg = format!(
                "seed {seed}: warnings {:?}\n--- markdown ---\n{markdown}\n--- want / got ---\n",
                imported.warnings
            );
            for i in 0..want.len().max(got.len()) {
                let (w, g) = (want.get(i), got.get(i));
                let mark = if w == g { " " } else { "!" };
                msg.push_str(&format!("{mark} want {w:?}\n{mark} got  {g:?}\n"));
            }
            panic!("{msg}");
        }
        // What came back exports to Markdown that stays as it is. (It is
        // not always the first Markdown: an empty item and the paragraph
        // below it are written as an item with text.)
        let again = to_markdown(&ExportSource::from(&imported.document), &options);
        let third = to_markdown(&ExportSource::from(&import(&again).document), &options);
        assert_eq!(
            third, again,
            "seed {seed}: the Markdown changed on the third export"
        );
    }
}

/// Lines of Markdown as nobody would write them on purpose.
fn markdown_soup(rng: &mut Rng) -> String {
    const STARTS: &[&str] = &[
        "",
        "",
        "",
        "# ",
        "## ",
        "###### ",
        "- ",
        "* ",
        "+ ",
        "1. ",
        "2. ",
        "10) ",
        "- [ ] ",
        "- [x] ",
        "> ",
        "> > ",
        ">",
        "    ",
        "  ",
        "   ",
        "\t",
        "```",
        "```rust",
        "~~~",
        "---",
        "***",
        "===",
        "| a | b |",
        "|---|---|",
        "<div>",
        "</div>",
        "<div align=\"center\">",
        "<!-- x -->",
        "<!-- pagebreak -->",
        "[^1]: ",
        "[ref]: /url",
        "<u>",
        "</u>",
        "<br>",
        "---\ntitle: x\n---",
        "- > ",
        "> - ",
        "1. - ",
        "  - ",
        "    - ",
        "      1. ",
        "\\",
    ];
    let mut out = String::new();
    let lines = 1 + rng.below(10);
    for _ in 0..lines {
        out.push_str(rng.pick(STARTS));
        for _ in 0..rng.below(5) {
            match rng.below(12) {
                0..=3 => out.push_str(rng.pick(WORDS)),
                4 | 5 => out.push_str(rng.pick(INLINE_HOSTILE)),
                6 => out.push_str(rng.pick(HOSTILE)),
                7 => out.push_str(rng.pick(&[
                    "**b**",
                    "*i*",
                    "~~s~~",
                    "`c`",
                    "[l](u:1)",
                    "![i](p.png)",
                    "<u>u</u>",
                    "<mark>m</mark>",
                    "==h==",
                    "[^1]",
                    "<span style=\"color:#102030\">k</span>",
                    "<sup>2</sup>",
                    "<a href=\"x\">a</a>",
                    "<https://x.y>",
                    "&nbsp;",
                    "  \n",
                    "<kbd>k",
                    "</mark>",
                    "<!-- c -->",
                    "[r][ref]",
                    "<strong>",
                    "</em>",
                ])),
                8 => out.push_str(rng.pick(LINE_STARTS)),
                _ => out.push_str(rng.pick(SPACES)),
            }
        }
        out.push_str(if rng.chance(40) { "\n\n" } else { "\n" });
    }
    out
}

/// Importing Markdown and exporting it again is stable from the second
/// pass on: what the first pass wrote, every further pass writes again.
#[test]
fn markdown_is_stable_from_the_second_pass() {
    let all = [
        MarkdownImportOptions::default(),
        MarkdownImportOptions {
            soft_breaks: MarkdownSoftBreaks::LineBreak,
            front_matter: MarkdownFrontMatter::CodeBlock,
            ..Default::default()
        },
        MarkdownImportOptions {
            highlight_equals: true,
            leading_heading: MarkdownLeadingHeading::Title,
            front_matter: MarkdownFrontMatter::Markdown,
            ..Default::default()
        },
    ];
    for seed in 1..=seeds(3000) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let source = markdown_soup(&mut rng);
        let options = &all[(seed % 3) as usize];
        let first = import_with(&source, options);
        let once = export(&first.document);
        let second = import(&once);
        let twice = export(&second.document);
        if once != twice {
            panic!(
                "seed {seed}: not stable\n--- source ---\n{source}\n--- first pass ---\n{once}\n--- second pass ---\n{twice}\n--- first document ---\n{}\n--- second document ---\n{}",
                describe(&first).join("\n"),
                describe(&second).join("\n"),
            );
        }
        // The second document is the first as far as Markdown can tell,
        // and it stays: a third pass reads the same blocks.
        let third = import(&twice);
        assert_eq!(describe(&second), describe(&third), "seed {seed}");
    }
}

/// Any string is some Markdown: text made of arbitrary characters imports
/// to a valid document, whatever the options, and what it exports to is
/// stable.
#[test]
fn arbitrary_text_imports() {
    const CHARS: &[char] = &[
        'a',
        'b',
        ' ',
        ' ',
        '\n',
        '\n',
        '\t',
        '\r',
        '*',
        '_',
        '`',
        '~',
        '[',
        ']',
        '(',
        ')',
        '<',
        '>',
        '!',
        '#',
        '-',
        '+',
        '=',
        '|',
        ':',
        '\\',
        '&',
        ';',
        '/',
        '"',
        '\'',
        '.',
        '1',
        '0',
        '^',
        '$',
        '{',
        '}',
        '@',
        'é',
        '日',
        'ש',
        '😀',
        '\u{a0}',
        '\u{200d}',
        '\u{feff}',
        '\u{0}',
        '\u{1b}',
        '\u{85}',
        '\u{2028}',
        '\u{202e}',
        '\u{fffd}',
        '\u{10ffff}',
    ];
    let all = [
        MarkdownImportOptions::default(),
        MarkdownImportOptions {
            soft_breaks: MarkdownSoftBreaks::LineBreak,
            front_matter: MarkdownFrontMatter::CodeBlock,
            highlight_equals: true,
            leading_heading: MarkdownLeadingHeading::Title,
            ..Default::default()
        },
    ];
    for seed in 1..=seeds(3000) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let n = rng.below(60);
        let source: String = (0..n).map(|_| CHARS[rng.below(CHARS.len())]).collect();
        let first = import_with(&source, &all[(seed % 2) as usize]);
        let once = export(&first.document);
        let twice = export(&import(&once).document);
        assert_eq!(once, twice, "seed {seed}: not stable for {source:?}");
        // Plain text takes anything too.
        let plain = innerword_export::from_plain_text(&source, &Default::default());
        plain.document.check_invariants().unwrap();
    }
}
