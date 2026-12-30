//! The notes of a book as a text.

use crate::note::{Note, NoteKind};
use crate::place::Spot;

/// The notes as Markdown, in the order they are given (the store's: the book's order): the
/// title and the authors, then a heading for each place with what stands there, the marked
/// words as a quote and what the reader wrote below them. Pencil strokes have no words; how
/// many there are at a place is said in a line. Ends with a line break.
pub fn notes_as_markdown<'a>(
    title: &str,
    authors: &[String],
    notes: impl IntoIterator<Item = &'a Note>,
) -> String {
    let mut out = format!("# {}\n", escaped(&one_line(title)));
    if !authors.is_empty() {
        out.push_str(&format!("\n{}\n", escaped(&one_line(&authors.join(", ")))));
    }
    let mut here = None;
    let mut strokes = 0;
    for note in notes {
        let place = place_words(note);
        if here.as_ref() != Some(&place) {
            say_strokes(&mut out, &mut strokes);
            out.push_str(&format!("\n## {place}\n"));
            here = Some(place);
        }
        match note.kind() {
            NoteKind::Ink => {
                strokes += 1;
                continue;
            }
            NoteKind::Bookmark => out.push_str("\nBookmark\n"),
            NoteKind::Highlight | NoteKind::Underline | NoteKind::Text => {}
        }
        if !note.quote.trim().is_empty() {
            out.push('\n');
            for line in note.quote.trim().lines() {
                out.push_str(format!("> {}", escaped(line.trim())).trim_end());
                out.push('\n');
            }
        }
        if !note.text.trim().is_empty() {
            out.push_str(&format!("\n{}\n", note.text.trim()));
        }
    }
    say_strokes(&mut out, &mut strokes);
    out
}

fn say_strokes(out: &mut String, strokes: &mut usize) {
    match std::mem::take(strokes) {
        0 => {}
        1 => out.push_str("\n(1 pencil stroke)\n"),
        n => out.push_str(&format!("\n({n} pencil strokes)\n")),
    }
}

/// "Page 132", or how far into the book in one without pages.
fn place_words(note: &Note) -> String {
    match note.place.spot {
        Spot::Page { page, .. } => format!("Page {}", page + 1),
        Spot::Cfi(_) | Spot::Unknown => {
            format!("{} %", (note.place.fraction * 100.0).round())
        }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The book's own words, with the characters Markdown reads as marks written as themselves.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        let mark = match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' => true,
            // Only at the start of a line: a heading, a list, a quote.
            '#' | '-' | '+' | '>' => at == 0,
            // "1984. " at the start of a line would be a numbered list.
            '.' | ')' => at > 0 && text[..at].bytes().all(|b| b.is_ascii_digit()),
            _ => false,
        };
        if mark {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
