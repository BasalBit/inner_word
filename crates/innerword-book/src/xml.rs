//! The little that is read of a book's XML: which elements stand where, and the words in
//! them.
//!
//! Not a parser: it goes over the text once from front to back, takes a file that is cut off
//! or not well formed as far as it goes, and knows no entity but the five of XML and numbers.
//! What a document type declares is skipped, so nothing can be expanded.

use std::borrow::Cow;

use encoding_rs::{Encoding, UTF_8};

/// What comes next in a text.
#[derive(Debug, PartialEq)]
pub(crate) enum Token<'a> {
    /// `<dc:title id="t">`: the name without its prefix, and the attributes as they stand.
    Open { name: &'a str, attributes: &'a str },
    /// `</dc:title>`, and the end of an element that closes itself.
    Close { name: &'a str },
    /// Words between two marks.
    Text(Cow<'a, str>),
}

/// The tokens of a text.
pub(crate) struct Tokens<'a> {
    rest: &'a str,
    /// The element that closed itself, whose end is said next.
    closing: Option<&'a str>,
}

/// The tokens of `text`, to its end or to the first mark that has no end.
pub(crate) fn tokens(text: &str) -> Tokens<'_> {
    Tokens {
        rest: text,
        closing: None,
    }
}

impl<'a> Tokens<'a> {
    /// What stands before `end`, going past it; `None`, and nothing more, when it does not
    /// come.
    fn until(&mut self, end: &str) -> Option<&'a str> {
        let Some(at) = self.rest.find(end) else {
            self.rest = "";
            return None;
        };
        let before = &self.rest[..at];
        self.rest = &self.rest[at + end.len()..];
        Some(before)
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        if let Some(name) = self.closing.take() {
            return Some(Token::Close { name });
        }
        loop {
            if self.rest.is_empty() {
                return None;
            }
            if !self.rest.starts_with('<') {
                let at = self.rest.find('<').unwrap_or(self.rest.len());
                let (text, rest) = self.rest.split_at(at);
                self.rest = rest;
                return Some(Token::Text(unescaped(text)));
            }
            if self.rest.starts_with("<!--") {
                self.until("-->")?;
            } else if self.rest.starts_with("<![CDATA[") {
                let text = &self.until("]]>")?["<![CDATA[".len()..];
                return Some(Token::Text(Cow::Borrowed(text)));
            } else if self.rest.starts_with("<?") {
                self.until("?>")?;
            } else if self.rest.starts_with("<!") {
                // A document type, with what it declares between brackets.
                let at = self.rest.find(['>', '['])?;
                if self.rest.as_bytes()[at] == b'[' {
                    self.until("]")?;
                }
                self.until(">")?;
            } else {
                let mut quote = None;
                let end = self.rest.bytes().position(|byte| match quote {
                    Some(open) => {
                        if byte == open {
                            quote = None;
                        }
                        false
                    }
                    None => {
                        if matches!(byte, b'"' | b'\'') {
                            quote = Some(byte);
                        }
                        byte == b'>'
                    }
                });
                let Some(end) = end else {
                    self.rest = "";
                    return None;
                };
                let inside = &self.rest[1..end];
                self.rest = &self.rest[end + 1..];
                if let Some(name) = inside.strip_prefix('/') {
                    return Some(Token::Close {
                        name: local(name.trim()),
                    });
                }
                let (inside, closes) = match inside.strip_suffix('/') {
                    Some(inside) => (inside, true),
                    None => (inside, false),
                };
                let at = inside
                    .find(|c: char| c.is_ascii_whitespace())
                    .unwrap_or(inside.len());
                let (name, attributes) = inside.split_at(at);
                let name = local(name);
                self.closing = closes.then_some(name);
                return Some(Token::Open { name, attributes });
            }
        }
    }
}

/// A name without its prefix.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The value of the attribute `wanted` (without a prefix) among `attributes`.
pub(crate) fn attribute(attributes: &str, wanted: &str) -> Option<String> {
    let mut rest = attributes;
    loop {
        let (name, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, after) = after[1..].split_once(quote)?;
        if local(name.trim()) == wanted {
            return Some(unescaped(value).into_owned());
        }
        rest = after;
    }
}

/// `text` with the five entities of XML, `&nbsp;` and the numbered characters as what they
/// stand for. Anything else that looks like one stays as it is written.
pub(crate) fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // No entity known here is longer than "&#x10ffff;".
        let end = rest.bytes().take(10).position(|byte| byte == b';');
        let known = end.and_then(|end| Some((character(&rest[1..end])?, end + 1)));
        match known {
            Some((c, taken)) => {
                out.push(c);
                rest = &rest[taken..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn character(entity: &str) -> Option<char> {
    Some(match entity {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        _ => {
            let number = entity.strip_prefix('#')?;
            let number = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => number.parse(),
            };
            char::from_u32(number.ok()?)?
        }
    })
}

/// The text of an XML file, in the encoding its first bytes or its first line name; UTF-8
/// when they name none. What cannot be read in it becomes the replacement character.
pub(crate) fn decoded(bytes: &[u8]) -> Cow<'_, str> {
    let named = || {
        let head = &bytes[..bytes.len().min(200)];
        let head = String::from_utf8_lossy(head);
        let head = head.trim_start().strip_prefix("<?xml")?;
        let (declaration, _) = head.split_once("?>")?;
        Encoding::for_label(attribute(declaration, "encoding")?.as_bytes())
    };
    // `decode` looks at a byte order mark first.
    named().unwrap_or(UTF_8).decode(bytes).0
}
