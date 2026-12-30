// A PDF, drawn by pdf.js: its viewer makes the pages as they come into view, with a layer of
// their words over them. This file has the place, the turning, the zoom, the find and what the
// notes need of a page.

import { pdfjsLib, viewer as pdfjsViewer } from "./pdfjs.js";
import { readRange, UnreadableError } from "./bytes.js";
import { el } from "./dom.js";
import { clamp, lines, oneLine, short, texts } from "./geometry.js";
import { Surface } from "./surface.js";

const ASSETS = new URL("./pdfjs/", import.meta.url).href;
const RANGE = 256 * 1024;
/** Above the page where a place says it begins, and beside a page. */
const ABOVE = 14;
const BESIDE = 20;
/** Unless the reader says so a page is not wider than this, nor a small one larger than about
 * the paper it stands for. */
const COMFORTABLE = 860;
const LARGEST = 160;
/** A page that would be gone again within this many milliseconds is not drawn: drawing ten pages
 * a second that nobody can read makes a flick through a book jerk. They come as it slows down. */
const FLIES_BY = 350;
/** So long without a scroll and the flick is over. */
const LANDED = 90;
/** At 100 % a point of the paper is a pixel of the window, as in the app's page view; pdf.js
 * counts 96 to the inch. */
const PER_PERCENT = 72 / 96 / 100;
export const STEPS = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400];

const CALM = { getLanguage: () => "en-us", getDirection: () => "ltr", get: async (_, __, fallback) => fallback ?? "", translate: async () => {}, translateOnce: async () => {}, pause() {}, resume() {}, destroy: async () => {} };

/** The canvases of a page. The one that is shown is the graphics chip's: from main memory, where
 * pdf.js keeps it, WebKit copies the whole of it (15 MB) for each strip of the window it draws
 * anew, and a book stands still while it is scrolled. What a page is put together from stays in
 * main memory, because pdf.js reads it back: a cover with twenty see-through layers is read
 * twenty times, and each time the chip would be waited for. */
class Canvases {
  #document;
  constructor({ ownerDocument = document }) {
    this.#document = ownerDocument;
  }
  create(width, height) {
    if (!(width > 0 && height > 0)) throw new Error("a canvas without a size");
    const canvas = this.#document.createElement("canvas");
    this.reset({ canvas }, width, height);
    return { canvas, context: canvas.getContext("2d", { willReadFrequently: true }) };
  }
  reset({ canvas }, width, height) {
    canvas.width = width;
    canvas.height = height;
  }
  destroy(entry) {
    this.reset(entry, 0, 0);
    entry.canvas = entry.context = null;
  }
  getNoAlphaContext(canvas) {
    return canvas.getContext("2d", { alpha: false });
  }
}

export class PdfEngine {
  still = true;
  kind = "pdf";
  #container;
  #viewer;
  #expected = null; // the scroll position this file asked for: its scroll event is no reading
  #glide = null; // the end of the glide that is under way, at its target or where it is now
  #kept = { page: 0, y: 0 };
  #lastTop = 0;
  #flick = { top: 0, at: 0, speed: 0, turned: 0, on: false, lands: 0 };
  #finding = null;
  /** `{current,total}` of the find, as far as it has counted. */
  #counted = {};
  constructor(reader) {
    this.reader = reader;
  }

