// The reader of the app's books: opens the book the app serves, keeps the reader's place, and
// holds together the pages (pdf-engine.js, flow-engine.js), the notes and what is around them.

import "./style.css";
import { answerCalls, holdPosts, post } from "./bridge.js";
import { UnreadableError } from "./bytes.js";
import { Beside } from "./beside.js";
import { COLORS } from "./colors.js";
import { el } from "./dom.js";
import { clamp, short } from "./geometry.js";
import { doing, typing } from "./keys.js";
import { newUid, Notes } from "./notes.js";
import { Pill } from "./pill.js";
import { Side, TABS } from "./side.js";
import { Desk, WIDTHS } from "./tools.js";

window.innerwordBookStarted = true;

const TOOLS = ["read", "pencil", "highlighter", "write", "eraser"];
const DEFAULTS = { flow: "pages", columns: 1, size: 100, font: "book", line: null, dim: true, zoom: "auto", ink: "red", mark: "yellow", width: "thin" };
/** What each setting may be; anything else is what it is to begin with. */
const ALLOWED = {
  flow: (x) => x === "pages" || x === "scroll",
  columns: (x) => x === 1 || x === 2,
  size: (x) => Number.isFinite(x) && x >= 50 && x <= 400,
  font: (x) => ["book", "charter", "system"].includes(x),
  line: (x) => x === null || (Number.isFinite(x) && x >= 1 && x <= 3),
  dim: (x) => typeof x === "boolean",
  zoom: (x) => ["auto", "width", "page"].includes(x) || (Number.isFinite(x) && x >= 10 && x <= 600),
  ink: (x) => COLORS.includes(x),
  mark: (x) => COLORS.includes(x),
  width: (x) => Object.hasOwn(WIDTHS, x),
};
/** The place is told this long after the last movement, but never later than the second after
 * the first one, and at once when the window goes. */
const PLACE_AFTER = 300;
const PLACE_WITHIN = 1000;
/** An answer to the app waits this long for a movement that is under way. */
const SETTLES_WITHIN = 400;
/** After a jump (a link, the contents, a find) the reader reads there once they went on by two
 * screens; until then it is a look, and how far they have come stays. */
const READS_AFTER = 2;
const BACK_KEPT = 20;
const PENCIL_NEEDS_PAGES = "The pencil draws on pages that stay as they are: a PDF, a comic, a book with fixed pages. The lines of this book move with the size of its text. Mark words here, or write a note.";

const known = (settings, from = {}) =>
  Object.fromEntries(Object.keys(DEFAULTS).map((name) => [name, Object.hasOwn(settings, name) && ALLOWED[name](settings[name]) ? settings[name] : from[name] ?? DEFAULTS[name]]));

class Reader {
  tool = "read";
  #rev = 0;
  #back = [];
  #by = "reading";
  #since = Infinity; // screens read since the last jump
  #placeTimer = 0;
  #placeSince = 0; // when the first movement was that was not told yet
  #placeWaits = false;
  #lastStatus = "";
  #statusWaits = false;
  #find = null;
  #pointer = { x: 0, y: 0 };
  #pinched = 0;

