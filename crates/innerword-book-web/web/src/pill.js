// The small pill of tools at the bottom, the popover of settings above it, the way back beside
// it. It goes when the reader reads on and comes with the pointer or a tool's key.

import { COLOR_NAMES, COLORS, INK, MARKER } from "./colors.js";
import { button, el } from "./dom.js";

const TOOLS = [
  ["read", "Read", "v"],
  ["pencil", "Pencil", "p"],
  ["highlighter", "Highlighter", "h"],
  ["write", "Write", "t"],
  ["eraser", "Eraser", "e"],
];
const QUIET_AFTER = 2600;

export class Pill {
  #quiet = 0;
  constructor(reader) {
    this.reader = reader;
    this.tools = new Map();
    const tools = TOOLS.map(([name, title, key]) => {
      const one = button({ icon: name, title: `${title} (${key})`, "aria-label": title, "aria-pressed": "false", onclick: () => reader.setTool(name) });
      this.tools.set(name, one);
      return one;
    });
    this.colors = el("div", { class: "group colors", role: "group", "aria-label": "Colour" }, COLORS.map((color, i) =>
      button({ class: "color", title: `${COLOR_NAMES[color]} (${i + 1})`, "aria-label": COLOR_NAMES[color], "data-color": color, onclick: () => reader.setColor(color) })
    ));
    this.widths = el("div", { class: "group widths", role: "group", "aria-label": "Width of the pencil" }, ["thin", "thick"].map((width) =>
      button({ class: `width ${width}`, title: width === "thin" ? "Thin line ([)" : "Thick line (])", "data-width": width, onclick: () => reader.setWidth(width) })
    ));
    this.element = el(
      "div",
      { id: "pill", role: "toolbar", "aria-label": "Tools" },
      el("div", { class: "group" }, tools),
      this.colors,
      this.widths,
      el(
        "div",
        { class: "group last" },
        (this.look = button({ text: "Aa", title: "How it looks (a)", class: "look", "aria-expanded": "false", onclick: () => this.toggleLook() })),
        (this.list = button({ icon: "list", title: "Contents and notes (l)", "aria-expanded": "false", onclick: () => reader.side.toggle() }))
      )
    );
    this.back = button({ icon: "back", id: "back", title: "Back to where I was", hidden: true, onclick: () => reader.back() });
    this.back.append(el("span"));
    this.panel = el("div", { id: "look", role: "dialog", "aria-label": "How it looks", hidden: true });
    this.ribbon = button({ icon: "bookmark", id: "ribbon", title: "Bookmark (b)", "aria-pressed": "false", onclick: () => reader.bookmark() });
    document.body.append(this.ribbon, this.back, this.panel, this.element);
    // A press on a control keeps the selection and the keyboard where they are.
    for (const element of [this.element, this.back, this.ribbon]) element.addEventListener("pointerdown", (event) => event.preventDefault());
    this.element.addEventListener("pointerenter", () => clearTimeout(this.#quiet));
    this.element.addEventListener("keydown", (event) => this.#arrows(event));
    this.panel.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        this.closeLook(true);
      }
    });
  }
  #arrows(event) {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    const all = Array.from(this.element.querySelectorAll("button")).filter((one) => one.offsetWidth);
    const at = all.indexOf(document.activeElement);
    all[(at + (event.key === "ArrowRight" ? 1 : -1) + all.length) % all.length]?.focus();
    event.preventDefault();
    event.stopPropagation();
  }
  show() {
    document.body.classList.add("tools");
    clearTimeout(this.#quiet);
    if (this.reader.tool === "read") this.#quiet = setTimeout(() => this.hide(), QUIET_AFTER);
  }
  /** Goes, unless it is needed: a tool is chosen, its popover is open, the pointer is on it. */
  hide() {
    if (this.reader.tool !== "read" || !this.panel.hidden || this.element.matches(":hover, :focus-within")) return;
    clearTimeout(this.#quiet);
    document.body.classList.remove("tools");
  }
  update() {
    const { tool, engine, marker, pencil } = this.reader;
    for (const [name, one] of this.tools) {
      one.setAttribute("aria-pressed", String(name === tool));
      // The pencil, the page to write on and the eraser are for pages that stand still.
      one.hidden = !engine?.still && name === "pencil";
    }
    const inks = tool === "pencil" || tool === "write";
    this.colors.hidden = tool === "read" || tool === "eraser";
    this.widths.hidden = tool !== "pencil";
    const now = inks ? pencil.color : marker;
    for (const one of this.colors.children) {
      const { color } = one.dataset;
      one.style.setProperty("--dot", inks ? INK[color] : MARKER[color]);
      one.setAttribute("aria-pressed", String(color === now));
    }
    for (const one of this.widths.children) one.setAttribute("aria-pressed", String(one.dataset.width === pencil.widthName));
  }
  updateBack(label) {
    this.back.hidden = !label;
    this.back.lastChild.textContent = label ? `Back to ${label}` : "";
  }
  toggleLook() {
    if (!this.panel.hidden) return this.closeLook(true);
    this.panel.hidden = false;
    this.look.setAttribute("aria-expanded", "true");
    this.fillLook();
    this.show();
    this.panel.querySelector("button")?.focus();
  }
  closeLook(refocus) {
    if (this.panel.hidden) return false;
    this.panel.hidden = true;
    this.look.setAttribute("aria-expanded", "false");
    if (refocus) this.reader.engine.focus();
    this.show();
    return true;
  }
  /** The settings that mean something in this book. */
  fillLook() {
    if (this.panel.hidden) return;
    const { reader } = this;
    const { settings, engine } = reader;
    const held = document.activeElement?.closest?.("#look") ? document.activeElement.getAttribute("aria-label") : null;
    const choice = (title, name, values) =>
      el("div", { class: "row" }, el("span", { text: title }), el("div", { class: "choice", role: "group", "aria-label": title }, values.map(([value, label]) =>
        button({ text: label, title: `${title}: ${label}`, "aria-pressed": String(settings[name] === value), onclick: () => reader.set({ [name]: value }) })
      )));
    const size = (title, value) =>
      el("div", { class: "row" }, el("span", { text: title }), el("div", { class: "size" },
        button({ text: "−", title: `${title}: smaller`, onclick: () => reader.zoom({ to: "out" }) }),
        el("output", { text: `${value} %` }),
        button({ text: "+", title: `${title}: larger`, onclick: () => reader.zoom({ to: "in" }) })
      ));
    const rows = [];
    if (engine.still) {
      rows.push(size("Zoom", engine.percent));
      rows.push(choice("Fit", "zoom", [["auto", engine.kind === "pdf" ? "Comfortable" : "Page"], ["width", "Width"], ...(engine.kind === "pdf" ? [["page", "Page"]] : [])]));
      if (engine.kind !== "pdf") rows.push(choice("Pages", "columns", [[1, "One"], [2, "Two"]]));
      rows.push(choice("At night", "dim", [[true, "Dim the pages"], [false, "As they are"]]));
    } else {
      rows.push(size("Text", settings.size));
      rows.push(choice("Font", "font", [["book", "The book's"], ["charter", "Charter"], ["system", "System"]]));
      rows.push(choice("Lines", "line", [[null, "The book's"], [1.35, "Close"], [1.55, "Normal"], [1.8, "Wide"]]));
      rows.push(choice("Reading", "flow", [["pages", "Pages"], ["scroll", "Scroll"]]));
      if (settings.flow === "pages") rows.push(choice("Columns", "columns", [[1, "One"], [2, "Two"]]));
    }
    this.panel.replaceChildren(...rows);
    if (held) Array.from(this.panel.querySelectorAll("button")).find((one) => one.getAttribute("aria-label") === held)?.focus();
  }
}