  async open(stage, { url, size, place }) {
    pdfjsLib.GlobalWorkerOptions.workerSrc = `${ASSETS}pdf.worker.min.mjs`;
    // Pages are drawn on a thread of their own, or one with many see-through layers (the cover
    // of a printed book) holds the scrolling for seconds. Where WebKit has no canvas for a
    // thread (before Safari 16.4) pdf.js draws here.
    pdfjsLib.GlobalWorkerOptions.rendererSrc = `${ASSETS}pdf.renderer.min.mjs`;
    const first = await readRange(url, 0, Math.min(size, RANGE));
    const range = new pdfjsLib.PDFDataRangeTransport(size, first);
    let failed;
    const broken = new Promise((_, reject) => (failed = reject));
    broken.catch(() => {});
    range.requestDataRange = (from, to) =>
      readRange(url, from, to).then(
        (bytes) => range.onDataRange(from, bytes),
        (error) => failed(error)
      );
    const task = pdfjsLib.getDocument({
      range,
      rangeChunkSize: RANGE,
      disableAutoFetch: true,
      disableStream: true,
      cMapUrl: `${ASSETS}cmaps/`,
      cMapPacked: true,
      standardFontDataUrl: `${ASSETS}standard_fonts/`,
      wasmUrl: `${ASSETS}wasm/`,
      iccUrl: `${ASSETS}iccs/`,
      enableXfa: false,
      useSystemFonts: true,
      CanvasFactory: Canvases,
    });
    task.onPassword = () => failed(Object.assign(new Error("This PDF is protected with a password."), { code: "password" }));
    this.document = await Promise.race([task.promise, broken]);
    this.pages = this.document.numPages;

    const { EventBus, PDFLinkService, PDFFindController, PDFViewer } = pdfjsViewer;
    const viewer = el("div", { class: "pdfViewer" });
    const container = (this.#container = el("div", { id: "pages", tabindex: "-1" }, viewer));
    stage.append(container);
    const bus = (this.bus = new EventBus());
    const links = (this.links = new PDFLinkService({ eventBus: bus, externalLinkTarget: 2 }));
    this.finder = new PDFFindController({ linkService: links, eventBus: bus, updateMatchesCountOnProgress: true });
    const pdf = (this.#viewer = new PDFViewer({
      container,
      viewer,
      eventBus: bus,
      linkService: links,
      findController: this.finder,
      textLayerMode: 1,
      // What is written in the file is shown; its forms are not filled in.
      annotationMode: pdfjsLib.AnnotationMode.ENABLE,
      annotationEditorMode: pdfjsLib.AnnotationEditorType.DISABLE,
      removePageBorders: true,
      enableAutoLinking: false,
      enableSelectionRendering: false,
      supportsPinchToZoom: false,
      l10n: CALM,
    }));
    const draw = pdf.forceRendering.bind(pdf);
    pdf.forceRendering = (visible) => this.#flick.on || draw(visible);
    links.setViewer(pdf);
    const goTo = links.goToDestination.bind(links);
    links.goToDestination = (destination) => this.reader.jump(() => goTo(destination));
    const named = links.executeNamedAction.bind(links);
    links.executeNamedAction = (action) => (/^(Next|Prev|First|Last)Page$/.test(action) ? this.reader.jump(() => named(action)) : undefined);

