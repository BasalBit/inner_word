# Books: design

Status: the spec the builders work from. Written 2026-12-30 against `main` at fd5a2fcc
(0.13.1), on branch `books`, in a worktree of its own. Section 1 is what was tried before
anything was promised. "As built" at the end is filled in by the builders.

A **book** is a file somebody reads (a PDF, an EPUB, a Kindle or FB2 book without copy
protection, a comic archive) kept in the library **as it is**, beside the documents, and
read in the window. Inner Word remembers **where the reader is**, and the reader can
**write on it**: with a pencil on the pages, with highlights and underlines on the text,
with typed notes and with bookmarks. The file is never changed, never converted and never
interpreted into the library: no OCR, and none of the book's text is stored.

## 1. What was tried first

In real WebKit (macOS 27.0.1), under the app's scheme and a policy as strict as the
whiteboard's, off screen:

| What | Result |
|---|---|
| EPUB, AZW3, MOBI (Project Gutenberg's Alice), FB2, CBZ through foliate-js 78914aef | all open in 0.6 to 0.7 s on a busy Mac, with title, author and contents |
| Closed and opened again at the kept place | the same words at the top of the page, all five |
| PDF, 400 pages, through pdf.js 6.5.438 | open 0.16 s, a page drawn at 2x in 19 to 71 ms |
| PDF, 600 pages, 300 MB, read in ranges | open 0.23 s after reading 2.4 MB; 9.7 MB after six pages far apart |
| A pencil stroke of 130 points over a page | drawn, 2.3 KB as shares of the page |
| An EPUB with seven kinds of script in it | nothing ran; under a loose policy (the control) six ran |
| 300 MB as one row of SQLite | the write takes 10 s and holds the lock: **every save beside it would fail at 5 s** |

Two findings the build has to answer: after a change of the text size foliate shows a page a
little further on (go to the kept place again after every change of the layout), and closing
a view without `close()` raises errors in the paginator.

## 2. Decisions

1. **One viewer for every format**, in the web view pages and whiteboards have
   (`innerword-web`), run by a bundle of its own as Excalidraw is: `crates/innerword-book-web`,
   built offline into a committed `dist/`. foliate-js (MIT) for the flowing formats, pdf.js
   (Apache-2.0, the `legacy` build) for PDFs. PDFKit was the other way for PDFs: a second
   kind of native view with its own focus, holes, menu and notes, for one format only.
2. **Formats**: PDF; EPUB 2 and 3; MOBI, AZW, AZW3 (KF8); FB2 and zipped FB2; CBZ. Decided by
   the bytes, never by the name. Refused with a sentence that says why: a book with **copy
   protection** (Kindle, Adobe, Apple: it opens only in the shop's own app), KFX, CBR, DjVu,
   a PDF that wants a password.
3. **A book is a row of `documents`** with `kind = 'book'`, `book:<id>` in every output, "book"
   in sentences. Tree, folders, order, trash, rename, quick open and search work as they are.
4. **Its content is a small manifest** (section 3) and never changes after the import. The
   file's bytes are in `images.db` `files` **in pieces of 8 MiB**, each under its hash and in a
   transaction of its own, so no save waits for a book, a range is read without the rest, and
   the copy among the backups, the damaged-file handling and the collector cover books with
   no new code. At most 1 GB a book.
5. **The place and the notes are tables of their own** (section 4), a row a note, written as it
   is made. Not in the content: a thousand strokes would be written again with each one.
6. **Schema 7 of `library.db`**, taken lazily in the transaction of the first `create_book`, so a
   library without a book stays readable by 0.13.
7. **The pencil is for pages that stand still**: PDFs, comics, EPUBs of fixed layout. In a
   flowing book a line drawn around a word would be around another word after a change of
   the text size or the window; there it is highlight, underline and typed notes, which are
   anchored to the words. The pencil's button is not there, and its key says why.
8. **The library search finds a book by its title, its author and what was written on it**, not
   by its text. Find in the open book searches the book itself, live.
9. macOS 12.3 for the view as for pages. pdf.js's legacy build asks for Safari 18's WebKit
   (macOS 13 with its updates); where something is missing the reader says so in the page and
   the file can still be exported. Not testable on this Mac.

## 3. The manifest (`crates/innerword-book`, pure Rust, no GPUI)

```json
{"format":"innerword-book","version":1,"kind":"epub","name":"alice.epub","len":189034,
 "sha256":"<64 hex>","part":8388608,
 "parts":[{"file":"<32 hex>","len":189034}],
 "title":"Alice's Adventures in Wonderland","authors":["Lewis Carroll"],"language":"en"}
```

`"file":"<32 hex>"` is the token the store reads (`Store::referenced_files`): do not rename it.
Unknown fields are kept. The crate has:

- `sniff(&mut impl Read + Seek) -> Result<Sniffed, Refusal>`: the kind, copy protection, title,
  authors, language. ZIP by its directory (EPUB: `mimetype` or `META-INF/container.xml`; copy
  protection: `META-INF/rights.xml`, `sinf.xml`, or an `encryption.xml` with an algorithm other
  than the two font obfuscations; CBZ: only pictures and `ComicInfo.xml`; a zipped FB2: one
  `.fb2`). MOBI by its PalmDB header (`BOOKMOBI`; encryption type 1 or 2 is protected; EXTH for
  the title and authors). PDF by `%PDF-` in the first 1,024 bytes; `/Encrypt` is left to the
  viewer. Sizes read from a file are never trusted: a cap on every read (OPF 4 MB, an XML of
  FB2's description 1 MB), entity expansion off, no zip bomb unpacked. Never a panic.
- `Refusal::sentence(name)`, `Manifest` (read, write, `part_of(offset)`), the limits.
- `Pieces`: reads a file piece by piece, gives each to the caller to store, and the whole
  file's SHA-256 at the end. An 1 GB book never stands in memory.
- `Place`, `Note` and their JSON (section 4), the check of what a view posts (kinds, lengths,
  finite numbers within 0 and 1, colours of the list), and `notes_as_markdown`.

The title is the book's own when it has one, else the file's name without its extension. A PDF
gets its file's name (the title inside a PDF is rubbish too often: "Microsoft Word - final3").

## 4. The place and the notes (`innerword-store`, schema 7)

```sql
CREATE TABLE book_reading (
    document_id INTEGER PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE,
    place       TEXT    NOT NULL,            -- JSON of innerword_book::Place
    fraction    REAL    NOT NULL,            -- 0..1, where the reader is
    furthest    REAL    NOT NULL,            -- 0..1, the furthest read
    furthest_place TEXT NOT NULL,
    label       TEXT    NOT NULL DEFAULT '', -- "Page 132 of 400", "Chapter 6"
    finished_at INTEGER,                     -- set by the reader's command only
    opened_at   INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE TABLE book_notes (
    id          INTEGER PRIMARY KEY,
    uid         TEXT    NOT NULL UNIQUE,     -- 32 hex, made by the view, so an undo brings the same note back
    document_id INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    kind        TEXT    NOT NULL,            -- 'ink' | 'highlight' | 'underline' | 'text' | 'bookmark'
    place       TEXT    NOT NULL,            -- JSON of Place, where the note is
    sort        REAL    NOT NULL,            -- 0..1, the order in the book
    data        TEXT    NOT NULL,            -- JSON: strokes, width, colour, box
    quote       TEXT    NOT NULL DEFAULT '', -- the words marked
    text        TEXT    NOT NULL DEFAULT '', -- what the reader wrote
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE INDEX book_notes_by_book ON book_notes(document_id, sort, id);
```

`Place` is `{"page":131,"y":0.32}` (from 0, `y` a share of the page) for pages that stand still
and `{"cfi":"epubcfi(…)"}` for a flowing book; both carry `"fraction"`, which is where the reader
goes when the rest no longer resolves. Ink is `{"color":"red","width":0.004,"points":[[x,y,p],…]}`,
shares of the page's width and height, at most 4,000 points a stroke (longer ones are two).

Methods: `create_book`, `book_reading`, `set_book_place` (never lowers `furthest`),
`set_book_finished`, `book_notes`, `put_book_note` (insert or replace by uid, only within its
book), `delete_book_note`, `books()` (with fraction and counts, for listings). A note's change
renews `plain_text` (authors, then the notes' quotes and texts) in the same transaction, so the
search follows. `duplicate_document` and `duplicate_folder` take the notes and the place along
under new uids. `save_document`, `save_page` and `save_board` refuse a book (`WrongKind`). Every
writing transaction is an immediate one.

**Never lose the place** (what the feature is for): the view posts where the reader is 300 ms
after they stopped moving, at least once a second while they do not stop, and at once when it is hidden; the app writes it in the background;
every end (another item, closing, quitting, the signals) asks the view first, as a whiteboard is
asked, and writes. Kill the app and at most the last second is missing. **Going
somewhere is not reading**: following the contents, a link, a find or a note keeps the place
left behind ("Back to page 132", `cmd-[`), and `furthest` moves only by turning pages and
scrolling, never by a jump.

## 5. The bundle (`crates/innerword-book-web`)

Laid out as `innerword-board-web`: `web/` (package.json with exact versions, the lockfile,
`build.mjs` with `--check`, `src/`, `vendor/foliate-js/` at 78914aef with its LICENSE and only the
files used, `UPGRADING.md`), the committed `dist/` with `MANIFEST.json` and `NOTICES.txt`, a small
Rust library (`Assets::find`, `Contents/Resources/Reader` in the app; the messages; the calls;
the keys). `npm ci --ignore-scripts` is the only step that reaches the network.

**The page**: the book fills it. One small pill of tools at the bottom, which goes when the
reader reads on and comes with the pointer or a tool's key: Read, Pencil, Highlighter, Write,
Eraser, five colours, two widths. A side list (contents, notes, bookmarks, in tabs) on `cmd-shift-l`,
closed to begin with. Paper and Night as in "Design language"; a PDF's pages stay as they
are, with a switch that dims them at night. English only, no emoji.

- PDF: pdf.js's `PDFViewer` (pages made as they come into view), its text layer, find controller
  and links; read through `PDFDataRangeTransport` in ranges of 256 KB with auto-fetch off;
  `isEvalSupported: false`, XFA off, no scripting sandbox.
- Flowing books: foliate's `view.js`, paginated (one or two columns) or scrolled; a text size,
  a font (the book's, Charter, the system's) and line spacing, kept for all books.
- CBZ and fixed EPUBs: foliate's fixed layout.
- **Archives are read in ranges too**: a `Blob`-like reader over `_book?` ranges for zip.js, so a
  comic of 400 MB is never whole in memory.

**Isolation.** A book is untrusted. Every section's document is cleaned before it becomes a
`blob:` (script elements, `on*` attributes, `javascript:` addresses, `iframe`, `object`, `embed`,
`base`, `meta http-equiv`, forms' actions removed); the policy forbids every script but the
bundle's; nothing reaches the network (the rule list, the policy). `innerword-web` gets one new
switch, `ViewExtras::blob_frames`: subframes from `blob:` of the view's own origin may load, every
other one is still cancelled, and the bridge goes on refusing whatever is not the main frame.
Whiteboards and pages behave exactly as before. An external link opens in the browser by the
reader's own act only, as on a page.

**Served**: the bundle, `book.json` (manifest without its parts, place, notes, the reader's
settings, theme), and `_book` with ranges (at most two pieces in memory).

**Messages to the app** (`innerwordBook`; each a JSON object with `kind`, at most 4 MB):

| `kind` | Fields |
|---|---|
| `ready` | `layout: "fixed" \| "flowing"`, `pages`, `title`, `authors` |
| `place` | `rev`, `place`, `fraction`, `label`, `by: "reading" \| "jump"` |
| `note` | `rev`, `note` (uid, kind, place, sort, data, quote, text) |
| `note_gone` | `rev`, `uid` |
| `settings` | the reader's settings |
| `status` | `rev`, `tool`, `pointer_down`, `editing`, `can_undo`, `can_redo`, `back` (label or null), `selection` (bool) |
| `help` | the list of shortcuts is wanted |
| `error` | `code: "password" \| "damaged" \| "unsupported" \| "old_webkit"`, `message` |

**Calls into the page**: `collect` (answers with everything unposted), `go({place})`, `turn(±1)`,
`back()`, `furthest()`, `tool(name)`, `color(name)`, `note_here()`, `bookmark()`, `mark(kind)` (the
selection or the found words), `undo()`, `redo()`, `zoom(..)`, `find({query, next, case})`,
`side(tab \| null)`, `theme(..)`, `settings(..)`, `goto_note(uid)`, `edit_note(uid)`,
`delete_note(uid)`.

A note is stored when its message is in; what cannot be stored stays in the view, is tried
again, and the save state says so with the reason, as a whiteboard's does.

## 6. In the app

- **In**: File > Import Book…, "Import Book…" beside "Import Page…" in the library's menus, and a drop on
  the sidebar or the text. Read, sniffed and stored in the background with the note and Cancel of the
  page import, one summary a gesture. A file the library has already (its SHA-256) opens the book
  that is there instead of a second copy.
- **`WebItem::Book`**, a third half of the open web item, key context `BookView`. What does not apply says so
  in a toast and is left out of the palette, as on a page.
- **Where you are**, everywhere: the library's row of a book has its own icon and, once begun, its
  percent at the right ("33 %", a tick when finished); the status bar says "Page 132 of 400 · 33 %", or
  the chapter in a flowing book, with a menu (Back, Go to Page…, Furthest Read, Mark as Finished); quick
  open shows the percent; **Continue Reading** (palette, File menu) opens the book read last where it was left.
- **Commands** (category "Book"; every one also in the menu bar's Book items under Insert and View, the
  title's menu and the page's right-click menu): Import book, Continue reading, Next page, Previous page,
  Go to page…, Back to where I was, Go to furthest read, Mark as finished, Read, Pencil, Highlighter,
  Write on the page, Eraser, Highlight, Underline, Add note…, Add bookmark, Next and Previous note,
  Contents and notes, Export notes…, Export book file….
- **Keys on a book** (`BookView`, changeable like all others): arrows, space, page keys turn; `cmd-[` back;
  `cmd-shift-h` highlight and `cmd-u` underline the selection, `cmd-d` bookmark, `cmd-opt-m` note, `cmd-z` /
  `cmd-shift-z` undo and redo; `cmd-f`, `cmd-g`, `cmd-shift-g` find; the zoom keys zoom pages and size text;
  `escape` goes back to Read. Everything but drawing a line works without a pointer.
- **Export**: the book's file as it came (its hash checked), and the notes as Markdown (place, quote,
  text, in the book's order).
- **The assistant** and the quick chat say a book is not sent to them. **Agents**: `innerword books`, `get
  book:<id>` and `read_document` give the title, the place and the notes (never the book's text), `export` the
  file or the notes; a text operation on a book is exit code 15. Adding books is the app's for now.
- **Without a page engine** a book shows its title, place and notes, and the sentence why.
- `state` has `book=[id=12 kind=pdf state=loaded page=132/400 fraction=0.33 furthest=0.41 tool=read notes=7
  dirty=no back=no]`; steps `book:import:<path>`, `book:wait`, `book:go:<fraction>`, `book:turn:<n>`,
  `book:scroll:<points a second>[:<ms>]`, `book:press:<keys>`, `book:ink:<json>`, `book:notes`,
  `book:js:<script>`.

## 7. Tests

- `innerword-book`: every format from bytes made in the test, every refusal, damaged and hostile files
  (random bytes, cut files, a zip bomb, 10,000 mutations), pieces against the file.
- `innerword-store`: the step and what refuses it, lazily; place, notes, search, duplicate, trash, purge,
  the collector and the backup's copy with a book of three pieces; a save beside an import waits no
  longer than one piece's write.
- `innerword-web`'s WebKit program with the real bundle: each format opened, turned, closed, opened at the
  same words, also after a change of size; ink, highlight, note, undo; the hostile EPUB **with its
  control**; nothing asked of the network; whiteboards' frames still all cancelled.
- The app on the fake engine: import, refusals, the same file twice, the place written at every end, notes,
  jumps and Back, keys, menus with the pointer, no engine, agents while a book is open. The story test
  gets a book.
- By hand only: a real pen or trackpad, a drop from the Finder, an old macOS.

## 8. Not in this version

The pencil in flowing books; a PDF with the notes drawn into it; notes shared between Macs; books added
by agents; a book's text in the library search or for the assistant; dictionaries, reading aloud, reading
time and streaks; more than one book open at a time; CBR, DjVu, KFX; books with copy protection.

## 9. Small in what is shared

Books live in crates and files of their own (`innerword-book`, `innerword-book-web`,
`workspace/book*.rs`); the files every feature shares get the smallest additions. A note is one
row with a uid of its own and the time it changed, so that one note, not a whole book of them, is
what a later version would compare between two Macs.

## 10. As built

### The foundations (`innerword-book`, `innerword-store`)

- A zipped FB2 (`.fbz`, `.fb2.zip`) is a kind of its own, `fbz`: the view has to be told to unzip it.
  Refused with a sentence of their own besides those of section 3: Topaz, CB7, DjVu, archives with a
  password, Readium LCP and `.acsm` tickets. Numbers out of range in a place or a note are brought into
  range, a quote is cut; only what cannot be read at all is an error.
- The index of the notes has `kind` as its last column, so that the counts of the list of books read no
  stroke. A changed note moves the document's `updated_at`; a place, an opening and "finished" write
  `book_reading` alone. The words of a book are 0.
- A copy of a book (of the item, or with its folder) has its place, and its notes under uids of their own.
- The collector and the copy of the pictures wrote every row of a run in one transaction. A stamp
  rewrites a whole piece, so they now write 32 MB at a time and let others in between, and free pages are
  given back 16 MB at a time. Measured with 512 MB in release: the import 2.3 s, the first copy 3.0 s, the
  stamps of a deleted book 3.6 s, its collection 10.7 s; the longest a small file waited beside them was
  0.7 s, a save of a text 10 ms. A place is written in 0.04 ms, a note in 0.17 ms.

### The reader (`innerword-book-web`, the view in `innerword-web`)

- `dist/` is 200 files, 4.7 MB. pdf.js's own Liberation Sans is an old one under the GPL and is left out:
  the Mac's fonts stand in for the ones a PDF names and does not bring; two symbol fonts are kept. pdf.js
  6.5 has no `isEvalSupported` any more; the policy forbids eval as before.
- The status says the zoom, the find and the open list too, a turn can be asked for by side (`left`,
  `right`, for books read from right to left), and `collect` answers the messages themselves, so that one
  reader of messages takes both.
- **A book is held twice.** Every section is cleaned of all that could run or load, and read again until it
  is clean; and the policy lets nothing run. The WebKit cases hold each by itself with a hostile book, and
  its control shows the same section running and reaching the bridge under a loose policy.
- The place kept is the one that was asked for; only a movement of the reader's replaces it, because
  foliate drifts on a little after every new look. Held for every format through size, letters, spacing,
  flow, columns, zoom, theme, window and a relaunch.
- foliate keeps its frames behind closed shadow roots, and WebKit opens no window for a click in one of its
  sandboxed frames: a link of a book opened nothing. The roots are opened by the build, and a link of the
  page's own is pressed in its place, which the app's rule for links then judges as everywhere.
- A Kindle book that was cut off would open as far as it goes; the reader looks whether its last record is
  there and says that the file is damaged.

### In the app (`innerword-app`, `innerword-library`)

- `books.rs` (what the view is served, the fake engine's book), `workspace/book.rs` (the open book, its
  commands, its ends), `workspace/book_writes.rs` (what waits to be stored), `workspace/book_import.rs`,
  `workspace/book_export.rs`, `book_steps.rs`.
- **What is read and written is one queue.** A batch of it is on its way to the background connection at a
  time; what comes meanwhile waits behind it, a newer place takes the older one's turn. A batch that fails
  goes back and is tried again every five seconds; the reader is told once, and the save state says so until
  it worked. At an end what still cannot be stored is written to `Recovered/book-<id>-<ms>.json` beside the
  library, and a toast shows where.
- **Every end asks the page first** for what it has not posted (at most a second): another item, the trash,
  Reload, Save Now, an export, the window, quitting, a signal, an agent's request while a book is closing.
  A quit nobody announced stores what was posted. The page posts a place 300 ms after the last movement and
  at least once a second while the pages go on moving, so a process that is killed loses a second at most.
- **Furthest** moves only by reading; reading on where a jump went counts.
- **Import** of a file whose book is in the trash brings that book back, with its place and its notes. It
  works without a page engine too. A picture chosen with Insert > Image… is never taken for a book.
- **Keys.** The turns and the letters of the tools are the page's own and are listed as fixed rows "On a
  book"; the commands beside them can be given keys. Everything with `cmd` is changeable.
- Print, the PDF export, the version history, comments and the document settings say why a book has none. The
  exports of a folder leave its books out and say so.
- `page=` in `state` is the page at the upper edge of the view, the status bar names the one that is mostly
  seen. `book:ink` is a real drag of the left button; a script's own events do not reach the
  pages of a comic, which are behind foliate's shadow roots.
- Run by hand with a PDF of 400 pages and one of 600 (315 MB), an EPUB, a MOBI, an AZW3, an FB2 and a CBZ:
  each opened after a relaunch at the place it was left at, with its notes; the PDF, the EPUB also after
  `SIGTERM` right behind a turn and `SIGKILL` a second behind one.

### The review

What was wrong and is mended, most of it shown by a failing check or a run first; the copy's mend and the one
for a place that failed came together with their tests (`innerword-web`'s cases `book_told` and `book_astray`, the app's `tests/suite/books.rs`):

- **The place**: opening a book again raised "furthest read" to where a jump had gone; going back counted as
  reading; what an end asked for in the middle of a turn was the page before it, and in the middle of a jump
  counted as reading; the wait of 300 ms began again with every movement, so whoever kept scrolling was never
  written down. A place that could not be stored could be stored later over a newer one.
- **The notes**: words being typed on a page or beside it were posted only when the note was finished. They are
  posted as drafts 0.8 s after the last key.
- **Turning**: with a mouse (scroll bars that take room) the first press on a page shown whole did nothing to be
  seen; two pages side by side did not come back when they were chosen again; a turn that failed is no longer in
  the way of the next (made safe, never seen to happen).
- **A copy** of the open book did not have the last turn and the last line. Typing `0` into Go to Page ended a
  debug build.
- **A long scan**: pdf.js looks for the last page and asks for hundreds of stretches of the file at once, which
  held 64 threads. The page now asks for four at a time, in the order of the file.

- **Two movements at once** ended the turning of an EPUB, a Kindle book, an FB2 or a comic for good: foliate
  shows a section in a frame and waits for it to load, a second movement took that frame away, and the first
  one waited for ever with every turn behind it. Turns waited for each other; a jump, a link, a find's result
  and a change to two pages did not. Everything that moves the view is one queue now (`flow-engine.js`,
  `#inTurn`). Seen on a loaded Mac in 5 of 18 runs of `book_told`; held by `book_astray` with thirty movements
  that nobody waits for, which the reader before it fails for all three layouts.

### A large book

The owner's first try of 0.14.0: a printed book of 1,122 pages as a PDF, imported and scrolled from its first page,
stood still for seconds at a time. Everything before that had been tried with small files and page turns. The
causes, each measured with real scroll events (`book:scroll`) against the reader before it:

- **The links of the contents.** pdf.js cuts a link that `QuadPoints` give in pieces with a mask of SVG each, and
  WebKit draws a picture for each mask whenever anything near it moves: with forty links a page nothing was drawn
  for as long as the contents were scrolled (2 to 4 s). They are outlines now (`clip-path: polygon`, `#outlines`).
- **The cover.** Twenty see-through layers, for each of which pdf.js reads the whole page back: 2.4 to 3.5 s in which
  the page did nothing else. Pages are drawn on a thread of their own (`rendererSrc`), and what a page is put together
  from is in main memory.
- **Every page.** pdf.js keeps the canvas of a page in main memory, and WebKit copied all of it (15 MB) for each strip of
  the window it drew: three quarters of the time in the middle of the book. The canvas that is shown is the graphics
  chip's (`Canvases`).
- **The first movement of the fingers** waited for the page, because a listener might have held it back. There is such a
  listener only while ctrl is down or a stroke is drawn (`#wheels`).
- **A flick, and an arrow key that is held,** drew every page that went past. Those are left out and drawn where it lands
  (`#flies`).

Held by `book_scrolls` in the WebKit program: a homemade contents of thirty pages, on which the reader before it drew
two frames in three seconds. **A new reader is tried with a large printed book, from its first page, right after the
import**, not only with small files.

### Before the release

Tried with libraries of 0.13.1, disks of 45 MB and 1 GB that were filled, `SIGKILL` at any moment, and 35 hostile
files. Mended, each with a test that fails without it:

- **An import on a full disk** left its pieces and no room, and the next launch could not open the library. The room
  is looked at before each new piece, and what came to nothing goes at once.
- **The copy among the backups** filled the disk to its last byte. It leaves 100 MB and is tried again.
- **A library another program holds** at an end was waited for once for every note: five seconds each, more than a
  minute with twelve. It is waited for once.
- **What was written to `Recovered/`** at an end was read by nothing. The next opening of the book takes it back.
- **A missing piece** that was imported again left the open book saying that its file could not be read.
- **A PDF whose pages point at each other** showed an empty page and no word for ever.

Held: an import into a library of 0.13.1 killed at 48 moments left schema 6 without the book or schema 7 with all of
it; 24 kills while reading lost a second of the place at most and no note a tenth of a second old; of 35 hostile files
(scripts, frames, forms, launch actions, zip bombs, entities, 300,000 entries, pictures of 60,000 x 60,000 pixels) none
reached a listener on 127.0.0.1, wrote outside the library or kept the main thread for longer than 17 ms. Such a
picture takes WebKit's process of the page to 3 GB for a moment; the app stays as it is.

Measured in the debug build:

| | |
|---|---|
| A novel of 400 pages, opened again | 0.29 s |
| A PDF of 313 MB, 300 scanned pages | 11.1 to 11.3 s (20 to 22 before the queue); every piece is read and its hash checked once, which an unoptimised build does slowly |
| The import of that PDF | 33 s with a tool writing into the library without a pause beside it, 12 to 20 s alone; the app at 82 to 86 MB |
| A text saved beside that import | 1,234 appends by the tool, each from its start to its answer: 23 ms at the median, 1.7 s at most |
| Memory while turning the 313 MB PDF | the app 96 to 124 MB, WebKit's page 190 to 580 MB, its drawing 12 to 163 MB |
| Forty turns and bookmarks in 4 s | the main thread kept a 4 ms timer waiting 5.1 ms at most, no frame over 6.4 ms |

In the release app of a trial bundle (`ready after`): an EPUB opened again in 0.13 s, the novel in 0.16 s, a scan of
315 MB in 0.25 s. There seven books (PDF, a 315 MB PDF, EPUB, MOBI, AZW3, FB2, CBZ) were read to a place, marked,
turned once more and left with `cmd-q` at once: each came back at that last page with its notes.

Run by hand besides: eight `SIGKILL`s at random moments of turning pages, the library
whole each time and the place never behind what `state` had said last; two books opened in turns, six times
with a turn and a bookmark and eight times without waiting, each with its own place and notes; a library held
by another connection for eight seconds, "not saved" said meanwhile and everything stored after it.

Known and left as it is: a PDF is recognised by its first 1,024 bytes only; a toast lies over the reader's
tools; a book of one screen is read to 100 % when it is opened; a second bookmark on a page takes the first one
away (a page can be two turns long); an agent's copy of the open book can lack the last second of what its page
holds.

**Checked by hand only, or by nothing**: a real pen, trackpad or mouse on the page and in a flowing book, a
drop from the Finder, the open and the save panel, the keys and the menu bar in a window that is really active,
a link of a book opening the browser, the clipboard, a macOS older than this one, an Intel Mac, books of many
publishers. `scripts/bundle.sh` adds a book to the bundled app and exports it with the bundled tool (its smoke test).
