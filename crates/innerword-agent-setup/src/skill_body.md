# Inner Word

Inner Word is a writing app for macOS. Its library holds the user's folders and documents (books, chapters, drafts, posts, notes) as rich text. `innerword` is its command line tool: it reads and changes that library, whether the app is running or not.

## Calling the tool

The tool is not on the PATH. Call it by its full path, written exactly as it is here (the quotes are needed when the path contains a space):

```
innerword --help
```

Every example here is a complete command line. Only the ids, names and files in them are made up.

- `--help` lists every command. After a command (`edit --help`) it explains that command, with examples.
- `--json` after any command prints the result as JSON on standard output. Errors go to standard error, and the exit code says what kind of failure it was.
- A document or a folder is named by its id (`doc:12`, `folder:3`) or by its path in the library (`"The Salt Road/Part one/Chapter 1"`). Every output shows ids. Once you have an id, use it: a name can fit several items, an id cannot.
- Text goes in and comes out as Markdown. Give it with `--content "..."`, with `--file <path>`, or on standard input with `--stdin`. `--content` is taken as it is: a `\n` in it is a backslash and an n, not a line break. For anything longer than a line, write a file and pass `--file`: that avoids shell quoting mistakes.

## While Inner Word is open

You can read and change the library whether the app is open or closed.

While the app is open, a change is not written behind its back: the tool hands it to the app, the app makes it, and the user sees it in the window at once, with a short note that names you. They can take it back there with Undo, and the version from before the change is in the version history. A read gives you the text as it is on their screen at that moment, also what they typed a second ago. So:

- Say what you changed and in which document, every time. The user sees the result arrive, not your commands.
- Pass `--author` with your name. The note in the app and the version kept before the change carry it.
- Read right before you change, and keep each change small and exact: the user may be writing in the same document.

Exit code 5 means that the app is open and did not make the change. The message says which case it is and what to do:

- Changes by agents are switched off in the app (the switch "Agents can make changes while Inner Word is open" in its Agents panel), or the app is another version than this tool (one before 0.6.0 takes no changes at all). Nothing was changed. Do not retry, and do not quit the app yourself: tell the user what the message says, and wait. Reading in the meantime is fine.
- The app was busy for a moment (the user is in the middle of typing a character, a dialog is open, the app is quitting). Nothing was changed: run the command again after a few seconds.
- The message says that it is not known whether the change was made. Read the document again before you repeat anything.

## Commands

Look around:

```
innerword list
innerword list "The Salt Road/Part one"
innerword search "lighthouse keeper" --limit 5
innerword recent
innerword info doc:12
```

`list` prints the library as a tree with ids, `search` is full-text with snippets, `info` gives the path, the word and character counts, the dates, the headings and the settings of one item.

Read a document:

```
innerword get doc:12
innerword get doc:12 --format text
```

Markdown is the default. `--format text` is the plain text without markup. `--section "<heading>"` prints only what stands under that heading, and `--comments` adds the comment threads below the text.

Write. Every command that changes something takes `--dry-run`, which reports what would change and changes nothing:

```
innerword create "Chapter 4" --in "The Salt Road/Part one" --file chapter4.md
innerword edit doc:12 --old "teh lighthouse" --new "the lighthouse"
innerword append doc:12 --file scene.md
innerword insert doc:12 --after "Chapter 2" --content "*Three days later.*"
innerword replace-section doc:12 "Synopsis" --file synopsis.md
innerword set doc:12 --file rewritten.md
```

`edit` replaces an exact piece of text. `--old` is the text as `get --format text` prints it (a piece copied from the Markdown is found too) and must stand in the document exactly once: quote enough of the words around the change to make it so. The words you quote and leave as they are keep their formatting, and so does everything around them, with its comments. When the text occurs several times the error lists the places with their numbers; `--occurrence <n>` takes one of them and `--all` every one. `find doc:12 "some words"` shows where a text stands without changing anything. `insert` also takes `--at-start`, `--before <heading>` and `--end-of <heading>`. `replace-section` replaces what stands under a heading and keeps the heading. `set` replaces the whole text and is the last resort.

Images. A document can hold images. When you read a document as Markdown an image is a line `![description](image:<id>)`; in the plain text (`--format text`) it has no text at all, not even its description. Keep that line as it is and the image stays, with its size. Leave it out of a text you write back and the image is removed (the version kept before your change still has it). To add an image, give a local file:

```
innerword image add doc:12 ~/Pictures/harbour.jpg --alt "The harbour at dusk"
innerword image list doc:12
innerword export doc:12 --to ~/Desktop/chapter.md
```