    const ready = new Promise((resolve) => bus.on("pagesinit", resolve, { once: true }));
    bus.on("pagerender", ({ pageNumber }) => this.#surface(pageNumber - 1));
    bus.on("pagerendered", ({ pageNumber }) => this.#surface(pageNumber - 1));
    bus.on("annotationlayerrendered", ({ pageNumber }) => this.#outlines(pageNumber - 1));
    pdf.setDocument(this.document);
    links.setDocument(this.document, null);
    await ready;
    container.addEventListener("scroll", () => this.#scrolled(), { passive: true });
    this.#wheels();
    container.addEventListener("pointerup", () => setTimeout(() => this.reader.selectionEnded(), 0));
    container.addEventListener("click", (event) => this.#clicked(event));
    new ResizeObserver(() => this.#resized()).observe(container);
    // A page is laid out at the first page's size until it was read; what is under it moves then.
    new ResizeObserver(() => this.#stay()).observe(viewer);
    this.#scale();
    await this.go(place ?? { page: 0, y: 0, fraction: 0 });
    this.outline = await this.#contents();
  }
  close() {
    clearTimeout(this.#flick.lands);
    this.#viewer?.setDocument(null);
    this.#container?.remove();
    this.document?.loadingTask.destroy();
  }

  // ----- pages and their notes

  #page(index) {
    return this.#viewer.getPageView(index);
  }
  #surface(index) {
    const { desk } = this.reader;
    if (desk.surfaces.has(index)) return;
    const { div } = this.#page(index);
    desk.add(new Surface(index, div, desk));
  }
  /** Cuts the links of a page to their lines by an outline. pdf.js does it with a mask of SVG
   * each, for which WebKit draws a picture whenever anything near it moves: on the contents of a
   * book, forty links a page, nothing was drawn any more for as long as it was scrolled. */
  #outlines(index) {
    for (const link of this.#page(index).div.querySelectorAll(".annotationLayer section:has(> .quadrilateralsContainer)")) {
      const corners = Array.from(link.querySelectorAll("clipPath > rect"), (rect) => {
        const [x, y, width, height] = ["x", "y", "width", "height"].map((name) => 100 * Number(rect.getAttribute(name)));
        return [[x, y], [x + width, y], [x + width, y + height], [x, y + height], [x, y]];
      });
      // One line through every rectangle and back again: the ways between them enclose nothing.
      const way = [...corners, ...corners.slice(0, -1).reverse().map(([first]) => [first])].flat();
      link.style.clipPath = way.length ? `polygon(${way.map(([x, y]) => `${short(x)}% ${short(y)}%`).join(", ")})` : "none";
    }
  }
  /** The place of something at `y` on a page. */
  placeOn(page, y) {
    return { page, y: short(clamp(y)), fraction: short(clamp((page + clamp(y)) / this.pages)) };
  }
  /** The page the reader looks at: the one a little under the upper edge. */
  #looksAt() {
    const box = this.#container.getBoundingClientRect();
    let { page } = this.#kept;
    while (page < this.pages - 1 && this.#page(page + 1).div.getBoundingClientRect().top < box.top + box.height * 0.4) page++;
    return page;
  }
  /** Whether a place is on the page the reader looks at. */
  shows(place) {
    return place.page === this.#looksAt();
  }
  /** What a bookmark keeps: the place, and words to know it by. */
  here() {
    const page = this.#looksAt();
    const place = page === this.#kept.page ? this.place() : this.placeOn(page, 0);
    return { place, quote: this.contents()[this.chapter()]?.label ?? "" };
  }
  whereIs(note) {
    return note.place.page === undefined ? "" : `Page ${note.place.page + 1}`;
  }
  #under(x, y) {
    const page = document.elementsFromPoint(x, y).find((element) => element.classList?.contains("page"));
    return page ? this.reader.desk.surfaces.get(Number(page.dataset.pageNumber) - 1) : null;
  }
  #clicked(event) {
    if (event.target.closest?.("a, .iw-text")) return;
    const surface = this.#under(event.clientX, event.clientY);
    if (surface) this.reader.clickedPage(surface, event);
  }

  // ----- the place

  #top() {
    const container = this.#container;
    const line = container.getBoundingClientRect().top + ABOVE;
    let [a, b] = [0, this.pages - 1];
    while (a < b) {
      const middle = (a + b + 1) >> 1;
      if (this.#page(middle).div.getBoundingClientRect().top <= line + 1) a = middle;
      else b = middle - 1;
    }
    const box = this.#page(a).div.getBoundingClientRect();
    const y = (line - box.top) / box.height;
    // Between two pages the next one begins.
    if (y >= 0.995 && a < this.pages - 1) return { page: a + 1, y: 0 };
    return { page: a, y: y * box.height < 2 ? 0 : clamp(y) };
  }
  #end() {
    return Math.max(0, this.#container.scrollHeight - this.#container.clientHeight);
  }
  place() {
    const { page, y } = this.#kept;
    const end = this.#end();
    const fraction = end < 2 || this.#container.scrollTop >= end - 2 ? 1 : (page + y) / this.pages;
    return { page, y: short(y), fraction: short(clamp(fraction)) };
  }
  label() {
    return `Page ${this.#looksAt() + 1} of ${this.pages}`;
  }
  #scrollTo(top) {
    const container = this.#container;
    container.scrollTop = clamp(top, 0, this.#end());
    this.#expected = this.#lastTop = container.scrollTop;
  }
  /** Shows the kept place again: after a resize, a zoom, a page whose size came later. */
  #stay() {
    if (this.#glide) return;
    const { page, y } = this.#kept;
    const container = this.#container;
    const box = this.#page(page)?.div.getBoundingClientRect();
    if (!box?.height) return;
    const top = box.top - container.getBoundingClientRect().top + container.scrollTop + y * box.height - ABOVE;
    if (Math.abs(clamp(top, 0, this.#end()) - container.scrollTop) > 0.6) this.#scrollTo(top);
    else this.#expected = this.#lastTop = container.scrollTop;
  }
  #scrolled() {
    const top = this.#container.scrollTop;
    if (this.#expected !== null && Math.abs(top - this.#expected) < 1.5) return;
    this.#expected = null;
    if (this.#glide) return;
    this.#flies(top);
    this.#kept = this.#top();
    const moved = Math.abs(top - this.#lastTop) / this.#container.clientHeight;
    this.#lastTop = top;
    if (this.#finding) return;
    this.reader.moved("reading", moved);
  }
  /** Whether the pages fly past, by how fast the book was scrolled to `top`. */
  #flies(top) {
    const flick = this.#flick;
    const now = performance.now();
    const since = now - flick.at;
    // The first movement after a rest says nothing of a speed.
    const speed = since < LANDED ? Math.abs(top - flick.top) / Math.max(since, 1) : 0;
    flick.speed = since < LANDED ? (flick.speed + speed) / 2 : 0;
    flick.top = top;
    flick.at = now;
    const way = this.#container.clientHeight + this.#page(this.#kept.page).div.clientHeight;
    const flew = flick.on;
    // Once it flies it lands at half that speed, or it would begin to draw and stop again.
    flick.on = way < flick.speed * FLIES_BY * (flew ? 2 : 1);
    clearTimeout(flick.lands);
    if (flick.on) flick.lands = setTimeout(() => this.#lands(), LANDED);
    else if (flew) this.#lands();
  }
  #lands() {
    this.#flick.on = false;
    this.#viewer.update();
  }
  async go(place) {
    this.#glide?.(false);
    let { page, y = 0 } = place;
    if (page === undefined) {
      const at = clamp(place.fraction ?? 0) * this.pages;
      page = Math.min(this.pages - 1, Math.floor(at));
      y = at - page;
    }
    page = clamp(page, 0, this.pages - 1);
    this.#kept = { page, y: clamp(y) };
    this.#stay();
    // Its own size comes with the page; the place is taken again then.
    await this.#viewer.pdfDocument.getPage(page + 1).catch(() => {});
    this.#stay();
    this.#viewer.update();
  }
  /** Runs what moves the view by itself (a link of the file) and keeps where it ended. */
  async follow(move) {
    this.#glide?.(false);
    await move();
    this.#expected = this.#container.scrollTop;
    this.#lastTop = this.#container.scrollTop;
    this.#kept = this.#top();
  }

  // ----- turning

  /** Ends a turn that is still moving, where it was going to. */
  async settle() {
    this.#glide?.(true);
  }
  /** Moves to `top` in a short glide, which a reader's eye can follow. */
  #glideTo(top) {
    this.#glide?.(true);
    // Turned again before the last page had time to be seen (a key that is held): it flies.
    const flick = this.#flick;
    const now = performance.now();
    flick.on = now - flick.turned < FLIES_BY / 2;
    flick.turned = now;
    clearTimeout(flick.lands);
    if (flick.on) flick.lands = setTimeout(() => this.#lands(), FLIES_BY / 2);
    const container = this.#container;
    const from = container.scrollTop;
    const to = clamp(top, 0, this.#end());
    const moved = Math.abs(to - from) / container.clientHeight;
    if (moved < 0.002) return Promise.resolve();
    return new Promise((resolve) => {
      let frame = 0;
      let late = 0;
      const done = (whole) => {
        cancelAnimationFrame(frame);
        clearTimeout(late);
        this.#glide = null;
        this.#scrollTo(whole ? to : container.scrollTop);
        this.#kept = this.#top();
        this.reader.moved("reading", moved);
        resolve();
      };
      if (document.hidden || matchMedia("(prefers-reduced-motion: reduce)").matches) return done(true);
      this.#glide = done;
      // Where nothing is drawn (a window behind others) no frame comes.
      late = setTimeout(() => done(true), 400);
      const start = performance.now();
      const step = (now) => {
        const t = clamp((now - start) / 170);
        if (t >= 1) return done(true);
        container.scrollTop = from + (to - from) * (1 - (1 - t) ** 3);
        this.#expected = container.scrollTop;
        frame = requestAnimationFrame(step);
      };
      frame = requestAnimationFrame(step);
    });
  }
  /** One page on or back: the next page where a whole one fits, else what the window holds
   * less two lines, and never past the beginning of the next page without showing it. */
  async turn(by) {
    const container = this.#container;
    // A second press while the page still moves goes on from where that ends.
    this.#glide?.(true);
    const view = container.clientHeight;
    const { page, y } = this.#top();
    const box = this.#page(page).div.getBoundingClientRect();
    if (box.height + ABOVE <= view + 4) {
      const next = by > 0 ? page + 1 : y > 0.02 ? page : page - 1;
      const to = this.#page(clamp(next, 0, this.pages - 1)).div.getBoundingClientRect();
      if (next > this.pages - 1) return this.#glideTo(this.#end());
      return this.#glideTo(container.scrollTop + to.top - container.getBoundingClientRect().top - ABOVE);
    }
    return this.#glideTo(container.scrollTop + by * (view - 56));
  }
  side(right) {
    return this.turn(right ? 1 : -1);
  }
  /** `lines` lines down (or up). */
  scroll(count) {
    this.#glide?.(true);
    return this.#glideTo(this.#container.scrollTop + count * 56);
  }
  ends(last) {
    return this.go(last ? { page: this.pages - 1, y: 1 } : { page: 0, y: 0 });
  }

  // ----- the zoom

  #unit() {
    const { viewport } = this.#page(this.#kept.page);
    const scale = this.#viewer.currentScale || 1;
    return { width: viewport.width / scale, height: viewport.height / scale };
  }
  #wanted() {
    const { zoom } = this.reader.settings;
    const { width, height } = this.#unit();
    const across = this.#container.clientWidth - 2 * BESIDE;
    if (typeof zoom === "number") return zoom * PER_PERCENT;
    if (zoom === "width") return across / width;
    if (zoom === "page") return Math.min(across / width, (this.#container.clientHeight - ABOVE - 6) / height);
    return Math.min(Math.min(across, COMFORTABLE) / width, LARGEST * PER_PERCENT);
  }
  #scale() {
    const scale = clamp(this.#wanted(), 0.1, 8);
    const container = this.#container;
    if (Math.abs(scale - this.#viewer.currentScale) > 0.0005) {
      // What is in the middle across stays there.
      const middle = (container.scrollLeft + container.clientWidth / 2) / container.scrollWidth;
      this.#viewer.currentScale = scale;
      container.scrollLeft = middle * container.scrollWidth - container.clientWidth / 2;
    }
    this.#stay();
  }
  #resized() {
    if (!this.#container.clientWidth) return;
    this.reader.desk.finishGesture();
    this.#scale();
    this.#viewer.update();
  }
  get percent() {
    return Math.round(this.#viewer.currentScale / PER_PERCENT);
  }
  zoomBy(steps) {
    const now = this.percent;
    const next = steps > 0 ? STEPS.find((step) => step > now + 1) ?? STEPS[STEPS.length - 1] : STEPS.findLast((step) => step < now - 1) ?? STEPS[0];
    return next;
  }
  restyle() {
    this.#scale();
  }
  /** Listens to the wheel. A listener that may hold a scroll back makes every movement of the
   * fingers wait until the page has a moment for it. So there is one only while something is to
   * be held back: with ctrl down, which makes a pinch of it, and while a stroke is drawn. */
  #wheels() {
    const container = this.#container;
    const wheel = (event) => this.#wheel(event);
    const holds = { ctrl: false, stroke: false };
    container.addEventListener("wheel", (event) => {
      this.#glide?.(false);
      if (event.ctrlKey === holds.ctrl) return;
      // Ctrl went down or up while the keyboard was elsewhere in the window: nobody said so.
      this.holdWheel("ctrl", event.ctrlKey);
      if (event.ctrlKey) wheel(event);
    }, { passive: true });
    this.holdWheel = (why, on) => {
      holds[why] = on;
      if (holds.ctrl || holds.stroke) container.addEventListener("wheel", wheel, { passive: false });
      else container.removeEventListener("wheel", wheel);
    };
    window.addEventListener("keydown", (event) => event.key === "Control" && this.holdWheel("ctrl", true));
    window.addEventListener("keyup", (event) => event.key === "Control" && this.holdWheel("ctrl", false));
    window.addEventListener("blur", () => this.holdWheel("ctrl", false));
  }
  #wheel(event) {
    // A pinch on a trackpad comes as a wheel with ctrl, or as WebKit's gesture events.
    if (event.ctrlKey) {
      event.preventDefault();
      this.reader.setZoom(clamp(this.percent * Math.exp(-event.deltaY / 160), 50, 400));
    } else if (this.reader.desk.gesturing) event.preventDefault();
  }

  // ----- words

  /** The words of `range` as rectangles by page. */
  #marked(range) {
    const by = new Map();
    texts(range, (part) => {
      const layer = part.startContainer.parentElement?.closest(".textLayer");
      if (!layer) return;
      const page = Number(layer.closest(".page").dataset.pageNumber) - 1;
      if (!by.has(page)) by.set(page, []);
      by.get(page).push(...part.getClientRects());
    });
    return by;
  }
  #words(byPage, quote, clear) {
    const boxes = [];
    let last = null;
    for (const [page, rects] of Array.from(byPage).sort(([a], [b]) => a - b)) {
      const on = lines(rects);
      last = on[on.length - 1] ?? last;
      boxes.push(...(this.reader.desk.surfaces.get(page)?.boxes(on) ?? []));
    }
    if (!boxes.length) return null;
    const [{ page, y }] = boxes;
    const place = this.placeOn(page, y);
    return { quote, rect: last, place, sort: place.fraction, data: { boxes: boxes.slice(0, 2000) }, clear };
  }
  /** The selected words, as a note needs them; null when nothing is selected. */
  selection() {
    const selection = window.getSelection();
    if (!selection.rangeCount || selection.isCollapsed) return null;
    const range = selection.getRangeAt(0);
    if (!this.#container.contains(range.commonAncestorContainer)) return null;
    const quote = oneLine(selection.toString());
    return quote ? this.#words(this.#marked(range), quote, () => window.getSelection().removeAllRanges()) : null;
  }
  /** Whether words are selected. */
  get selected() {
    return !window.getSelection().isCollapsed && this.#container.contains(window.getSelection().anchorNode);
  }
  /** The words the find stands on. */
  found() {
    const spans = Array.from(this.#container.querySelectorAll(".textLayer .highlight.selected"));
    if (!spans.length) return null;
    const by = new Map();
    for (const span of spans) {
      const page = Number(span.closest(".page").dataset.pageNumber) - 1;
      if (!by.has(page)) by.set(page, []);
      by.get(page).push(...span.getClientRects());
    }
    return this.#words(by, oneLine(spans.map((span) => span.textContent).join(" ")), () => {});
  }
  async find({ query, next, matchCase }) {
    if (!query) {
      this.bus.dispatch("findbarclose", { source: this });
      this.query = null;
      return { found: false, current: 0, total: 0 };
    }
    const same = this.query?.query === query && this.query.matchCase === matchCase;
    this.query = { query, matchCase };
    const { FindState } = pdfjsViewer;
    const answer = new Promise((resolve) => {
      let state = null;
      const counted = ({ matchesCount }) => this.reader.foundSoFar((this.#counted = matchesCount));
      const control = (event) => {
        if (event.state === FindState.PENDING) return;
        state = event.state;
        this.bus.off("updatefindcontrolstate", control);
        counted(event);
        // The count goes on in the background; the reader is told as it grows.
        this.bus.off("updatefindmatchescount", this.counting);
        this.bus.on("updatefindmatchescount", (this.counting = counted));
        resolve({ found: state !== FindState.NOT_FOUND, ...event.matchesCount });
      };
      this.bus.on("updatefindcontrolstate", control);
    });
    this.#finding = true;
    try {
      const search = () =>
        this.bus.dispatch("find", {
          source: this,
          type: same ? "again" : "",
          query,
          caseSensitive: Boolean(matchCase),
          entireWord: false,
          highlightAll: true,
          findPrevious: next < 0,
          matchDiacritics: false,
        });
      search();
      const found = await answer;
      if (found.found) await this.#settled();
      const { current = 0, total = 0 } = found.found ? this.#counted : {};
      return { found: found.found, current, total };
    } finally {
      this.#finding = null;
    }
  }
  /** Until pdf.js has brought the match into view (its page may have to be drawn first). */
  async #settled() {
    let still = 0;
    let top = -1;
    for (let i = 0; i < 60 && still < 3; i++) {
      await new Promise((resolve) => setTimeout(resolve, 25));
      const there = this.#container.querySelector(".textLayer .highlight.selected");
      still = there && this.#container.scrollTop === top ? still + 1 : 0;
      top = this.#container.scrollTop;
    }
    this.#expected = this.#lastTop = this.#container.scrollTop;
    this.#kept = this.#top();
  }

  // ----- the contents

  async #contents() {
    const outline = await this.document.getOutline().catch(() => null);
    const out = [];
    const walk = async (items, depth) => {
      for (const item of items ?? []) {
        if (out.length >= 5000) return;
        const page = await this.#pageOf(item.dest);
        out.push({ label: item.title.replace(/\s+/g, " ").trim() || "Untitled", depth, page, go: () => (item.dest ? this.links.goToDestination(item.dest) : null) });
        await walk(item.items, depth + 1);
      }
    };
    await walk(outline, 0);
    return out;
  }
  async #pageOf(destination) {
    try {
      const explicit = typeof destination === "string" ? await this.document.getDestination(destination) : destination;
      const target = explicit?.[0];
      if (Number.isInteger(target)) return target;
      return target ? await this.document.getPageIndex(target) : null;
    } catch {
      return null;
    }
  }
  contents() {
    return this.outline ?? [];
  }
  /** The entry of the contents the reader is in. */
  chapter() {
    return this.contents().findLastIndex((item) => item.page !== null && item.page <= this.#kept.page);
  }
  /** Where a new note goes that was asked for without a pointer: the middle of the view. */
  middle() {
    const box = this.#container.getBoundingClientRect();
    const [x, y] = [box.left + box.width / 2, box.top + box.height * 0.4];
    const surface = this.#under(x, y) ?? this.reader.desk.surfaces.get(this.#kept.page);
    return surface ? { surface, at: surface.at({ clientX: x, clientY: y }) } : null;
  }
  async showNote(note) {
    const box = note.data?.box ?? note.data?.boxes?.[0];
    const { page, y = 0 } = note.place;
    await this.go({ page, y: 0 });
    // The note stands in the upper third, with what is around it.
    const height = this.#page(page).div.getBoundingClientRect().height;
    this.#kept = { page, y: clamp((box?.y ?? y) - (this.#container.clientHeight * 0.25) / height) };
    this.#stay();
    await new Promise((resolve) => setTimeout(resolve, 0));
    this.#surface(page);
  }
  /** The rectangle of a note in the window, for what opens beside it. */
  rectOf(note) {
    return this.reader.desk.surfaces.get(note.data.boxes?.[0]?.page ?? note.place.page)?.element(note.uid)?.getBoundingClientRect() ?? null;
  }
  focus() {
    this.#container.focus({ preventScroll: true });
  }
}
