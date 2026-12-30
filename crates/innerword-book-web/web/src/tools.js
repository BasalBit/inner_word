// The gestures of the tools on pages that stand still: the pencil, the eraser, a typed note put
// down, moved, made wider and written in. What a gesture made becomes a note when it ends.

import { DRAFT_AFTER } from "./beside.js";
import { INK } from "./colors.js";
import { el } from "./dom.js";
import { clamp, short, strokePaths, thin } from "./geometry.js";
import { newUid } from "./notes.js";

/** The widths of the pencil, in shares of the page's width. */
export const WIDTHS = { thin: 0.0026, thick: 0.006 };
/** The points of one stroke in the library (MAX_POINTS in innerword-book). */
const POINTS = 4000;
const TEXT_WIDTH = 0.3;
const TEXT_KEPT = 100_000;

export class Desk {
  #live;
  #gesture = null;
  #editing = null;
  #draft = 0;
  constructor(reader) {
    this.reader = reader;
    this.surfaces = new Map(); // page -> Surface
    this.#live = el("canvas", { id: "live", "aria-hidden": "true" });
    document.body.append(this.#live);
  }
  get tool() {
    return this.reader.tool;
  }
  get gesturing() {
    return Boolean(this.#gesture);
  }
  get editing() {
    return Boolean(this.#editing);
  }
  /** The note that is being written in, with its element. */
  get open() {
    return this.#editing;
  }
  notesOn(page) {
    return this.reader.notes.of((note) => note.data?.boxes?.some((box) => box.page === page) || (note.data?.box ? note.data.box.page === page : (note.kind === "ink" || note.kind === "text") && note.place.page === page));
  }
  add(surface) {
    this.surfaces.get(surface.page)?.close();
    this.surfaces.set(surface.page, surface);
    surface.show(this.notesOn(surface.page));
  }
  remove(page) {
    this.surfaces.get(page)?.close();
    this.surfaces.delete(page);
  }
  setTool(name) {
    for (const surface of this.surfaces.values()) surface.tool(name);
  }
  /** Notes changed: their drawings follow on every page that is there. */
  changed(uids) {
    for (const uid of uids) {
      const note = this.reader.notes.get(uid);
      for (const surface of this.surfaces.values()) {
        if (note) surface.put(note);
        else surface.drop(uid);
      }
    }
  }

  // ----- the pointer

  down(surface, event) {
    if (event.button !== 0 || !event.isPrimary || this.#gesture || event.target !== surface.over) return;
    if (this.tool === "pencil") this.#draw(surface, event);
    else if (this.tool === "eraser") this.#erase(surface, event);
    else if (this.tool === "write") {
      event.preventDefault();
      // A click beside a note that is being written in ends that one, and only that.
      if (this.finishText()) return;
      this.writeAt(surface, surface.at(event));
    }
  }
  /** Follows the pointer until it is let go: `move(event)`, then `end(whole)`. */
  #follow(target, event, move, end) {
    event.preventDefault();
    const id = event.pointerId;
    // A pointer the test program made cannot be captured, and needs not be.
    try {
      target.setPointerCapture(id);
    } catch {}
    const over = (whole) => {
      if (!this.#gesture) return;
      target.removeEventListener("pointermove", onMove);
      target.removeEventListener("pointerup", onUp);
      target.removeEventListener("pointercancel", onCancel);
      this.#gesture = null;
      this.reader.engine.holdWheel?.("stroke", false);
      end(whole);
      this.reader.statusChanged();
    };
    const onMove = (event) => event.pointerId === id && move(event);
    const onUp = (event) => event.pointerId === id && over(true);
    const onCancel = (event) => event.pointerId === id && over(false);
    target.addEventListener("pointermove", onMove);
    target.addEventListener("pointerup", onUp);
    target.addEventListener("pointercancel", onCancel);
    this.#gesture = { finish: over };
    this.reader.engine.holdWheel?.("stroke", true);
    this.reader.statusChanged();
  }
  /** Ends the gesture that is under way as if the pointer had been let go now. */
  finishGesture() {
    this.#gesture?.finish(true);
  }

  // ----- the pencil

  #draw(surface, event) {
    const page = surface.parent.getBoundingClientRect();
    const scale = window.devicePixelRatio || 1;
    const canvas = this.#live;
    canvas.width = window.innerWidth * scale;
    canvas.height = window.innerHeight * scale;
    canvas.style.display = "block";
    const pen = canvas.getContext("2d");
    const { color, width } = this.reader.pencil;
    pen.strokeStyle = INK[color];
    pen.lineCap = pen.lineJoin = "round";
    pen.setTransform(scale, 0, 0, scale, page.left * scale, page.top * scale);
    pen.beginPath();
    pen.rect(0, 0, page.width, page.height);
    pen.clip();
    const points = [];
    const strokes = [points];
    const add = (event) => {
      let line = strokes[strokes.length - 1];
      const x = short(clamp((event.clientX - page.left) / page.width));
      const y = short(clamp((event.clientY - page.top) / page.height));
      const p = event.pointerType === "pen" && event.pressure > 0 ? Math.round(event.pressure * 100) / 100 : 0.5;
      const last = line[line.length - 1];
      if (last && Math.hypot((x - last[0]) * page.width, (y - last[1]) * page.height) < 0.7) return;
      if (line.length >= POINTS) strokes.push((line = [last]));
      line.push([x, y, p]);
    };
    const paint = () => {
      pen.clearRect(0, 0, page.width, page.height);
      for (const line of strokes) {
        for (const { d, width: wide } of strokePaths(line, width, page.width, page.height)) {
          pen.lineWidth = wide;
          pen.stroke(new Path2D(d));
        }
      }
    };
    add(event);
    paint();
    this.reader.drawing(true);
    this.#follow(
      surface.over,
      event,
      (event) => {
        const steps = event.getCoalescedEvents?.() ?? [];
        for (const step of steps.length ? steps : [event]) add(step);
        paint();
      },
      (whole) => {
        this.reader.drawing(false);
        if (whole) {
          const ratio = page.height / page.width;
          this.reader.notes.change(
            strokes.map((line) => {
              const kept = thin(line, ratio, 0.35 / page.width);
              const y = Math.min(...kept.map((point) => point[1]));
              return this.#noteAt("ink", surface.page, y, { color, width, points: kept });
            }).map((note) => [note.uid, note])
          );
        }
        // The line is on the page before the live one goes, so it never blinks.
        canvas.style.display = "none";
        canvas.width = canvas.height = 0;
      }
    );
  }
  #noteAt(kind, page, y, data, text = "", quote = "") {
    const place = this.reader.engine.placeOn(page, y);
    return { uid: newUid(), kind, place, sort: place.fraction, data, quote, text };
  }

  // ----- the eraser

  #erase(surface, event) {
    const going = new Map();
    const there = this.notesOn(surface.page);
    let from = null;
    // A quick hand is seen every so often only: everything on the way from one place to the
    // next was under the eraser too.
    const take = (event) => {
      const to = surface.at(event);
      const page = surface.parent.getBoundingClientRect();
      from ??= to;
      const steps = Math.max(1, Math.ceil(Math.hypot((to.x - from.x) * page.width, (to.y - from.y) * page.height) / 6));
      for (let step = 1; step <= steps; step++) {
        const at = { x: from.x + ((to.x - from.x) * step) / steps, y: from.y + ((to.y - from.y) * step) / steps };
        const left = there.filter((note) => !going.has(note.uid));
        const note = surface.hit(left, at, ["ink", "highlight", "underline"], 8 / page.width);
        if (!note) continue;
        going.set(note.uid, note);
        surface.element(note.uid)?.classList.add("iw-going");
      }
      from = to;
    };
    take(event);
    this.#follow(
      surface.over,
      event,
      (event) => (event.getCoalescedEvents?.().length ? event.getCoalescedEvents() : [event]).forEach(take),
      (whole) => {
        if (whole) this.reader.notes.remove(...going.keys());
        else for (const uid of going.keys()) surface.element(uid)?.classList.remove("iw-going");
      }
    );
  }

  // ----- typed notes

  /** Puts an empty note down with its corner at `at` and opens it for typing. */
  writeAt(surface, { x, y }) {
    const box = { page: surface.page, x: short(clamp(x, 0, 1 - TEXT_WIDTH)), y: short(clamp(y - 0.012, 0, 0.97)), w: TEXT_WIDTH, h: 0.03 };
    const note = this.#noteAt("text", surface.page, box.y, { color: this.reader.pencil.color, box });
    surface.put(note);
    const element = surface.element(note.uid);
    this.#edit(surface, element, note, true);
  }
  editText(uid) {
    const note = this.reader.notes.get(uid);
    const surface = note?.data.box && this.surfaces.get(note.data.box.page);
    const element = surface?.element(uid);
    if (element) this.#edit(surface, element, note, false);
    return Boolean(element);
  }
  #edit(surface, element, note, fresh) {
    if (this.#editing?.note.uid === note.uid) return;
    this.finishText();
    const { words } = element;
    element.classList.add("editing");
    words.setAttribute("contenteditable", "plaintext-only");
    words.setAttribute("role", "textbox");
    words.setAttribute("aria-multiline", "true");
    words.setAttribute("aria-label", "Note");
    this.#editing = { surface, element, note, fresh };
    words.focus({ preventScroll: true });
    const selection = words.getRootNode().getSelection?.() ?? window.getSelection();
    selection.selectAllChildren(words);
    selection.collapseToEnd();
    this.reader.statusChanged();
  }
  #typed({ words }) {
    return words.innerText.replace(/\r/g, "").replace(/\u00a0/g, " ").replace(/\n+$/, "").slice(0, TEXT_KEPT);
  }
  /** The note that is open, with `text` and as high as that is. */
  #written({ surface, element, note }, text) {
    const page = surface.parent.getBoundingClientRect();
    const h = short(clamp(element.getBoundingClientRect().height / page.height, 0, 1 - note.data.box.y));
    const now = this.reader.notes.get(note.uid) ?? note;
    return { ...now, text, data: { ...now.data, box: { ...now.data.box, h } } };
  }
  /** Tells the app what was typed so far, a little after it was. */
  #draftSoon() {
    this.#draft ||= setTimeout(() => {
      this.#draft = 0;
      const open = this.#editing;
      const text = open ? this.#typed(open.element) : "";
      if (text.trim()) this.reader.notes.draft(this.#written(open, text));
    }, DRAFT_AFTER);
  }
  /** Keeps what was typed. Answers whether a note was open. */
  finishText() {
    const open = this.#editing;
    if (!open) return false;
    this.#editing = null;
    const { surface, element, note, fresh } = open;
    const { words } = element;
    const text = this.#typed(element);
    element.classList.remove("editing");
    for (const name of ["contenteditable", "role", "aria-multiline", "aria-label"]) words.removeAttribute(name);
    if (words.getRootNode().activeElement === words) words.blur();
    if (text.trim()) {
      const written = this.#written(open, text);
      words.textContent = text;
      this.reader.notes.put(written);
    } else if (fresh) surface.drop(note.uid);
    else this.reader.notes.remove(note.uid);
    clearTimeout(this.#draft);
    this.#draft = 0;
    this.reader.notes.drafted(note.uid);
    this.reader.statusChanged();
    return true;
  }
  /** The typed note that has the keyboard, or null. */
  focused() {
    for (const surface of this.surfaces.values()) {
      const active = surface.over.getRootNode().activeElement;
      const element = active?.closest?.(".iw-text");
      if (element && surface.element(element.dataset.uid) === element) return { surface, element, note: this.reader.notes.get(element.dataset.uid) };
    }
    return null;
  }
  move(note, dx, dy) {
    const { box } = note.data;
    const x = short(clamp(box.x + dx, 0, 1 - box.w));
    const y = short(clamp(box.y + dy, 0, 0.985));
    const place = this.reader.engine.placeOn(box.page, y);
    this.reader.notes.put({ ...note, place, sort: place.fraction, data: { ...note.data, box: { ...box, x, y } } });
  }
  /** The gestures of a typed note's own element. */
  takeText(surface, element) {
    const { uid } = element.dataset;
    element.addEventListener("pointerdown", (event) => {
      if (event.button !== 0 || element.classList.contains("editing") || this.#gesture) return;
      event.stopPropagation();
      if (event.target.closest(".iw-bin")) {
        event.preventDefault();
        this.reader.notes.remove(uid);
        return;
      }
      if (this.tool === "eraser") {
        event.preventDefault();
        this.reader.notes.remove(uid);
        return;
      }
      this.finishText();
      const note = this.reader.notes.get(uid);
      if (!note) return;
      const had = element.getRootNode().activeElement === element;
      const wider = event.target.closest(".iw-grip");
      const page = surface.parent.getBoundingClientRect();
      const { box } = note.data;
      let next = box;
      let moved = false;
      element.focus({ preventScroll: true });
      this.#follow(
        element,
        event,
        (move) => {
          const dx = (move.clientX - event.clientX) / page.width;
          const dy = (move.clientY - event.clientY) / page.height;
          moved ||= Math.hypot(move.clientX - event.clientX, move.clientY - event.clientY) > 3;
          if (!moved) return;
          next = wider
            ? { ...box, w: short(clamp(box.w + dx, 0.08, 1 - box.x)) }
            : { ...box, x: short(clamp(box.x + dx, 0, 1 - box.w)), y: short(clamp(box.y + dy, 0, 0.985)) };
          surface.placeText(element, next);
        },
        (whole) => {
          if (!whole || !moved) {
            surface.placeText(element, box);
            // A click on a note that was chosen already writes in it, as does one with Write.
            if (whole && !wider && (had || this.tool === "write")) this.editText(uid);
            return;
          }
          const h = short(clamp(element.getBoundingClientRect().height / page.height, 0, 1 - next.y));
          const place = this.reader.engine.placeOn(next.page, next.y);
          this.reader.notes.put({ ...note, place, sort: place.fraction, data: { ...note.data, box: { ...next, h } } });
        }
      );
    });
    element.addEventListener("input", () => this.#draftSoon());
    element.addEventListener("dblclick", (event) => {
      event.stopPropagation();
      this.editText(uid);
    });
    element.addEventListener("focusout", (event) => {
      // The keyboard went elsewhere: what was typed is kept.
      if (this.#editing?.element === element && !element.contains(event.relatedTarget)) this.finishText();
    });
  }
}