or write `![what it shows](/absolute/path.png)` in the Markdown you send. PNG, JPEG, GIF, HEIC, TIFF, WebP and BMP work; an address on the web stays a link. `image add` takes `--width <percent>` (a share of the text column), `--align left|center|right` and `--at` with a place; `image list` prints the images of a document with their sizes. `edit` refuses an `--old` that runs across an image (`find` says so of such a place): replace the text before and after it separately, or give `--old` as Markdown with the image's line in it. You cannot see a picture through this tool: to see an image, export the document as Markdown to a file. The pictures are written into a folder beside it.

Tables. A table is a GitHub table in the Markdown you read and write: a header line `| Item | Price |`, a delimiter line that gives each column's alignment (`---`, `:---:`, `---:`), then a line for each row. A table without a header row has an empty first line (`|  |  |`). A header row with nothing in it reads `| <!-- header row --> |  |`: keep that mark and the row stays (a table you write with an empty first line where such a row stands keeps it too). A row with more cells than the header line widens the table, and the result warns about it. A cell holds one line of formatted text; write a line break inside a cell as `<br>`. In the plain text (`--format text`) a row is a line, its cells are separated by tabs and a line break inside a cell reads as a space: that is the text `edit` matches. Quote such a line break as that space and it stays wherever `--new` keeps the space; quote it as `<br>` (as the Markdown has it) and `--new` says what takes its place, a space or another `<br>`. `edit` changes text inside one cell, so `--old` has to stay within one cell; the lines of `--new` become line breaks inside that cell and a tab a space, and the cells beside it are never touched. An `--old` that runs across cells, from text outside a table into it, out of it, or around a whole table is refused (exit code 2, `find` marks such a place), so that no cell is emptied; cells quoted with `|` as the Markdown shows them are refused the same way. To change a table's shape (a row, a column, an alignment, the header) give the whole table as Markdown as `--old` and the new table as `--new`. `set`, `replace-section` and a whole-table `edit` keep the rows and cells you leave as they are, with their colours and comments, while the table keeps its columns and its header row (rows can come and go, and a column's alignment can change); a table whose columns or header row change is made anew, and comments in it lose their place. The widths the writer gave the columns are kept while the number of columns stays; you cannot set them.

```
innerword append doc:12 --file prices.md
innerword edit doc:12 --old "Ink" --new "Dye"
innerword edit doc:12 --old-file prices-old.md --new-file prices-new.md
```

Pages. A page is a web page kept in the library as it was made, with its styles, scripts, fonts, pictures and sounds, so that it shows the same offline and for good. Add one from a file or a folder on this Mac: `innerword page add ~/Downloads/explainer --source-url https://claude.ai/artifact/… --folder "Claude Pages" --create-folders`. A folder is taken whole and opens with its `index.html` (`--entry` names another file). Everything the page loads from the web (fonts, libraries) is downloaded now and stored; a page that needs something that cannot be stored (data from a service, an embedded site) is not added, exit code 14 says why, and nothing is saved. With `--source-url`, adding the same address again changes nothing when the page is the same and updates it (keeping the old one as a version) when it changed. `innerword pages` lists the pages with their addresses. `innerword get page:12` gives the text the page shows. `innerword export page:12 ~/Desktop/page.pdf` makes a PDF of it. A page cannot be edited (exit code 15). A page in the trash is not added again (the line says "trashed"; `--include-trashed` adds it anyway). Warnings under a page's line (a piece it names that was not kept, data it kept on claude.ai) are for the user: pass them on.

```
innerword page add ~/Downloads/explainer --source-url https://claude.ai/artifact/ExampleArtifactId00002 --folder "Claude Pages" --create-folders
innerword page add --list pages.json --folder "Claude Pages" --create-folders --author Claude
innerword page list --json
innerword get page:12
innerword export page:12 ~/Desktop/page.pdf
```

To copy the user's claude.ai artifacts into Inner Word (Claude Code), use the Artifact tool and change nothing on claude.ai: never republish, edit or delete an artifact while you copy it, whatever an error suggests. List the artifacts (`action: "list"`, `scope: "mine"`, `limit: 200`). Run `innerword pages --json`, and skip an artifact whose address is there only when the day of its `content_at` is two days or more after the day the list says it was updated (the list gives a day, without a time or a zone); copy any other one again, which answers `unchanged` when nothing changed. Say which were skipped because they are in the trash. For each artifact to copy, list its files (`action: "list"`, `scope: "files"`, its `url`) and read them as files, so that they are saved as they were published, without `out_dir` (the default folder needs no approval):

- The listing says "an Artifact of type" (a Claude Docs document, a deck): do not read its files, they are the type's program and not the content. A Claude Docs document: export it with the Claude Docs connector's `export` tool (`format: "html"`; the answer is base64, decode it into a file) and add that file with the artifact's address. Any other type: report it as not copied, and why.
- The listing says it is a single page with no separately published files: read the page as a file (`action: "read"`, its `url`, `paths: ["index.html"]`). A read without `paths` gives the page inline and saves nothing.
- Otherwise read every file (`action: "read"`, its `url`, `paths` with every published path).

Add the folder the read names ("Files saved under …"). When the read's header or the files listing names the `assets` capability, list its assets too (`action: "list"`, `scope: "assets"`, its `url`), read each by its id (`action: "read"`, its `url`, `path` the asset id) and note the asset's url and the file it was saved to; without that capability it has no assets (listing them fails with `capability_disabled`: go on). Write a list `[{"path": "<folder>", "source_url": "<url as the list gave it>", "title": "<title>", "externals": {"<asset url>": "<saved file>"}}, …]` and run `innerword page add --list <file> --folder "Claude Pages" --create-folders --author Claude`. Report what was added, updated, unchanged, trashed and not added, with the reasons and the warnings. A page that uses claude.ai's own storage (`window.claude`, the `db` capability) is added, and its saved data stays on claude.ai: read its rows with the ArtifactData tool and keep them as a document beside the page, titled "<page title> (saved data)", with `innerword create`.

Whiteboards. A whiteboard is a drawing in the library, drawn in the app with Excalidraw: shapes, arrows, text, frames and pictures on a canvas. `innerword board new "Architecture" --in Sketches` makes one (with `--file shapes.json` it starts with elements). `innerword get board:12` lists its elements, one per line with id, type, position, size and text; `--format json` gives the scene as Excalidraw stores it. `innerword boards` lists the whiteboards. Add elements as Excalidraw's element skeletons: `innerword board add board:12 --content '[{"type":"rectangle","id":"api","x":100,"y":80,"width":200,"height":90,"label":{"text":"API"}},{"type":"ellipse","id":"db","x":420,"y":80,"label":{"text":"Postgres"}},{"type":"arrow","x":300,"y":125,"start":{"id":"api"},"end":{"id":"db"}}]'`. Give shapes room for their labels and leave out the width and height of text. A picture from a file of this Mac is an element too, `{"type":"image","id":"photo","x":640,"y":80,"path":"/Users/ada/Pictures/harbour.jpg"}` (a whole path, or one relative to the folder of `--file`; it is drawn at its own size unless you give `width` or `height`); the tool reads the file and the library keeps a copy, as it does for `innerword image add`. `innerword board update board:12 --content '[{"id":"api","dx":40,"backgroundColor":"#ffc9c9"}]'` moves, resizes, restyles or rewrites by id; `innerword board remove board:12 db` removes elements with their labels. Every change keeps the drawing as it was as a version first. A whiteboard is exported as a PDF only: `innerword export board:12 ~/Desktop/architecture.pdf`. Its text is not edited with `edit` or `append` (exit code 15). `innerword board add --help` lists every field an element may have.

```
innerword board new "Architecture" --in Sketches --create-folders
innerword board add board:12 --content '[{"type":"rectangle","id":"api","x":100,"y":80,"width":200,"height":90,"label":{"text":"API"}},{"type":"ellipse","id":"db","x":420,"y":80,"label":{"text":"Postgres"}},{"type":"arrow","x":300,"y":125,"start":{"id":"api"},"end":{"id":"db"}}]' --author Claude
innerword board add board:12 --content '[{"type":"image","id":"photo","x":640,"y":80,"path":"/Users/ada/Pictures/harbour.jpg"}]' --author Claude
innerword board update board:12 --content '[{"id":"api","dx":40,"backgroundColor":"#ffc9c9"}]' --author Claude
innerword board remove board:12 db --author Claude
innerword get board:12
innerword board list --json
innerword export board:12 ~/Desktop/architecture.pdf
```

Books. A book is a PDF, an EPUB or another book file that the user added in the app to read there. `innerword books` lists them with their authors and how far the user has read. `innerword get book:12` prints the title, the authors, where the user is in it, and the notes they wrote on it in the order of the book. The text of the book itself is not given: ask the user for the passage you need, or export the file. `innerword export` writes a book as the very file it came as, or its notes as Markdown (a path ending in `.md`). A book is moved, renamed, copied and trashed like a document. Its place and its notes are the user's own, and nothing here changes them (exit code 15).

```
innerword book list
innerword get book:12
innerword export book:12 ~/Desktop/alice.epub
innerword export book:12 ~/Desktop/alice-notes.md
```

Organise:

```
innerword mkdir "The Salt Road/Part two"
innerword rename doc:12 "Chapter 1: The Harbour"
innerword move doc:12 "The Salt Road/Part two"
innerword duplicate doc:12
innerword trash doc:12
innerword list --trash
innerword restore doc:12
```

`trash` moves a document or a folder to the trash, from where `restore` brings it back. Do not pass `--permanently` unless the user asked, in so many words, for something to be erased for good.

Comment, to review a text instead of rewriting it. The comments appear in the app's comments panel under the author name you give:

```
innerword comment list doc:12 --open
innerword comment add doc:12 --quote "the keeper could not swim" --body "Set this up earlier?" --author Claude
innerword comment reply doc:12 3 --body "Done in chapter 1." --author Claude
innerword comment resolve doc:12 3
innerword comment reopen doc:12 3
innerword comment delete doc:12 3
```

`--quote` is the exact text the comment is anchored to, as `get --format text` prints it, and it must stand in the document exactly once. The number after the document is the id of the thread, which `comment list` prints.

History. A version of the document is kept before every change this tool makes to its text (and before a comment is deleted), so anything can be taken back. The app shows these versions with their reason, such as "Before an edit by Claude", when you pass `--author`:

```
innerword history list doc:12
innerword history show doc:12 87
innerword history restore doc:12 87
```

Export a document, or a folder as one file, to Markdown, DOCX or plain text. The ending of the path chooses the format (`.md`, `.docx`, `.txt`). A file that exists is left alone unless you pass `--overwrite`:

```
innerword export "The Salt Road" --to ~/Desktop/salt-road.docx
```

## Working well

1. Read before you change. `get` the document first and work from what it says now, not from what you remember of an earlier turn: the user may have written since.
2. Change as little as you can. Use `edit` with exact text, or `append`, `insert` and `replace-section`. Do not rewrite a whole document with `set` to change a sentence: that discards the formatting Markdown cannot carry and the places comments are anchored to.
3. When the user asks for feedback, a review or suggestions, comment (`comment add`) and leave the text alone. Change the text when they ask for the change.
4. When you are not sure what a command will do, run it with `--dry-run` first.
5. Use the ids that earlier output gave you. After `create`, `duplicate` or `mkdir`, the output has the new id.
6. Tell the user what you changed and in which document. While the app is open they see the change arrive and can undo it there; they find every earlier version in the app's version history, and you can restore one with `history restore`.

## Exit codes

- 0: done.
- 1: failed. The message says why.
- 2: the command line is wrong, or what it asks for cannot be done as asked (a file that is no image, a text to replace that runs across an image or across cells of a table). The message says which; the command's `--help` has the rest.
- 3: not found (a document, a folder, a heading, a comment thread, a version, an element of a whiteboard). The message says what there is; check the id or the path with `list` or `search`, an element's id with `get`.
- 4: a name fits several items. The message lists them with their ids: use the id. For a heading that occurs several times, pass `--occurrence <n>`.
- 5: Inner Word is open and did not make the change. The message says why, whether anything was changed, and what to do; see "While Inner Word is open".
- 6: the text to replace or to comment on is not in the document. `get` it again and copy the text exactly.
- 7: the text occurs more than once. Quote more of the words around it, or pass `--occurrence <n>`, or `--all` to `edit`.
- 8: erasing for good needs `--permanently`. Only when the user asked for exactly that.
- 9: the item is in the trash (`restore` it first), or it is not and the command needs one that is. A whiteboard with nothing drawn on it has no PDF either.
- 10: there is no library at that place. Inner Word creates it on its first run.
- 11: another tool is writing to the library at this moment. Run the command again.
- 12: the file an export would write exists. Choose another path, or pass `--overwrite`.
- 13: the stored document cannot be read as a document. Leave it alone and tell the user.
- 14: the page could not be kept whole: it needs something that cannot be stored (data from a service, an embedded site, a piece that could not be fetched). Nothing was saved. Tell the user the reasons the message gives; do not try to rewrite the page.
- 15: a page, a whiteboard or a book where a document is needed, or the reverse. A page cannot be edited; to bring a newer copy, add it again with `page add` and its source address. A whiteboard is changed with `board add`, `board update` and `board remove`, and exported as a PDF only. A book is read in the app; `get` gives its notes, and it is exported as its own file or its notes.

Installed by Inner Word {{VERSION}}. The app's Agents panel updates or removes this skill.
