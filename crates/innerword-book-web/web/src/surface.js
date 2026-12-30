// What is written on one page that stands still (a page of a PDF, a comic, a fixed EPUB): the
// marker and the pencil's lines as vectors that grow with the page, typed notes as elements.
// It lies over the page and takes the pointer only while a tool that needs it is chosen.

import { INK, MARKER } from "./colors.js";
import { button, el, svg } from "./dom.js";
import { clamp, distanceToStroke, short, strokePaths } from "./geometry.js";

/** The page is this wide in the drawings' own numbers. */
const UNITS = 1000;

export class Surface {
  #elements = new Map(); // uid -> its element
  #sizes;
  #keeper;
  /** `parent`: the element of the page; `desk`: what a gesture on it does (tools.js). */
  constructor(page, parent, desk) {
    this.page = page;
    this.parent = parent;
    this.desk = desk;
    this.marks = svg("svg", { class: "iw-layer iw-marks", preserveAspectRatio: "none", "aria-hidden": "true" });
    this.ink = svg("svg", { class: "iw-layer iw-ink", preserveAspectRatio: "none", "aria-hidden": "true" });
    this.over = el("div", { class: "iw-layer iw-over" });
    this.over.addEventListener("pointerdown", (event) => desk.down(this, event));
    this.#stay();
    // pdf.js takes everything it does not know out of a page's element when it draws the page
    // again (a zoom); the layers are back before anything is painted.
    this.#keeper = new MutationObserver(() => this.#stay());
    this.#keeper.observe(parent, { childList: true });
    this.#sizes = new ResizeObserver(() => this.#measure());
    this.#sizes.observe(parent);
    this.#measure();
    this.tool(desk.tool);
  }
  #stay() {
    const layers = [this.marks, this.ink, this.over];
    if (layers.some((layer) => layer.parentNode !== this.parent)) this.parent.append(...layers);
  }
  #measure() {
    const { width, height } = this.parent.getBoundingClientRect();
    if (!width || !height) return;
    this.over.style.setProperty("--pw", `${width}px`);
    const ratio = height / width;
    if (Math.abs(ratio - (this.ratio ?? 0)) < 0.002) return;
    this.ratio = ratio;
    for (const layer of [this.marks, this.ink]) layer.setAttribute("viewBox", `0 0 ${UNITS} ${UNITS * ratio}`);
    if (this.#elements.size) this.show(this.desk.notesOn(this.page));
  }
  close() {
    this.#keeper.disconnect();
    this.#sizes.disconnect();
    for (const layer of [this.marks, this.ink, this.over]) layer.remove();
  }
  tool(name) {
    this.over.dataset.tool = name;
  }
  /** Where a pointer is on the page, in shares of it. */
  at(event) {
    const box = this.parent.getBoundingClientRect();
    return { x: (event.clientX - box.left) / box.width, y: (event.clientY - box.top) / box.height };
  }
  show(notes) {
    for (const uid of Array.from(this.#elements.keys())) this.drop(uid);
    for (const note of notes) this.put(note);
  }
  drop(uid) {
    this.#elements.get(uid)?.remove();
    this.#elements.delete(uid);
  }
  element(uid) {
    return this.#elements.get(uid);
  }
  put(note) {
    const height = UNITS * (this.ratio ?? 1.4);
    if (note.kind === "text") return this.#putText(note);
    this.drop(note.uid);
    let element;
    if (note.kind === "ink") {
      if (note.place.page !== this.page) return;
      const { points, width, color } = note.data;
      element = svg(
        "g",
        { stroke: INK[color], fill: "none", "stroke-linecap": "round", "stroke-linejoin": "round" },
        strokePaths(points, width, UNITS, height).map(({ d, width }) => svg("path", { d, "stroke-width": Math.round(width * 100) / 100 }))
      );
      this.ink.append(element);
    } else if (note.kind === "highlight" || note.kind === "underline") {
      const boxes = note.data.boxes.filter((box) => box.page === this.page);
      if (!boxes.length) return;
      const under = note.kind === "underline";
      element = svg("g", { fill: under ? INK[note.data.color] : MARKER[note.data.color] });
      for (const box of boxes) {
        const [x, y, w, h] = [box.x * UNITS, box.y * height, box.w * UNITS, box.h * height];
        const line = Math.max(1.4, h * 0.075);
        element.append(under ? svg("rect", { x, y: y + h - line * 0.4, width: w, height: line }) : svg("rect", { x: x - 1.5, y: y - h * 0.04, width: w + 3, height: h * 1.08, rx: 2 }));
      }
      if (note.text) {
        // Words the reader wrote about the marked ones: a dot at the end of the mark.
        const last = boxes[boxes.length - 1];
        element.append(svg("circle", { cx: (last.x + last.w) * UNITS + 5, cy: last.y * height + 1, r: 5, fill: INK[note.data.color] }));
      }
      this.marks.append(element);
    }
    if (element) this.#elements.set(note.uid, element);
  }
  #putText(note) {
    const { box, color } = note.data;
    if (!box || box.page !== this.page) return this.drop(note.uid);
    let element = this.#elements.get(note.uid);
    if (!element) {
      const words = el("div", { class: "iw-words" });
      element = el(
        "div",
        { class: "iw-text", tabindex: "0", role: "note", "data-uid": note.uid },
        words,
        el("span", { class: "iw-grip" }),
        button({ icon: "bin", title: "Delete note", class: "iw-bin", tabindex: "-1" })
      );
      element.words = words;
      this.desk.takeText(this, element);
      this.over.append(element);
      this.#elements.set(note.uid, element);
    }
    element.style.setProperty("--ink", INK[color]);
    this.placeText(element, box);
    if (!element.classList.contains("editing") && element.words.textContent !== note.text) element.words.textContent = note.text;
    element.setAttribute("aria-label", `Note: ${note.text}`);
  }
  placeText(element, box) {
    element.style.left = `${box.x * 100}%`;
    element.style.top = `${box.y * 100}%`;
    element.style.width = `${box.w * 100}%`;
  }
  /** The note under a point of the page: `kinds` it may have, `reach` in page widths. */
  hit(notes, { x, y }, kinds, reach) {
    const ratio = this.ratio ?? 1.4;
    for (const note of notes.toReversed?.() ?? [...notes].reverse()) {
      if (!kinds.includes(note.kind)) continue;
      if (note.kind === "ink") {
        if (distanceToStroke(note.data.points, x, y, ratio) <= reach + note.data.width / 2) return note;
      } else if (note.data.boxes?.some((box) => box.page === this.page && x >= box.x - 0.003 && x <= box.x + box.w + 0.003 && y >= box.y && y <= box.y + box.h)) return note;
    }
    return null;
  }
  /** Rectangles of the window as boxes of this page, in shares; none for what is not on it. */
  boxes(rects) {
    const page = this.parent.getBoundingClientRect();
    return rects.flatMap(({ left, top, right, bottom }) => {
      const x = clamp((left - page.left) / page.width);
      const y = clamp((top - page.top) / page.height);
      const w = clamp((right - page.left) / page.width) - x;
      const h = clamp((bottom - page.top) / page.height) - y;
      return w > 0 && h > 0 ? [{ page: this.page, x: short(x), y: short(y), w: short(w), h: short(h) }] : [];
    });
  }
}
