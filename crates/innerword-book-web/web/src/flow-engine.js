// Every book that is no PDF, shown by foliate-js: a flowing one in pages or as one long column,
// a fixed one (a comic, an EPUB with a layout of its own) page by page. A flowing book's place is
// a CFI, which stays with its words whatever their size; a fixed one's is a page.

import "../vendor/foliate-js/view.js";
import * as CFI from "../vendor/foliate-js/epubcfi.js";
import { BookFile } from "./bytes.js";
import { keepNear, makeBook } from "./books.js";
import { INK, MARKER, NIGHT_INK, NIGHT_MARKER } from "./colors.js";
import { el, svg } from "./dom.js";
import { clamp, lines, oneLine, short, textRects } from "./geometry.js";
import { Surface } from "./surface.js";
import surfaceStyle from "./surface.css?text";

const SERIF = 'Charter, "Iowan Old Style", Georgia, serif';
const SYSTEM = "-apple-system, system-ui, sans-serif";
const MONO = '"SF Mono", Menlo, monospace';
export const SIZES = [70, 80, 90, 100, 110, 120, 135, 150, 170, 200, 240];
/** 100 % of the text size, in pixels: the size the app writes in. */
const BASE = 17;
/** Above and below the text; the pill of tools stands in it and never on a line. */
const MARGIN = 64;
const LONGEST_CFI = 4096;

const text = (x) => String(Math.round(x * 100) / 100);

export class FlowEngine {
  #place = null; // what was asked for or read last; a new size of the text goes back to it
  #busy = Promise.resolve();
  #waiting = 0;
  #turning = false;
  #going = 0;
  #docs = new Map(); // index of a section -> its document
  #stage;
  #file;
  #spread; // what the book says about showing two pages side by side
  #found = null;
  #search = 0;
  constructor(reader, kind) {
    this.reader = reader;
    this.kind = kind;
  }

