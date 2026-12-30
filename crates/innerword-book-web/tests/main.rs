//! The tests of the reader's bundle: one binary, no node, no WebKit, no network. `dist/` is held
//! against its manifest and against what `web/` builds it from, the messages and the calls
//! against their Rust half and against `innerword-book`, the keys against the keymap's spelling.
//! What the page does is tested in WebKit itself, by `innerword-web`'s program.

mod suite;
