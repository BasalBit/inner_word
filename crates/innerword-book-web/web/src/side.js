// The list at the side: the contents, the notes and the bookmarks, in three tabs. It is closed
// to begin with, and the keyboard walks it with the arrows.

import { INK, NIGHT_INK } from "./colors.js";
import { button, el, icon } from "./dom.js";

export const TABS = ["contents", "notes", "bookmarks"];
const TITLES = { contents: "Contents", notes: "Notes", bookmarks: "Bookmarks" };
const EMPTY = {
  contents: "This book has no table of contents.",
  notes: "Marked words, drawings and notes you write are listed here.",
  bookmarks: "No bookmarks yet. The ribbon at the top right keeps the page you are on.",
};

export class Side {
  constructor(reader) {
    this.reader = reader;
    this.tab = null;
    this.tabs = TABS.map((name) => button({ text: TITLES[name], title: TITLES[name], role: "tab", "data-tab": name, onclick: () => this.open(name) }));
    this.list = el("div", { class: "list", role: "listbox" });
    this.element = el(
      "aside",
      { id: "side", hidden: true, "aria-label": "Contents and notes" },
      el("header", {}, el("div", { class: "choice", role: "tablist" }, this.tabs), button({ icon: "close", title: "Close", class: "close", onclick: () => this.close(true) })),
      this.list
    );
    this.element.addEventListener("keydown", (event) => this.#key(event));
    document.body.prepend(this.element);
  }
  toggle() {
    if (this.tab) this.close(true);
    else this.open(this.last ?? (this.reader.engine.contents().length ? "contents" : "notes"));
  }
  open(tab, focus = true) {
    this.tab = this.last = tab;
    this.element.hidden = false;
    document.body.classList.add("side");
    this.reader.pill.list.setAttribute("aria-expanded", "true");
    for (const one of this.tabs) one.setAttribute("aria-pressed", String(one.dataset.tab === tab));
    this.fill();
    const now = this.list.querySelector(".now") ?? this.list.querySelector("[role=option]");
    now?.scrollIntoView({ block: "center" });
    if (focus) (now ?? this.tabs[TABS.indexOf(tab)]).focus({ preventScroll: true });
    this.reader.statusChanged();
  }
  close(refocus) {
    if (!this.tab) return false;
    this.tab = null;
    this.element.hidden = true;
    document.body.classList.remove("side");
    this.reader.pill.list.setAttribute("aria-expanded", "false");
    if (refocus) this.reader.engine.focus();
    this.reader.statusChanged();
    return true;
  }
  #item({ main, sub, mark, depth = 0, now, go, note }) {
    const item = el("div", { role: "option", tabindex: "-1", class: `item${now ? " now" : ""}`, onclick: go }, mark, el("div", { class: "words" }, el("div", { class: "main", text: main }), sub ? el("div", { class: "sub", text: sub }) : null));
    if (depth) item.style.paddingLeft = `${12 + depth * 14}px`;
    item.go = go;
    item.note = note;
    if (note) item.append(button({ icon: "bin", title: "Delete", class: "bin", tabindex: "-1", onclick: (event) => (event.stopPropagation(), this.#remove(item)) }));
    return item;
  }
  /** Lists what the tab holds now. */
  fill() {
    if (!this.tab) return;
    const { engine, notes, theme } = this.reader;
    const at = Array.from(this.list.children).indexOf(document.activeElement);
    const { scrollTop } = this.list;
    let items = [];
    if (this.tab === "contents") {
      const chapter = engine.chapter();
      items = engine.contents().map((item, i) => this.#item({ main: item.label, sub: null, depth: item.depth, now: i === chapter, go: () => item.go() }));
      items.forEach((item, i) => {
        const { page } = engine.contents()[i];
        if (page !== null && page !== undefined) item.append(el("span", { class: "page", text: String(page + 1) }));
      });
    } else if (this.tab === "bookmarks") {
      items = notes.of((note) => note.kind === "bookmark").map((note) => this.#item({ main: note.quote || engine.whereIs(note), sub: note.quote ? engine.whereIs(note) : null, mark: icon("bookmark"), go: () => this.reader.gotoNote(note.uid), note: [note.uid] }));
    } else {
      const inks = theme === "night" ? NIGHT_INK : INK;
      const mark = (color) => {
        const line = el("i", { class: "line" });
        line.style.background = inks[color];
        return line;
      };
      const drawn = new Map(); // page -> its strokes: one line of the list
      for (const note of notes.of((note) => note.kind !== "bookmark")) {
        if (note.kind === "ink") {
          const page = drawn.get(note.place.page);
          if (page) {
            page.note.push(note.uid);
            continue;
          }
          const one = { main: "", sub: engine.whereIs(note), mark: mark(note.data.color), go: () => this.reader.gotoNote(note.uid), note: [note.uid] };
          drawn.set(note.place.page, one);
          items.push(one);
        } else {
          items.push({ main: note.text || note.quote, sub: [note.text && note.quote ? `“${note.quote}”` : null, engine.whereIs(note)].filter(Boolean).join(" · "), mark: mark(note.data.color), go: () => this.reader.gotoNote(note.uid), note: [note.uid] });
        }
      }
      for (const one of drawn.values()) one.main = one.note.length === 1 ? "Drawing, 1 line" : `Drawing, ${one.note.length} lines`;
      items = items.map((item) => this.#item(item));
    }
    if (!items.length) items = [el("p", { class: "empty", text: EMPTY[this.tab] })];
    this.list.replaceChildren(...items);
    this.list.scrollTop = scrollTop;
    if (at >= 0) (this.list.children[Math.min(at, items.length - 1)] ?? this.list).focus?.({ preventScroll: true });
  }
  /** The reader went on: the chapter they are in now is the marked one. */
  follow() {
    const chapter = this.reader.engine.chapter();
    Array.from(this.list.children).forEach((item, i) => item.classList.toggle("now", i === chapter));
  }
  #remove(item) {
    this.reader.notes.remove(...item.note);
  }
  #key(event) {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const items = Array.from(this.list.querySelectorAll("[role=option]"));
    const at = items.indexOf(document.activeElement);
    const to = (i) => {
      const item = items[Math.min(items.length - 1, Math.max(0, i))];
      item?.focus({ preventScroll: true });
      item?.scrollIntoView({ block: "nearest" });
    };
    const keys = {
      ArrowDown: () => to(at + 1),
      ArrowUp: () => to(at - 1),
      Home: () => to(0),
      End: () => to(items.length - 1),
      PageDown: () => to(at + 10),
      PageUp: () => to(at - 10),
      ArrowRight: () => this.open(TABS[(TABS.indexOf(this.tab) + 1) % TABS.length]),
      ArrowLeft: () => this.open(TABS[(TABS.indexOf(this.tab) + TABS.length - 1) % TABS.length]),
      Enter: () => items[at]?.go(),
      Backspace: () => items[at]?.note && this.#remove(items[at]),
      Delete: () => items[at]?.note && this.#remove(items[at]),
      Escape: () => this.close(true),
      l: () => this.close(true),
    };
    if (!Object.hasOwn(keys, event.key) || (event.key === "Enter" && at < 0)) {
      if (event.key !== "Tab" && event.key !== "Enter" && event.key !== " ") this.reader.key(event);
      event.stopPropagation();
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    keys[event.key]();
  }
}