  async open(stage, { url, size, name, place }) {
    this.#stage = stage;
    this.#file = BookFile.of(url, size, "", name);
    this.book = await makeBook(this.#file, this.kind);
    this.still = this.book.rendition?.layout === "pre-paginated";
    this.pages = this.book.sections.length;
    this.rtl = this.book.dir === "rtl";
    this.#spread = this.book.rendition?.spread;
    await this.#show(place);
    if (!this.#docs.size) throw new Error("the first pages of this book cannot be shown");
    new ResizeObserver(() => this.#resized()).observe(stage);
  }
  #spreadNow({ columns }) {
    return columns === 2 ? this.#spread : "none";
  }
  async #show(place) {
    const { settings } = this.reader;
    if (this.still) this.book.rendition = { ...this.book.rendition, spread: this.#spreadNow(settings) };
    this.view?.close();
    this.view?.remove();
    this.#docs.clear();
    const view = (this.view = document.createElement("foliate-view"));
    view.addEventListener("load", ({ detail }) => this.#loaded(detail));
    view.addEventListener("create-overlay", ({ detail }) => this.#marksOf(detail.index));
    view.addEventListener("draw-annotation", ({ detail }) => this.#draw(detail));
    view.addEventListener("show-annotation", ({ detail }) => this.#clickedMark(detail));
    view.addEventListener("link", (event) => {
      event.preventDefault();
      this.reader.jump(() => this.#goTo(event.detail.href));
    });
    view.addEventListener("external-link", (event) => {
      // foliate would open a window, which WebKit refuses a click in a sandboxed frame. A link
      // of the page itself goes to the app, which opens it when it is the one that was pressed.
      event.preventDefault();
      const { href_: address } = event.detail;
      if (/^\s*(https?|mailto):/i.test(address)) el("a", { href: address.trim(), target: "_blank", rel: "noopener" }).click();
    });
    this.#stage.append(view);
    await view.open(this.book);
    view.renderer.addEventListener("relocate", ({ detail }) => this.#relocated(detail));
    view.addEventListener("wheel", (event) => this.#wheel(event), { passive: false });
    this.#layout();
    this.restyle(false);
    await this.#shows(place ?? { fraction: 0 });
  }
  close() {
    try {
      this.view?.close();
    } catch {
      // A view that never showed a section has nothing to close.
    }
    this.view?.remove();
    this.book?.sections.forEach((section) => section.unload?.());
  }

  // ----- how it looks

  #layout() {
    const { settings } = this.reader;
    const { renderer } = this.view;
    const { width } = this.#stage.getBoundingClientRect();
    if (this.still) {
      const zoom = settings.zoom === "width" ? "fit-width" : typeof settings.zoom === "number" ? String(settings.zoom / 100) : "fit-page";
      if (renderer.getAttribute("zoom") !== zoom) renderer.setAttribute("zoom", zoom);
      return;
    }
    const set = (name, value) => renderer.getAttribute(name) !== value && renderer.setAttribute(name, value);
    const measure = Math.round(640 * Math.sqrt(settings.size / 100));
    set("margin", `${MARGIN}px`);
    set("gap", "7%");
    // Two columns only where each is wide enough to read in.
    set("max-column-count", settings.columns === 2 && width > measure * 1.5 ? "2" : "1");
    set("max-inline-size", `${measure}px`);
    set("max-block-size", "1600px");
    set("flow", settings.flow === "scroll" ? "scrolled" : "paginated");
  }
  #styles() {
    const { settings, theme } = this.reader;
    const night = theme === "night";
    const [ink, accent, chosen] = night ? ["#ebe5db", "#db7d62", "rgb(219 125 98 / .38)"] : ["#1f1c18", "#b0503a", "rgb(176 80 58 / .24)"];
    const family = { charter: SERIF, system: SYSTEM }[settings.font];
    const before = `
      html { font-family: ${SERIF}; line-height: 1.55; color: ${ink}; }
      pre, code, kbd, samp { font-family: ${MONO}; font-size: 0.88em; }
      pre { white-space: pre-wrap; }`;
    const after = `
      html { font-size: ${text((BASE * settings.size) / 100)}px !important; color-scheme: ${night ? "dark" : "light"}; -webkit-text-size-adjust: none; }
      html, body { background: none !important; }
      ${family ? `body, body :not(pre, code, kbd, samp, pre *, code *, svg *, math *) { font-family: ${family} !important; }` : ""}
      ${settings.line ? `body, p, li, dd, dt, blockquote, div { line-height: ${settings.line} !important; }` : ""}
      ${night ? `html, body, body :not(a, a *, svg *) { color: ${ink} !important; } body :not(img, svg, svg *, picture, video) { background-color: transparent !important; border-color: rgb(235 229 219 / .3) !important; }` : ""}
      a:any-link { color: ${accent} !important; }
      ::selection { background: ${chosen}; }`;
    return [before, after];
  }
  /** Shows the settings and the theme as they are now, at the same words. */
  async restyle(again = true) {
    const { renderer } = this.view;
    this.view.classList.toggle("dim", this.still && this.reader.dims);
    if (!this.still) renderer.setStyles(this.#styles());
    if (!again) return;
    if (this.still && this.book.rendition.spread !== this.#spreadNow(this.reader.settings)) return this.#inTurn(() => this.#show(this.#place));
    this.#layout();
    for (const index of this.#docs.keys()) this.#marksOf(index);
    // Another size or theme lays the text out again, and foliate stops a little further on.
    await this.#stay();
  }
  /** Shows the reader's place again, after a turn that is under way. */
  #stay() {
    return this.#inTurn(() => this.#shows(this.#place));
  }
  #width = 0;
  #resized() {
    const { width } = this.#stage.getBoundingClientRect();
    if (!width || width === this.#width) return;
    this.#width = width;
    this.reader.desk.finishGesture();
    if (this.still) return;
    this.#layout();
    clearTimeout(this.settling);
    this.settling = setTimeout(() => this.#stay(), 60);
  }
  /** Sizes a book gives in pixels and points follow the reader's size too: they become shares of
   * the root's, in the sheets of the section and in its own attributes. */
  #relative(doc) {
    const units = { px: 1 / 16, pt: 1 / 12, pc: 1, cm: 96 / 2.54 / 16, mm: 96 / 25.4 / 16, in: 6 };
    const change = (style) => {
      const match = /^([\d.]+)(px|pt|pc|cm|mm|in)$/.exec(style?.fontSize ?? "");
      if (match) style.setProperty("font-size", `${text(match[1] * units[match[2]])}rem`, style.getPropertyPriority("font-size"));
      const line = /^([\d.]+)(px|pt|pc|cm|mm|in)$/.exec(style?.lineHeight ?? "");
      if (line) style.setProperty("line-height", `${text(line[1] * units[line[2]])}rem`, style.getPropertyPriority("line-height"));
    };
    const rules = (list) => {
      for (const rule of list) {
        change(rule.style);
        if (rule.styleSheet) sheet(rule.styleSheet);
        else if (rule.cssRules) rules(rule.cssRules);
      }
    };
    const sheet = (sheet) => {
      try {
        rules(sheet.cssRules);
      } catch {
        // A sheet that did not load has no rules to read.
      }
    };
    Array.from(doc.styleSheets).forEach(sheet);
    doc.querySelectorAll("[style*=font-size], [style*=line-height]").forEach((element) => change(element.style));
  }

  /** Many books ask for a new page before the heading a chapter's file begins with, which would
   * be an empty one: the file begins on a new page anyway. */
  #beginAtOnce(doc) {
    const walker = doc.createTreeWalker(doc.body, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const node = walker.currentNode;
      if (node.nodeType === Node.TEXT_NODE) {
        if (/\S/.test(node.data)) return;
        continue;
      }
      if (/^(img|svg|video|audio|hr|table)$/i.test(node.localName)) return;
      for (const name of ["break-before", "-webkit-column-break-before"]) node.style?.setProperty(name, "auto", "important");
    }
  }

  // ----- a section came

  #loaded({ doc, index }) {
    if (!this.still) this.#docs.clear();
    this.#docs.set(index, doc);
    if (!this.still) {
      this.#relative(doc);
      this.#beginAtOnce(doc);
    }
    const { reader } = this;
    doc.addEventListener("wheel", (event) => this.#wheel(event), { passive: false });
    doc.addEventListener("keydown", (event) => reader.key(event));
    doc.addEventListener("pointermove", (event) => {
      const at = this.#outside(doc, { left: event.clientX, top: event.clientY, right: event.clientX, bottom: event.clientY });
      reader.pointer(at.left, at.top);
    });
    doc.addEventListener("pointerdown", (event) => reader.pressed(event));
    doc.addEventListener("pointerup", (event) => {
      const { clientX: x, clientY: y, target } = event;
      setTimeout(() => {
        // With Write a click beside marked words is a note about the word there.
        if (!this.still && reader.tool === "write" && !this.selected && !target.closest?.("a")) {
          const words = this.#wordAt(doc, index, x, y);
          if (words) reader.writeAbout(words);
        } else reader.selectionEnded();
      }, 0);
    });
    doc.addEventListener("selectionchange", () => reader.statusChanged());
    if (this.still) this.#pageCame(doc, index);
  }
  #pageCame(doc, index) {
    const page = doc.defaultView.frameElement.parentElement;
    const root = page.getRootNode();
    if (!root.querySelector("style[data-surface]")) {
      const style = document.createElement("style");
      style.dataset.surface = "";
      style.textContent = surfaceStyle;
      root.append(style);
    }
    page.style.position = "relative";
    page.style.isolation = "isolate";
    page.classList.add("page");
    const { desk } = this.reader;
    for (const [other, surface] of Array.from(desk.surfaces)) if (!surface.parent.isConnected || other === index) desk.remove(other);
    for (const other of Array.from(this.#docs.keys())) if (!this.#docs.get(other).defaultView) this.#docs.delete(other);
    const surface = new Surface(index, page, desk);
    desk.add(surface);
    doc.addEventListener("click", (event) => {
      if (event.target.closest?.("a")) return;
      const at = this.#outside(doc, { left: event.clientX, top: event.clientY, right: event.clientX, bottom: event.clientY });
      this.reader.clickedPage(surface, { clientX: at.left, clientY: at.top });
    });
  }
  /** A rectangle of a section's document in the window. */
  #outside(doc, { left, top, right, bottom }) {
    const frame = doc.defaultView.frameElement;
    const box = frame.getBoundingClientRect();
    const scale = frame.offsetWidth ? box.width / frame.offsetWidth : 1;
    return { left: box.left + left * scale, top: box.top + top * scale, right: box.left + right * scale, bottom: box.top + bottom * scale };
  }

  // ----- the place

  #relocated({ reason, index }) {
    if (!this.still) this.#marginals();
    if (this.still) {
      const before = this.#place?.page ?? index;
      this.#place = this.placeOn(index, 0);
      keepNear(this.book, index, index >= before);
    } else if (this.#going) return;
    else {
      const read = this.#turning || reason === "page" || reason === "snap" || reason === "scroll";
      // A size, a font that came late: the words stay the reader's place, the view follows.
      if (!read) return;
      this.#place = this.#here();
    }
    if (!this.#going) this.reader.moved("reading", this.#turning || this.still ? 1 : 0.35);
  }
  #here() {
    const { lastLocation, renderer } = this.view;
    const [{ index } = {}] = renderer.getContents();
    const fractions = this.view.getSectionFractions();
    const from = fractions[index] ?? 0;
    const inSection = renderer.scrolled ? renderer.start / Math.max(1, renderer.viewSize) : (renderer.page - 1) / Math.max(1, renderer.pages - 2);
    const last = renderer.scrolled ? index === this.pages - 1 && renderer.viewSize - renderer.end < 4 : renderer.atEnd;
    const fraction = last ? 1 : from + ((fractions[index + 1] ?? 1) - from) * clamp(inSection);
    const place = { fraction: short(clamp(fraction)) };
    try {
      const cfi = CFI.collapse(lastLocation.cfi);
      if (new TextEncoder().encode(cfi).length <= LONGEST_CFI) place.cfi = cfi;
    } catch {
      // A place without words (a picture alone) is kept by its share of the book.
    }
    return place;
  }
  place() {
    return this.#place ?? { fraction: 0 };
  }
  placeOn(page, y) {
    return { page, y: short(clamp(y)), fraction: this.pages > 1 ? short(clamp((page + clamp(y)) / (this.pages - 1 || 1))) : 1 };
  }
  label() {
    if (this.still) return `Page ${(this.#place?.page ?? 0) + 1} of ${this.pages}`;
    return this.view.lastLocation?.tocItem?.label?.replace(/\s+/g, " ").trim() ?? "";
  }
  /** Whether a place is on the page that is shown. */
  shows(place) {
    if (this.still) return place.page === (this.#place?.page ?? 0);
    const cfi = this.view.lastLocation?.cfi;
    if (!cfi || !place.cfi) return false;
    try {
      const here = CFI.collapse(place.cfi);
      return CFI.compare(here, CFI.collapse(cfi)) >= 0 && CFI.compare(here, CFI.collapse(cfi, true)) < 0;
    } catch {
      return false;
    }
  }
  /** What a bookmark keeps: the place, and the words it begins with. */
  here() {
    if (this.still) return { place: this.place(), quote: "" };
    const words = oneLine(this.view.lastLocation?.range?.toString() ?? "");
    const quote = words.length > 90 ? `${words.slice(0, 90).replace(/\s+\S*$/, "")}…` : words;
    return { place: this.#here(), quote };
  }
  whereIs(note) {
    if (note.place.page !== undefined) return `Page ${note.place.page + 1}`;
    try {
      const { index } = this.view.resolveCFI(note.place.cfi);
      return this.view.getProgressOf(index)?.tocItem?.label?.replace(/\s+/g, " ").trim() || `${Math.round(note.sort * 100)} %`;
    } catch {
      return `${Math.round(note.sort * 100)} %`;
    }
  }
  /** Goes somewhere without its being read, once what moves the view now is over. */
  #goTo(target) {
    return this.#inTurn(() => this.#moveTo(target));
  }
  go(place) {
    return this.#inTurn(() => this.#shows(place));
  }
  /** Only in a turn of its own (`#inTurn`), as `#shows` and `#show`. */
  async #moveTo(target) {
    this.#going++;
    try {
      if (typeof target === "object") await this.view.goToFraction(target.fraction);
      else await this.view.goTo(target);
      if (!this.still) this.#place = this.#here();
    } finally {
      this.#going--;
      this.#marginals();
    }
  }
  async #shows(place) {
    if (this.still) {
      const page = place.page ?? Math.round(clamp(place.fraction ?? 0) * (this.pages - 1));
      this.#going++;
      try {
        await this.view.goTo(clamp(page, 0, this.pages - 1));
        this.#place = this.placeOn(clamp(page, 0, this.pages - 1), 0);
      } finally {
        this.#going--;
      }
      return;
    }
    let known = false;
    if (place.cfi) {
      try {
        known = this.book.sections[this.view.resolveCFI(place.cfi).index] !== undefined;
      } catch {
        // Words that are not there any more: the share of the book is.
      }
    }
    if (known) {
      await this.#moveTo(place.cfi);
      // The view shows the page these words are on; the words stay the place.
      this.#place = { cfi: place.cfi, fraction: place.fraction ?? this.#place.fraction };
    } else if (!place.fraction) await this.#moveTo(this.#first());
    else await this.#moveTo({ fraction: clamp(place.fraction) });
  }
  #first() {
    return Math.max(0, this.book.sections.findIndex((section) => section.linear !== "no"));
  }
  async follow(move) {
    await move();
  }

  // ----- turning

  /** Resolves when every turn is over. */
  settle() {
    return this.#busy;
  }
  /** One after the other: **everything that moves the view**. foliate shows a chapter in a frame
   * and waits for it to load; a second movement meanwhile takes that frame away, and the first
   * one would wait for ever, with every turn behind it. One that fails (a page the book does not
   * have) keeps no later one from it. What runs in here moves by `#moveTo`, `#shows` or the
   * view itself, never by `go`, which would wait for itself. */
  #inTurn(run) {
    const done = this.#busy.then(run);
    this.#busy = done.catch(() => {});
    return done;
  }
  /** Turns wait for each other; a held key does not pile them up. */
  #next(run) {
    if (this.#waiting > 2) return this.#busy;
    this.#waiting++;
    return this.#inTurn(async () => {
      this.#turning = true;
      try {
        await run();
      } finally {
        this.#turning = false;
        this.#waiting--;
        this.#marginals();
      }
    });
  }
  #glide = { to: 0, until: 0 };
  turn(by) {
    const scroller = this.#scroller();
    if (scroller) {
      // A page that is larger than the window is read down before the next one comes; a second
      // press while the first still glides goes on from where that one ends.
      const now = performance.now();
      const from = now < this.#glide.until ? this.#glide.to : scroller.scrollTop;
      const room = by > 0 ? scroller.scrollHeight - scroller.clientHeight - from : from;
      if (room > 4) {
        const to = from + by * Math.min(room, scroller.clientHeight - 56);
        this.#glide = { to, until: now + 400 };
        scroller.scrollTo({ top: to, behavior: "smooth" });
        return Promise.resolve();
      }
      this.#glide.until = 0;
    }
    const { renderer } = this.view;
    const distance = this.reader.settings.flow === "scroll" && !this.still ? renderer.size - 72 : undefined;
    return this.#next(async () => {
      await (by > 0 ? this.view.next(distance) : this.view.prev(distance));
      if (scroller) scroller.scrollTop = by > 0 ? 0 : scroller.scrollHeight;
    });
  }
  side(right) {
    return this.turn(right !== this.rtl ? 1 : -1);
  }
  /** What scrolls: a still page that is larger than the window. One shown whole never does,
   * whatever the scroll bars of a mouse take of the window. */
  #scroller() {
    const { zoom } = this.reader.settings;
    return this.still && (zoom === "width" || typeof zoom === "number") && this.view.renderer.scrollHeight > this.view.renderer.clientHeight + 4 ? this.view.renderer : null;
  }
  scroll(count) {
    const scroller = this.#scroller();
    if (scroller) return scroller.scrollBy({ top: count * 56 });
    if (this.still || this.reader.settings.flow !== "scroll") return this.turn(Math.sign(count));
    return this.#next(() => (count > 0 ? this.view.next(56 * count) : this.view.prev(-56 * count)));
  }
  ends(last) {
    return this.go(this.still ? { page: last ? this.pages - 1 : 0 } : { fraction: last ? 1 : 0 });
  }
  #swipe = { sum: 0, last: 0, held: false, least: 0, turned: 0 };
  /** One swipe of the trackpad, or one notch of a wheel, is one page. What the fingers left
   * rolling after it is not another one; a new push in the middle of that is. */
  #wheel(event) {
    if (event.ctrlKey) {
      event.preventDefault();
      this.reader.pinched(-event.deltaY / 160);
      return;
    }
    const swipe = this.#swipe;
    const across = Math.abs(event.deltaX) > Math.abs(event.deltaY);
    const scrolls = !this.still && this.reader.settings.flow === "scroll";
    const scroller = this.#scroller();
    if (scrolls || scroller) {
      if (across) return;
      const { renderer } = this.view;
      const [before, after] = scroller
        ? [scroller.scrollTop, scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop]
        : [renderer.start, renderer.viewSize - renderer.end];
      if ((event.deltaY > 0 ? after : before) > 2) {
        swipe.sum = 0;
        swipe.last = event.timeStamp;
        swipe.held = true; // what rolls on past the end of the chapter does not turn it
        swipe.least = Math.abs(event.deltaY);
        return;
      }
    }
    event.preventDefault();
    if (this.reader.desk.gesturing) return;
    const by = across ? event.deltaX * (this.rtl ? -1 : 1) : event.deltaY;
    const size = Math.abs(by);
    const now = event.timeStamp;
    if (now - swipe.last > 160) Object.assign(swipe, { sum: 0, held: false });
    swipe.last = now;
    if (swipe.held) {
      const pushed = size > swipe.least * 1.7 + 8 && now - swipe.turned > 220;
      swipe.least = Math.min(swipe.least, size);
      if (!pushed) return;
      swipe.held = false;
      swipe.sum = 0;
    }
    if (Math.sign(by) !== Math.sign(swipe.sum)) swipe.sum = 0;
    swipe.sum += by;
    if (Math.abs(swipe.sum) < 28) return;
    Object.assign(swipe, { sum: 0, held: true, least: size, turned: now });
    this.reader.turned(by > 0 ? 1 : -1);
  }
  /** The chapter above the text and how far it is below it, small and pale. */
  #marginals() {
    const { heads, feet } = this.view.renderer;
    if (!heads?.length) return;
    const label = this.label();
    heads.forEach((head, i) => (head.textContent = i === 0 ? label : ""));
    feet.forEach((foot, i) => (foot.textContent = i === feet.length - 1 ? `${Math.round(this.place().fraction * 100)} %` : ""));
  }

  // ----- the size

  get percent() {
    if (!this.still) return this.reader.settings.size;
    const [index] = this.#docs.keys();
    const frame = this.#docs.get(index)?.defaultView?.frameElement;
    return frame?.offsetWidth ? Math.round((frame.getBoundingClientRect().width / frame.offsetWidth) * 100) : 100;
  }
  zoomBy(steps) {
    const list = this.still ? [25, 50, 67, 75, 100, 125, 150, 200, 300, 400] : SIZES;
    const now = this.percent;
    return steps > 0 ? list.find((step) => step > now + 1) ?? list[list.length - 1] : list.findLast((step) => step < now - 1) ?? list[0];
  }

  // ----- marks on the words

  #marksOf(index) {
    if (this.still) return;
    for (const note of this.reader.notes.of((note) => note.place.cfi && note.kind !== "bookmark")) if (this.#section(note) === index) this.#mark(note);
  }
  #section(note) {
    try {
      return this.view.resolveCFI(note.place.cfi).index;
    } catch {
      return -1;
    }
  }
  #mark(note) {
    this.view.addAnnotation({ value: note.place.cfi, note }).catch(() => {});
  }
  #drawn = new Map(); // uid -> its CFI, to take it away when the note is gone
  /** Notes changed: their marks follow. */
  changed(uids) {
    if (this.still) return;
    for (const uid of uids) {
      const note = this.reader.notes.get(uid);
      const old = this.#drawn.get(uid);
      if (old) this.view.deleteAnnotation({ value: old }).catch(() => {});
      this.#drawn.delete(uid);
      if (note && note.place.cfi && note.kind !== "bookmark") this.#mark(note);
    }
  }
  #draw({ draw, range, annotation: { note, value } }) {
    // foliate draws and hit-tests what the range says it covers: its words, not its paragraphs.
    range.getClientRects = () => textRects(range);
    this.#drawn.set(note.uid, value);
    const night = this.reader.theme === "night";
    const { color } = note.data;
    const [marker, ink] = night ? [NIGHT_MARKER[color], NIGHT_INK[color]] : [MARKER[color], INK[color]];
    draw((rects) => {
      const on = lines(Array.from(rects));
      const g = svg("g");
      if (note.kind === "highlight") {
        const words = svg("g", { fill: marker, style: night ? "opacity:.34" : "mix-blend-mode:multiply" });
        for (const { left, top, right, bottom } of on) words.append(svg("rect", { x: left - 1, y: top - 1, width: right - left + 2, height: bottom - top + 2, rx: 2 }));
        g.append(words);
      } else if (note.kind === "underline") {
        for (const { left, right, bottom } of on) g.append(svg("rect", { x: left, y: bottom - 1.5, width: right - left, height: 1.8, fill: ink }));
      }
      const last = on[on.length - 1];
      if (last && note.kind === "text") {
        // A note without marked words is a dot in the margin of their line.
        const block = range.startContainer.parentElement?.closest("p, li, dd, dt, blockquote, h1, h2, h3, h4, h5, h6, pre, div, td");
        const box = Array.from(block?.getClientRects() ?? []).find(({ left, right, top, bottom }) => left <= last.left + 1 && right >= last.right - 1 && top <= last.top + 4 && bottom >= last.bottom - 4);
        g.append(svg("circle", { cx: (box ?? last).left - 14, cy: (last.top + last.bottom) / 2, r: 4.5, fill: ink }));
      } else if (last && note.text) g.append(svg("circle", { cx: last.right + 4, cy: last.top, r: 4, fill: ink }));
      return g;
    });
  }
  #clickedMark({ value }) {
    const note = this.reader.notes.of((note) => note.place.cfi === value && note.kind !== "bookmark").pop();
    if (note) this.reader.clickedNote(note);
  }
  rectOf(note) {
    if (this.still) return this.reader.desk.surfaces.get(note.place.page)?.element(note.uid)?.getBoundingClientRect() ?? null;
    try {
      const { index, anchor } = this.view.resolveCFI(note.place.cfi);
      const doc = this.#docs.get(index);
      const rects = doc && lines(textRects(anchor(doc)));
      return rects?.length ? this.#outside(doc, rects[rects.length - 1]) : null;
    } catch {
      return null;
    }
  }

  // ----- the selection

  /** Where a range is in the book, 0 to 1, for the order of the notes. */
  #sort(index, range) {
    const { body } = range.startContainer.ownerDocument;
    const before = range.startContainer.ownerDocument.createRange();
    before.setStart(body, 0);
    before.setEnd(range.startContainer, range.startOffset);
    const inSection = before.toString().length / Math.max(1, body.textContent.length);
    const fractions = this.view.getSectionFractions();
    const from = fractions[index] ?? index / this.pages;
    return short(clamp(from + ((fractions[index + 1] ?? 1) - from) * clamp(inSection)));
  }
  #words(doc, index, range, quote, clear) {
    const rects = lines(textRects(range));
    if (!rects.length) return null;
    const rect = this.#outside(doc, rects[rects.length - 1]);
    if (this.still) {
      const boxes = this.reader.desk.surfaces.get(index)?.boxes(rects.map((rect) => this.#outside(doc, rect))) ?? [];
      if (!boxes.length) return null;
      const place = this.placeOn(index, boxes[0].y);
      return { quote, rect, place, sort: place.fraction, data: { boxes: boxes.slice(0, 2000) }, clear };
    }
    const cfi = this.view.getCFI(index, range);
    if (new TextEncoder().encode(cfi).length > LONGEST_CFI) return null;
    const sort = this.#sort(index, range);
    return { quote, rect, place: { cfi, fraction: sort }, sort, data: {}, clear };
  }
  selection() {
    for (const [index, doc] of this.#docs) {
      const selection = doc.defaultView?.getSelection();
      if (!selection?.rangeCount || selection.isCollapsed) continue;
      const quote = oneLine(selection.toString());
      if (quote) return this.#words(doc, index, selection.getRangeAt(0), quote, () => doc.defaultView?.getSelection().removeAllRanges());
    }
    return null;
  }
  /** Whether words are selected. */
  get selected() {
    return Array.from(this.#docs.values()).some((doc) => doc.defaultView && !doc.defaultView.getSelection().isCollapsed);
  }
  found() {
    if (!this.#found?.length || this.still) return null;
    const { cfi } = this.#found[this.at];
    const { index, anchor } = this.view.resolveCFI(cfi);
    const doc = this.#docs.get(index);
    const range = doc && anchor(doc);
    return range ? this.#words(doc, index, range, oneLine(range.toString()), () => {}) : null;
  }
  async find({ query, next, matchCase }) {
    if (this.kind === "cbz") return { found: false, current: 0, total: 0 };
    const key = JSON.stringify([query, Boolean(matchCase)]);
    if (!query) {
      this.view.clearSearch();
      this.#found = this.query = null;
      this.#search++;
      return { found: false, current: 0, total: 0 };
    }
    if (this.query !== key) {
      const search = ++this.#search;
      this.query = key;
      const found = [];
      const color = this.reader.theme === "night" ? NIGHT_INK.yellow : "#c98a12";
      const draw = (rects) => {
        const g = svg("g", { fill: color, "fill-opacity": 0.32 });
        for (const { left, top, right, bottom } of lines(Array.from(rects))) g.append(svg("rect", { x: left - 1, y: top, width: right - left + 2, height: bottom - top, rx: 2 }));
        return g;
      };
      for await (const result of this.view.search({ query, matchCase, draw })) {
        if (search !== this.#search) return { found: false, current: 0, total: 0 };
        if (result.subitems) found.push(...result.subitems);
        else if (result.progress) await new Promise((resolve) => setTimeout(resolve, 0));
      }
      this.#found = found;
      // The first one at the reader's place or after it.
      const here = this.#place?.cfi;
      const after = here ? found.findIndex(({ cfi }) => this.#after(cfi, here)) : 0;
      this.at = Math.max(0, after);
      if (next < 0 && found.length) this.at = (this.at - 1 + found.length) % found.length;
    } else if (this.#found?.length) this.at = (this.at + (next < 0 ? -1 : 1) + this.#found.length) % this.#found.length;
    const found = this.#found ?? [];
    if (!found.length) return { found: false, current: 0, total: 0 };
    const { cfi } = found[this.at];
    if (this.still) await this.go({ page: this.view.resolveCFI(cfi).index });
    else {
      await this.#goTo(cfi);
      this.view.deselect();
      const { index, anchor } = this.view.resolveCFI(cfi);
      const doc = this.#docs.get(index);
      const range = doc && anchor(doc);
      if (range) {
        const selection = doc.defaultView.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
      }
    }
    return { found: true, current: this.at + 1, total: found.length };
  }
  #after(cfi, here) {
    try {
      return CFI.compare(CFI.collapse(cfi), here) >= 0;
    } catch {
      return false;
    }
  }

  // ----- the contents

  contents() {
    if (this.items) return this.items;
    const out = [];
    const walk = (items, depth) => {
      for (const item of items ?? []) {
        if (out.length >= 5000) return;
        const { href } = item;
        out.push({ id: item.id, label: item.label?.replace(/\s+/g, " ").trim() || "Untitled", depth, page: null, go: () => (href ? this.reader.jump(() => this.#goTo(href)) : null) });
        walk(item.subitems, depth + 1);
      }
    };
    walk(this.book.toc, 0);
    return (this.items = out);
  }
  chapter() {
    const id = this.view.lastLocation?.tocItem?.id;
    return id === undefined ? -1 : this.contents().findIndex((item) => item.id === id);
  }
  /** On a still page the middle of it; in a flowing book the words a note without a selection
   * is about: the first paragraph in view. */
  middle() {
    if (this.still) {
      const surface = this.reader.desk.surfaces.get(this.#place.page);
      return surface ? { surface, at: { x: 0.35, y: 0.4 } } : null;
    }
    const range = this.view.lastLocation?.range;
    const [[index, doc] = []] = this.#docs;
    if (!range || !doc) return null;
    const walker = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const node = walker.currentNode;
      if (!/\S/.test(node.data) || !range.intersectsNode(node)) continue;
      const from = node === range.startContainer ? range.startOffset : 0;
      const start = from + (/\S/.exec(node.data.slice(from))?.index ?? node.length);
      if (start < node.length) return { words: this.#word(doc, index, node, start) };
    }
    return null;
  }
  /** The word of `node` that `at` is in. */
  #word(doc, index, node, at) {
    const from = at - /\S*$/.exec(node.data.slice(0, at))[0].length;
    const to = at + /^\S*/.exec(node.data.slice(at))[0].length;
    if (from === to) return null;
    const range = doc.createRange();
    range.setStart(node, from);
    range.setEnd(node, to);
    return this.#words(doc, index, range, "", () => {});
  }
  #wordAt(doc, index, x, y) {
    const range = doc.caretRangeFromPoint?.(x, y);
    const node = range?.startContainer;
    return node?.nodeType === Node.TEXT_NODE ? this.#word(doc, index, node, range.startOffset) : null;
  }
  async showNote(note) {
    if (this.still) return this.go({ page: note.place.page ?? 0 });
    await this.go(note.place);
  }
  focus() {
    if (!this.still) this.view.renderer.focusView?.();
    else window.focus();
  }
}
