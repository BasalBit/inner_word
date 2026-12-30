//! The Model Context Protocol server of Inner Word, and the operations behind it.
//!
//! `innerword mcp` runs [`serve_stdio`]: an MCP server on standard input and output that
//! offers the operations of the command layer (`innerword-agent`) as tools. It works on the
//! library directly and needs no running app; while the app is open the tools that read
//! work as they do, and a tool that changes something has its change carried out by the app
//! (`innerword_agent::live`), where the user sees it at once. When the app does not make the
//! change, the tool answers with a tool error that says which case it is and what to do.
//!
//! * [`protocol`]: the wire protocol, written from the specification
//!   (modelcontextprotocol.io, revision 2026-07-28 and the handshake revisions before
//!   it). It knows nothing about Inner Word.
//! * [`tools`]: every operation with its name, description, argument schema and text. The
//!   `innerword` command line tool runs its subcommands through the same table
//!   ([`Toolbox::run`]), so a command and its tool always do and say the same.
//! * [`args`]: the schemas and the check of arguments against them.
//! * [`render`]: the results as text.
//!
//! # Why the protocol is written by hand
//!
//! The official Rust SDK (`rmcp`) was weighed against it. This server answers one request
//! at a time from one client over a pipe, never sends a request of its own, and keeps no
//! state: the protocol it needs is a function from a line to a line, a few hundred lines
//! with their tests. The SDK would bring an async runtime, a schema generator and a macro
//! crate into a binary that is otherwise a synchronous command line tool which starts in a
//! few milliseconds, and its release cycle would decide when the revision of 2026-07-28
//! (no handshake, per-request metadata, `server/discover`) is spoken. Written by hand, both
//! eras are served by the same few functions and every rule the server follows is a test
//! in this crate.

pub mod args;
pub mod protocol;
pub mod render;
pub mod tools;

use std::io;

pub use innerword_agent::{
    ErrorKind, Item, Library, POSITION_NEEDS_A_HEADING, POSITION_TAKES_NO_HEADING,
};
pub use protocol::{Server, ServerInfo};
pub use tools::{Failure, Reply, Toolbox};

/// The name of the server in the protocol (`serverInfo.name`) and the name agents
/// register it under.
pub const SERVER_NAME: &str = "inner-word";

/// What the server tells a model about itself (the `instructions` of the protocol).
pub const INSTRUCTIONS: &str = "Inner Word is the user's writing app for macOS; its library holds their \
documents (books, chapters, posts, notes) in folders. These tools work on that library directly, whether or \
not the app is running. Documents and folders are named by id or by their path in the library \
(\"The Salt Road/Part one/Chapter 1\"; the last part alone is enough when nothing else has that name, and a \
name that fits several items fails with the list of them); every result carries ids, and an id is exact. Text goes in and comes out as Markdown. \
An image in a text is a line ![description](image:<id>): keep the line where the image should stay (it keeps \
its size), leave it out and the image is removed; add_image, or a line ![description](/absolute/path.png) in \
the Markdown you write, brings an image in from a file. \
A page (page:<id>) is a web page kept whole as it was saved: read_document gives the text it shows, export \
writes it as a folder or a PDF, add_page adds one from an HTML file or folder, and its text cannot be changed. \
A whiteboard (board:<id>) is a drawing the user makes in the app with Excalidraw: read_document lists its \
elements with their ids, create_board makes one, add_to_board draws on it (shapes, arrows, text, frames, pictures \
from files), update_board and remove_from_board change it by id, and export writes it as a PDF. \
A book (book:<id>) is a PDF, an EPUB or another book the user reads in the app: read_document gives where they \
are in it and the notes they wrote, never the book's own text, and export writes its file or its notes. \
Start with list_library or search_library. To change part of a text use edit_document (an exact piece of \
text), replace_section or append_to_document rather than replace_document; to review a text without changing \
it, use add_comment. Before every change the text as it was is kept as a version (list_versions, \
restore_version), deleting means the trash, and dry_run reports what a tool would do. While Inner Word is \
open, a change is carried out by the app itself: it appears in the user's window at once and they can undo \
it there, so say what you changed. A change fails with the error app_is_open only when the app did not make \
it (the user switched changes by agents off, or the app is an older version, or it did not answer); the \
message says which and what to do, and tools that read work all the same.";

/// The identity of this server.
pub fn server_info() -> ServerInfo {
    ServerInfo {
        name: SERVER_NAME.to_string(),
        title: "Inner Word".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        instructions: INSTRUCTIONS.to_string(),
    }
}

/// An MCP server over the operations on `library`.
pub fn server(library: Library) -> Server<Toolbox> {
    Server::new(Toolbox::new(library).fetching_afresh(), server_info())
}

/// Serves MCP on standard input and output until the input ends.
pub fn serve_stdio(library: Library) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    server(library).run(stdin.lock(), stdout.lock())
}