  async start() {
    this.stage = document.getElementById("stage");
    const { book, place, furthest, notes, settings, theme } = await (await fetch("book.json")).json();
    this.book = book;
    this.settings = known(settings ?? {});
    this.furthest = furthest ?? null;
    // Who left the book where a jump had brought them has not read as far, and opening it again
    // there is no reading either.
    if (place && place.fraction > (furthest?.fraction ?? 0)) this.#looks();
    this.notes = new Notes(notes ?? [], () => ++this.#rev, (uids) => this.#notesChanged(uids));
    this.desk = new Desk(this);
    this.pill = new Pill(this);
    this.side = new Side(this);
    this.beside = new Beside(this);
    this.toast = el("div", { id: "say", role: "status", hidden: true });
    document.body.append(this.toast);
    this.#theme(theme);
    this.#listen();
    const Engine = book.kind === "pdf" ? (await import("./pdf-engine.js")).PdfEngine : (await import("./flow-engine.js")).FlowEngine;
    this.engine = new Engine(this, book.kind);
    await this.engine.open(this.stage, { url: "_book", size: book.len, name: book.name, place });
    document.body.classList.add("open", this.engine.still ? "still" : "flowing");
    post({
      kind: "ready",
      layout: this.engine.still ? "fixed" : "flowing",
      pages: this.engine.still ? this.engine.pages : 0,
      title: book.title ?? "",
      authors: book.authors ?? [],
    });
    this.open = true;
    this.engine.focus();
    this.pill.update();
    this.pill.show();
    this.#placeChanged();
    this.#tellPlace();
    this.statusChanged();
  }
  failed(error) {
    const text = String(error?.message ?? error);
    const code = error?.code === "password" || error?.name === "PasswordException" ? "password" : /encrypt|DRM/i.test(text) ? "unsupported" : "damaged";
    const words = {
      password: "This PDF is protected with a password. Save a copy of it without one and add that.",
      unsupported: "This book is protected against copying, so only the shop's own reader can open it.",
      damaged: error instanceof UnreadableError ? "The file of this book could not be read." : "This book could not be opened. Its file seems to be damaged.",
    }[code];
    this.stage.replaceChildren(el("div", { id: "failed", role: "alert" }, el("p", { text: words })));
    post({ kind: "error", code, message: code === "damaged" ? `${words} (${text.slice(0, 300)})` : words });
  }

  // ----- listening

  #listen() {
    document.addEventListener("keydown", (event) => this.key(event));
    document.addEventListener("pointermove", (event) => this.pointer(event.clientX, event.clientY));
    document.addEventListener("pointerdown", (event) => this.pressed(event), true);
    document.addEventListener("selectionchange", () => this.statusChanged());
    for (const name of ["pagehide", "blur"]) window.addEventListener(name, () => this.#flush());
    document.addEventListener("visibilitychange", () => document.hidden && this.#flush());
    // A pinch on the trackpad, as WebKit tells it.
    let from = 100;
    window.addEventListener("gesturestart", (event) => {
      event.preventDefault();
      from = this.engine?.percent ?? 100;
    });
    window.addEventListener("gesturechange", (event) => {
      event.preventDefault();
      if (this.open) this.setZoom(from * event.scale);
    });
    const narrow = window.matchMedia("(max-width: 860px)");
    const fits = () => document.body.classList.toggle("narrow", narrow.matches);
    narrow.addEventListener("change", fits);
    fits();
    window.addEventListener("dragover", (event) => event.preventDefault());
    window.addEventListener("drop", (event) => event.preventDefault());
  }
  /** The pointer moved over the book, at a point of the window. */
  pointer(x, y) {
    const last = this.#pointer;
    // After a scroll WebKit says the pointer moved where it already is.
    if (Math.hypot(x - last.x, y - last.y) < 3) return;
    this.#pointer = { x, y };
    if (this.open && !this.desk.gesturing) this.pill.show();
  }
  /** A press in the book closes what opened beside it. */
  pressed(event) {
    if (!this.open) return;
    const own = event.target.closest?.("#bubble, #card, #look, #pill, #side, #ribbon, #back");
    if (own?.id !== "bubble") this.beside.closeBubble();
    if (own) return;
    this.beside.closeCard(false);
    this.pill.closeLook(false);
    if (document.body.classList.contains("narrow")) this.side.close(false);
  }
  key(event) {
    if (!this.open || event.defaultPrevented) return;
    const does = doing(event);
    if (!does) return;
    if (this.desk.editing || typing(event.target)) {
      if (does !== "escape") return;
    } else if (event.target.closest?.("button") && (event.key === "Enter" || event.key === " ")) return;
    if (this.#do(does, event)) event.preventDefault();
  }
  /** Does what a key says; answers whether there was something to do. */
  #do(does, event) {
    const { engine } = this;
    const chosen = this.desk.focused();
    if (chosen?.note && !this.desk.editing) {
      const step = event.shiftKey ? 0.03 : 0.006;
      const move = { ArrowRight: [step, 0], ArrowLeft: [-step, 0], ArrowDown: [0, step], ArrowUp: [0, -step] }[event.key];
      if (move) return this.desk.move(chosen.note, ...move), true;
      if (does === "edit") return this.desk.editText(chosen.note.uid), true;
      if (does === "delete") return this.notes.remove(chosen.note.uid), engine.focus(), true;
      if (does === "escape") return engine.focus(), true;
    }
    if (TOOLS.includes(does)) return this.setTool(does), true;
    if (COLORS.includes(does)) return this.setColor(does), true;
    const by = {
      right: () => this.#turn(() => engine.side(true)),
      left: () => this.#turn(() => engine.side(false)),
      next: () => this.#turn(() => engine.turn(1)),
      previous: () => this.#turn(() => engine.turn(-1)),
      down: () => this.#turn(() => engine.scroll(1)),
      up: () => this.#turn(() => engine.scroll(-1)),
      first: () => this.jump(() => engine.ends(false)),
      last: () => this.jump(() => engine.ends(true)),
      thin: () => this.setWidth("thin"),
      thick: () => this.setWidth("thick"),
      underline: () => this.mark({ kind: "underline" }),
      note: () => this.noteHere(),
      bookmark: () => this.bookmark(),
      list: () => this.side.toggle(),
      look: () => this.pill.toggleLook(),
      larger: () => this.zoom({ to: "in" }),
      smaller: () => this.zoom({ to: "out" }),
      actual: () => this.zoom({ to: "actual" }),
      help: () => post({ kind: "help" }),
    }[does];
    if (by) return by(), true;
    if (does === "escape") return this.escape();
    return false;
  }
  /** Closes the nearest thing that is open. */
  escape() {
    if (this.desk.editing) {
      const { element } = this.desk.open;
      this.desk.finishText();
      if (element.isConnected) element.focus({ preventScroll: true });
      return true;
    }
    const selected = this.engine.selection();
    if (this.beside.closeCard(true) || this.pill.closeLook(true)) return true;
    if (this.beside.closeBubble() || selected) return selected?.clear(), true;
    if (this.tool !== "read") return this.setTool("read"), true;
    if (this.#find) return this.find({ query: "" }), true;
    return this.side.close(true);
  }

  // ----- the place

  /** Here is only looked: it counts as read once the reader went on. */
  #looks() {
    this.#by = "jump";
    this.#since = 0;
  }
  #turn(run) {
    this.desk.finishGesture();
    this.beside.closeBubble();
    return run();
  }
  /** Waits for a turn that is under way, so that where the reader is is where it ends. */
  #settled() {
    return Promise.race([this.engine.settle(), new Promise((resolve) => setTimeout(resolve, SETTLES_WITHIN))]);
  }
  turned(by) {
    this.#turn(() => this.engine.turn(by));
  }
  /** The view moved by `screens` because the reader read on. */
  moved(_by, screens) {
    this.#since += screens;
    if (this.#by === "jump" && this.#since >= READS_AFTER) this.#by = "reading";
    this.beside.closeBubble();
    if (this.open) this.pill.hide();
    this.#placeChanged();
  }
  #placeChanged() {
    const now = performance.now();
    if (!this.#placeWaits) this.#placeSince = now;
    this.#placeWaits = true;
    clearTimeout(this.#placeTimer);
    this.#placeTimer = setTimeout(() => this.#tellPlace(), Math.max(0, Math.min(PLACE_AFTER, this.#placeSince + PLACE_WITHIN - now)));
    if (!this.open) return;
    this.#ribbon();
    if (this.side.tab === "contents") this.side.follow();
  }
  #tellPlace() {
    clearTimeout(this.#placeTimer);
    if (!this.#placeWaits || !this.open) return;
    this.#placeWaits = false;
    const place = this.engine.place();
    if (this.#by === "reading" && place.fraction >= (this.furthest?.fraction ?? 0)) this.furthest = place;
    post({ kind: "place", rev: ++this.#rev, place, fraction: place.fraction, label: this.engine.label(), by: this.#by });
  }
  #flush() {
    if (!this.open) return;
    this.#tellPlace();
    this.#tellStatus();
  }
  /** Goes somewhere by `run` as a look: the place before it can be gone back to. With `as` the
   * place is again what it was, a look or read. */
  async jump(run, { remember = true, as = { by: "jump", since: 0 } } = {}) {
    if (!this.open) return;
    this.desk.finishGesture();
    await this.#settled();
    this.#tellPlace();
    const from = { place: this.engine.place(), label: this.engine.label(), by: this.#by, since: this.#since };
    this.#looks();
    this.beside.closeBubble();
    if (document.body.classList.contains("narrow")) this.side.close(false);
    try {
      await this.engine.follow(run);
    } catch (error) {
      [this.#by, this.#since] = [from.by, from.since];
      throw error;
    }
    const to = this.engine.place();
    if (remember && (from.place.cfi ? from.place.cfi !== to.cfi : Math.abs(from.place.fraction - to.fraction) > 1e-4)) {
      this.#back.push(from);
      if (this.#back.length > BACK_KEPT) this.#back.shift();
    }
    [this.#by, this.#since] = [as.by, as.since];
    this.#arrived();
  }
  #arrived() {
    this.pill.updateBack(this.#backLabel());
    this.pill.show();
    this.#placeChanged();
    this.#tellPlace();
    this.statusChanged();
  }
  #backLabel() {
    const last = this.#back[this.#back.length - 1];
    if (!last) return null;
    const { place, label } = last;
    if (place.page !== undefined) return `page ${place.page + 1}`;
    return label || (place.fraction < 0.005 ? "the beginning" : `${Math.round(place.fraction * 100)} %`);
  }
  async back() {
    const last = this.#back.pop();
    if (last) await this.jump(() => this.engine.go(last.place), { remember: false, as: last });
    return { went: Boolean(last) };
  }

  // ----- notes

  #notesChanged(uids) {
    this.desk.changed(uids);
    this.engine?.changed?.(uids);
    if (!this.open) return;
    this.side.fill();
    this.#ribbon();
    this.statusChanged();
  }
  #ribbon() {
    this.pill.ribbon.setAttribute("aria-pressed", String(this.#bookmarks().length > 0));
  }
  #bookmarks() {
    return this.notes.of((note) => note.kind === "bookmark" && this.engine.shows(note.place));
  }
  bookmark() {
    const here = this.#bookmarks();
    if (here.length) return this.notes.remove(...here.map(({ uid }) => uid)), { bookmarked: false };
    const { place, quote } = this.engine.here();
    this.notes.put({ uid: newUid(), kind: "bookmark", place, sort: place.fraction, data: {}, quote, text: "" });
    return { bookmarked: true };
  }
  /** Marks words (selected, or found) and answers their note. Words that are marked already get
   * the new kind and colour instead of a second mark over the first. */
  markWords(words, kind, color = this.marker) {
    const { cfi } = words.place;
    const old = this.notes.of((note) => (note.kind === "highlight" || note.kind === "underline") && (cfi ? note.place.cfi === cfi : JSON.stringify(note.data.boxes) === JSON.stringify(words.data.boxes)))[0];
    const note = old
      ? { ...old, kind, data: { ...old.data, color } }
      : { uid: newUid(), kind, place: words.place, sort: words.sort, data: { color, ...words.data }, quote: words.quote.slice(0, 10_000), text: "" };
    this.notes.put(note);
    words.clear();
    this.beside.closeBubble();
    if (kind === "highlight" && color !== this.marker) this.setMarker(color);
    return note;
  }
  mark({ kind = "highlight", color }) {
    const words = this.engine.selection() ?? this.engine.found();
    if (!words) return this.say("Select the words to mark first."), { marked: false };
    return { marked: true, uid: this.markWords(words, kind, color).uid };
  }
  noteOnWords(words) {
    const note = this.markWords(words, "highlight");
    this.beside.write(note, words.rect);
    return note.uid;
  }
  /** A note where the reader is: on the selected words, else on the page in view, else about the
   * first words in view. */
  noteHere() {
    const words = this.engine.selection();
    if (words) return { uid: this.noteOnWords(words) };
    const there = this.engine.middle();
    if (there?.surface) {
      if (this.tool !== "write") this.setTool("write");
      this.desk.writeAt(there.surface, there.at);
      return {};
    }
    return there?.words ? { uid: this.writeAbout(there.words) } : {};
  }
  /** Opens a note without marked words about a place in a flowing book. */
  writeAbout(words) {
    const old = this.notes.of((note) => note.kind !== "bookmark" && note.place.cfi === words.place.cfi)[0];
    const note = old ?? { uid: newUid(), kind: "text", place: words.place, sort: words.sort, data: { color: this.pencil.color }, quote: "", text: "" };
    this.beside.write(note, words.rect);
    return note.uid;
  }
  /** The pointer was let go in the book: selected words are marked, or can be. */
  selectionEnded() {
    if (!this.open || this.tool === "pencil" || this.tool === "eraser") return;
    const words = this.engine.selection();
    if (!words) return;
    if (this.tool === "highlighter") this.markWords(words, "highlight");
    else if (this.tool === "write") this.noteOnWords(words);
    else this.beside.forWords(words);
  }
  clickedPage(surface, event) {
    if (this.engine.selection()) return;
    const page = surface.parent.getBoundingClientRect();
    const note = surface.hit(this.desk.notesOn(surface.page), surface.at(event), ["highlight", "underline", "ink"], 5 / page.width);
    if (note) this.clickedNote(note);
  }
  clickedNote(note) {
    if (this.tool === "eraser") return void this.notes.remove(note.uid);
    if (this.engine.selection()) return;
    const rect = this.engine.rectOf(note) ?? { left: this.#pointer.x, right: this.#pointer.x, top: this.#pointer.y, bottom: this.#pointer.y };
    if (note.text) this.beside.write(note, rect);
    else this.beside.forNote(note, rect);
  }
  async gotoNote(uid, edit = false) {
    const note = this.notes.get(uid);
    if (!note) throw new Error("there is no such note");
    await this.jump(() => this.engine.showNote(note));
    this.beside.closeBubble();
    if (note.data?.box) {
      if (edit) this.desk.editText(uid);
      else this.desk.surfaces.get(note.data.box.page)?.element(uid)?.focus({ preventScroll: true });
    } else if (edit && note.kind !== "ink" && note.kind !== "bookmark") this.beside.write(note, this.engine.rectOf(note));
  }

  // ----- the tools

  get pencil() {
    const { ink, width } = this.settings;
    return { color: ink, width: WIDTHS[width], widthName: width };
  }
  get marker() {
    return this.settings.mark;
  }
  setTool(name) {
    if (!TOOLS.includes(name)) throw new Error(`there is no tool named ${name}`);
    if (name === "pencil" && !this.engine.still) {
      this.say(PENCIL_NEEDS_PAGES);
      return { tool: this.tool, why: PENCIL_NEEDS_PAGES };
    }
    this.desk.finishGesture();
    this.desk.finishText();
    this.beside.closeCard(false);
    const words = name === "highlighter" ? this.engine.selection() : null;
    this.tool = name;
    document.body.dataset.tool = name;
    this.desk.setTool(name);
    this.beside.closeBubble();
    this.pill.update();
    this.pill.show();
    if (words) this.markWords(words, "highlight");
    this.statusChanged();
    return { tool: name };
  }
  setColor(color) {
    if (!COLORS.includes(color)) throw new Error(`there is no colour named ${color}`);
    const chosen = this.desk.focused();
    if (chosen?.note) this.notes.put({ ...chosen.note, data: { ...chosen.note.data, color } });
    if (this.tool === "pencil" || this.tool === "write") this.set({ ink: color });
    else this.setMarker(color);
    this.pill.show();
  }
  setMarker(color) {
    this.set({ mark: color });
  }
  setWidth(width) {
    this.set({ width });
    this.pill.show();
  }
  drawing(on) {
    document.body.classList.toggle("drawing", on);
  }

  // ----- how it looks

  /** Takes over the settings that are named and tells the app. */
  set(patch, { tell = true } = {}) {
    const before = this.settings;
    this.settings = known(patch, before);
    const changed = Object.keys(before).filter((name) => before[name] !== this.settings[name]);
    if (!changed.length) return;
    if (tell) post({ kind: "settings", ...this.settings });
    this.pill.update();
    this.#dims();
    if (changed.some((name) => !["ink", "mark", "width"].includes(name))) this.#restyled();
  }
  #restyled() {
    this.desk.finishGesture();
    this.beside.closeBubble();
    const done = this.engine?.restyle();
    this.pill.fillLook();
    this.statusChanged();
    Promise.resolve(done).then(() => {
      this.pill.fillLook();
      this.#placeChanged();
      this.statusChanged();
    });
    return done;
  }
  get dims() {
    return this.theme === "night" && this.settings.dim;
  }
  #dims() {
    document.body.classList.toggle("dim", this.dims);
  }
  #theme(theme) {
    this.theme = theme === "night" ? "night" : "paper";
    document.documentElement.dataset.theme = this.theme;
    this.#dims();
  }
  setZoom(percent) {
    if (this.engine.still) this.set({ zoom: Math.round(clamp(percent, 25, 500)) });
    else {
      // The text of a flowing book is laid out anew: in steps, not with every pixel.
      const next = Math.round(clamp(percent, 70, 240) / 10) * 10;
      this.set({ size: next });
    }
  }
  pinched(by) {
    this.#pinched += by;
    if (Math.abs(this.#pinched) < (this.engine.still ? 0.01 : 0.12)) return;
    this.setZoom(this.engine.percent * Math.exp(this.#pinched));
    this.#pinched = 0;
  }
  zoom({ to, percent }) {
    const { engine } = this;
    const name = engine.still ? "zoom" : "size";
    if (Number.isFinite(percent)) this.setZoom(percent);
    else if (to === "in" || to === "out") this.set({ [name]: engine.zoomBy(to === "in" ? 1 : -1) });
    else if (to === "actual") this.set({ [name]: 100 });
    else if ((to === "width" || to === "page") && engine.still) this.set({ zoom: to });
    else if (engine.still) throw new Error("a zoom is in, out, actual, width, page or a percentage");
    return { percent: engine.percent };
  }

  // ----- find

  async find({ query = "", next = 1, case: matchCase = false }) {
    const fresh = query && this.#find?.query !== query;
    if (!query) {
      this.#find = null;
      const none = await this.engine.find({ query: "" });
      this.statusChanged();
      return none;
    }
    this.#find = { query, current: 0, total: 0 };
    let found;
    await this.jump(async () => (found = await this.engine.find({ query, next, matchCase })), { remember: Boolean(fresh) });
    if (this.#find?.query === query) this.#find = { query, ...found };
    this.statusChanged();
    return found;
  }
  foundSoFar({ current = 0, total = 0 } = {}) {
    if (!this.#find) return;
    Object.assign(this.#find, { current, total });
    this.statusChanged();
  }

  // ----- what the app hears

  statusChanged() {
    if (this.#statusWaits || !this.open) return;
    this.#statusWaits = true;
    setTimeout(() => this.#tellStatus(), 0);
  }
  #tellStatus() {
    this.#statusWaits = false;
    const status = {
      tool: this.tool,
      pointer_down: this.desk.gesturing,
      editing: this.desk.editing || this.beside.editing,
      can_undo: this.notes.canUndo,
      can_redo: this.notes.canRedo,
      back: this.#backLabel(),
      selection: this.engine.selected,
      zoom: this.engine.percent,
      find: this.#find ? { current: this.#find.current ?? 0, total: this.#find.total ?? 0 } : null,
      side: this.side.tab,
    };
    const text = JSON.stringify(status);
    if (text === this.#lastStatus) return;
    this.#lastStatus = text;
    post({ kind: "status", rev: ++this.#rev, ...status });
  }
  #saying = 0;
  /** A short sentence over the page, which goes by itself. */
  say(words) {
    this.toast.textContent = words;
    this.toast.hidden = false;
    clearTimeout(this.#saying);
    this.#saying = setTimeout(() => (this.toast.hidden = true), 2500 + words.length * 45);
  }

  // ----- what the app asks

  calls() {
    const opened = (run) => async (argument) => {
      if (!this.open) throw new Error("the book is not open yet");
      return run(argument);
    };
    const of = (uid) => this.notes.get(uid) ?? (() => { throw new Error("there is no such note"); })();
    const calls = {
      go: async ({ place }) => void (await this.jump(() => this.engine.go(place))),
      turn: async ({ by, to }) => void (await this.#turn(() => (to ? this.engine.side(to === "right") : this.engine.turn(by < 0 ? -1 : 1)))),
      back: () => this.back(),
      furthest: async () => {
        if (this.furthest) await this.jump(() => this.engine.go(this.furthest), { as: { by: "reading", since: Infinity } });
        return { went: Boolean(this.furthest) };
      },
      tool: ({ name }) => this.setTool(name),
      color: ({ name }) => this.setColor(name),
      note_here: () => this.noteHere(),
      bookmark: () => this.bookmark(),
      mark: (what) => this.mark(what),
      undo: () => this.#step("undo"),
      redo: () => this.#step("redo"),
      zoom: (how) => this.zoom(how),
      find: (what) => this.find(what),
      side: ({ tab }) => {
        if (tab !== null && !TABS.includes(tab)) throw new Error(`there is no list named ${tab}`);
        if (tab) this.side.open(tab);
        else this.side.close(true);
      },
      settings: ({ settings }) => this.set(settings, { tell: false }),
      goto_note: ({ uid }) => this.gotoNote(uid),
      edit_note: ({ uid }) => this.gotoNote(uid, true),
      delete_note: ({ uid }) => void this.notes.remove(of(uid).uid),
    };
    return {
      ...Object.fromEntries(Object.entries(calls).map(([name, run]) => [name, opened(run)])),
      theme: async ({ theme }) => {
        this.#theme(theme);
        if (this.open) {
          this.side.fill();
          await this.#restyled();
        }
      },
      // Everything the app does not have yet, in the form of the messages themselves: what is
      // being typed or drawn is finished first, and so is a turn that is under way.
      collect: async () => {
        if (this.open) await this.#settled();
        return {
          messages: holdPosts(() => {
            if (!this.open) return;
            this.desk.finishGesture();
            this.desk.finishText();
            this.beside.closeCard(false);
            this.#placeWaits = true;
            this.#tellPlace();
            this.#lastStatus = "";
            this.#tellStatus();
          }),
        };
      },
    };
  }
  #step(way) {
    this.desk.finishGesture();
    this.desk.finishText();
    this.beside.closeCard(false);
    this.beside.closeBubble();
    const uids = this.notes[way]();
    return { changed: uids?.length ?? 0 };
  }
}

const reader = new Reader();
answerCalls(reader.calls());
reader.start().catch((error) => reader.failed(error));
