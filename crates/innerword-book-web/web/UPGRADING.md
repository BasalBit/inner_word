# Upgrading the reader's libraries

A new version of pdf.js or foliate-js is a change of its own, never part of another one
(`docs/books-design.md`, section 5). What the reader takes from each is listed here: read it
again in the new version and change what moved.

## The build

1. `npm ci --ignore-scripts --no-audit --no-fund` installs what `package-lock.json` names (the
   only step that reaches the network); `node build.mjs` writes `../dist`, `node build.mjs
   --check` builds it again elsewhere and compares every byte. `dist/` is committed with the
   change that made it.
2. pdf.js: change the exact version in `package.json`, `npm install --ignore-scripts --no-audit
   --no-fund`, then the build. It takes the *legacy* build (Safari of macOS 12.3 and later) and
   copies what pdf.js loads by itself: the worker, the renderer (the thread pages are drawn on),
   the cmaps, the colour profile, the decoders
   as WebAssembly and two symbol fonts. The other standard fonts are the Mac's own
   (`useSystemFonts`); its Liberation Sans is an old one under the GPL and must not come in.
   The build fails when a rule of `pdf_viewer.css` it needs is gone, when a licence text is not
   the one it was, and when a file has an ending without a media type.
3. foliate-js: `vendor/foliate-js` is a copy of the files named in `build.mjs`'s log
   (`BUILD-INFO.json`, `vendored`) at one commit, unchanged there. Copy them anew, change
   `FOLIATE_COMMIT` here and `FOLIATE_COMMIT` in `../src/lib.rs`, and read the licences of its
   own `vendor/` (zip.js, fflate) again. Three imports of its opener are left out; the build
   counts them (`LEFT_OUT`). Its three closed shadow roots are opened while it builds
   (`OPENED`): the app looks through them for the link under the pointer before it lets one be
   opened.
4. Licences are in `build.mjs` (`LICENSES`) and `licenses/`; read the head of the new
   `pdf.min.mjs`, `pdf.worker.min.mjs` and `pdf_viewer.mjs` for packages inside them.
5. `CARGO_TARGET_DIR=target-pure cargo test -p innerword-book-web`, then the whole WebKit
   program, `CARGO_TARGET_DIR=target-pure cargo test -p innerword-web`.

## What `src/` relies on

- **pdf.js** (`pdf-engine.js`): `PDFViewer` in its vertical scroll mode with `currentScale`,
  `getPageView(i).div`, the events `pagesinit`, `pagerender`, `pagerendered`, `updatefindcontrolstate` and
  `updatefindmatchescount` with `matchesCount`; that a page's element loses every child pdf.js
  does not know when it is drawn again (`surface.js` puts the layers back); a scale of 1 is 96
  dots to the inch where the reader's 100 % is 72 (`PER_PERCENT`); the classes `textLayer`,
  `highlight`, `selected`. A PDF's scripts never run: there is no `scriptingManager` and no
  sandbox. Pages are read by ranges (`disableAutoFetch`), so a large book opens at once.
  **What keeps a large book scrolling** (0.14.0 stood still for seconds on the contents of a printed
  book; `innerword-web`'s `book_scrolls` holds each): the class given as `CanvasFactory` (`create`,
  `reset`, `destroy`, `getNoAlphaContext`; the page's canvas on the graphics chip, the others in main
  memory), `GlobalWorkerOptions.rendererSrc`, `annotationlayerrendered` with `quadrilateralsContainer`
  and `clipPath > rect` (the masks of links become outlines), and `forceRendering`, by which the
  viewer draws the next page (not while pages fly past)
- **foliate-js** (`flow-engine.js`, `books.js`): `makeBook` is not used, every format is opened
  here (`EPUB`, `MOBI`, `makeFB2`). The event `load` with `doc` and `index`, `relocate` with
  `reason`, `create-overlay`, `draw-annotation`, `show-annotation`, `link` and
  `external-link` (the reader presses a link of its own page for it: WebKit opens no window for a
  click in foliate's sandboxed frame); `getCFI`, `goTo`, `goToFraction`, `search`; that annotations are keyed by
  their CFI, so one place has one mark. The overlayer asks a range for `getClientRects` to draw
  and to hit: the reader gives it the rectangles of the words alone (`#draw`).
- **Cleaning** (`clean.js`, `books.js`): each section goes through `cleanText` before it becomes a
  `blob:`. A new loader in foliate that makes one another way would pass it by: look for
  `createObjectURL` in every vendored file. The WebKit cases of a hostile book hold it, with a
  control that shows they can fail.
- **The place**: foliate drifts a little further on after every restyle and resize, so the reader
  keeps the place it was asked for and goes there again; only a movement of the reader's own
  replaces it. The WebKit cases hold this for every format.
