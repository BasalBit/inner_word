// What opens beside words: the bubble over a selection or a mark (colours, underline, a note,
// delete) and the card a note about words is written in.

import { COLOR_NAMES, COLORS, INK, MARKER } from "./colors.js";
import { button, el } from "./dom.js";

const GAP = 8;
/** What is typed is told to the app this long after it was, and every so often while the reader
 * types on. */
export const DRAFT_AFTER = 800;

/** Puts `element` under `rect`, so that the words it is about stay in sight, or above it where
 * there is no room, inside the window. */
function put(element, rect) {
  const { offsetWidth: w, offsetHeight: h } = element;
  const x = Math.min(window.innerWidth - w - GAP, Math.max(GAP, (rect.left + rect.right) / 2 - w / 2));
  const under = rect.bottom + GAP;
  const y = under + h + GAP <= window.innerHeight ? under : Math.min(rect.top - h - GAP, window.innerHeight - h - GAP);
  element.style.left = `${Math.round(x)}px`;
  element.style.top = `${Math.round(Math.max(GAP, y))}px`;
}

export class Beside {
  #open = null; // {words} or {note}
  #draft = 0;
  constructor(reader) {
    this.reader = reader;
    this.bubble = el("div", { id: "bubble", role: "toolbar", "aria-label": "Mark", hidden: true });
    this.bubble.addEventListener("pointerdown", (event) => event.preventDefault());
    this.quote = el("p", { class: "quote" });
    this.field = el("textarea", { rows: "4", placeholder: "Your note", "aria-label": "Your note", spellcheck: "true" });
    this.card = el(
      "div",
      { id: "card", role: "dialog", "aria-label": "Note", hidden: true },
      this.quote,
      this.field,
      el(
        "div",
        { class: "foot" },
        (this.colors = el("div", { class: "colors" })),
        (this.bin = button({ text: "Delete", title: "Delete note", class: "quiet", onclick: () => this.#delete() })),
        button({ text: "Done", title: "Done", class: "done", onclick: () => this.closeCard(true) })
      )
    );
    this.card.addEventListener("keydown", (event) => {
      if (event.key === "Escape") this.closeCard(true);
      event.stopPropagation();
    });
    this.card.addEventListener("focusout", (event) => {
      if (event.relatedTarget && !this.card.contains(event.relatedTarget)) this.closeCard(false);
    });
    this.field.addEventListener("input", () => {
      this.#draft ||= setTimeout(() => {
        this.#draft = 0;
        const text = this.#text();
        if (this.note && text) this.reader.notes.draft({ ...(this.reader.notes.get(this.note.uid) ?? this.note), text });
      }, DRAFT_AFTER);
    });
    document.body.append(this.bubble, this.card);
  }
  get editing() {
    return !this.card.hidden;
  }
  // ----- the bubble
  forWords(words) {
    this.#fill({
      color: null,
      choose: (color) => this.reader.markWords(words, "highlight", color),
      underline: () => this.reader.markWords(words, "underline"),
      note: () => this.reader.noteOnWords(words),
    }, words.rect);
    this.#open = { words };
  }
  forNote(note, rect) {
    const { reader } = this;
    this.#fill({
      color: note.data.color,
      inks: note.kind === "ink",
      choose: (color) => {
        const now = reader.notes.get(note.uid);
        if (now) reader.notes.put({ ...now, data: { ...now.data, color } });
        if (note.kind !== "ink") reader.setMarker(color);
        this.closeBubble();
      },
      note: note.kind === "ink" ? null : () => this.write(reader.notes.get(note.uid) ?? note, rect),
      remove: () => {
        reader.notes.remove(note.uid);
        this.closeBubble();
      },
    }, rect);
    this.#open = { note };
  }
  #fill({ color, choose, underline, note, remove, inks }, rect) {
    this.closeCard(false);
    this.bubble.replaceChildren(
      ...COLORS.map((name) => {
        const one = button({ class: "color", title: COLOR_NAMES[name], "aria-pressed": String(name === color), onclick: () => choose(name) });
        one.style.setProperty("--dot", inks ? INK[name] : MARKER[name]);
        return one;
      }),
      el("i", { class: "rule" }),
      ...(underline ? [button({ icon: "underline", title: "Underline", onclick: underline })] : []),
      ...(note ? [button({ icon: "note", title: "Note", onclick: note })] : []),
      ...(remove ? [button({ icon: "bin", title: "Delete mark", onclick: remove })] : [])
    );
    this.bubble.hidden = false;
    put(this.bubble, rect);
  }
  closeBubble() {
    if (this.bubble.hidden) return false;
    this.bubble.hidden = true;
    this.#open = null;
    return true;
  }
  // ----- the card
  write(note, rect) {
    this.closeBubble();
    this.closeCard(false);
    this.note = note;
    this.quote.textContent = note.quote;
    this.quote.hidden = !note.quote;
    this.field.value = note.text;
    this.bin.hidden = !this.reader.notes.get(note.uid);
    this.#colors();
    this.card.hidden = false;
    put(this.card, rect ?? { left: window.innerWidth / 2, right: window.innerWidth / 2, top: window.innerHeight * 0.4, bottom: window.innerHeight * 0.4 });
    this.field.focus({ preventScroll: true });
    this.field.setSelectionRange(this.field.value.length, this.field.value.length);
    this.reader.statusChanged();
  }
  #colors() {
    const { note } = this;
    const dots = note.kind === "text" ? INK : MARKER;
    this.colors.replaceChildren(
      ...COLORS.map((name) => {
        const one = button({ class: "color", title: COLOR_NAMES[name], "aria-pressed": String(name === note.data.color), onclick: () => this.#recolor(name) });
        one.style.setProperty("--dot", dots[name]);
        return one;
      })
    );
  }
  #recolor(color) {
    const { notes } = this.reader;
    const colored = (note) => ({ ...note, data: { ...note.data, color } });
    this.note = colored(this.note);
    const known = notes.get(this.note.uid);
    if (known) notes.put(colored(known));
    this.#colors();
    this.field.focus({ preventScroll: true });
  }
  #text() {
    return this.field.value.replace(/\r/g, "").trimEnd().slice(0, 100_000);
  }
  /** The card is closed: what was told of its note while it was written is made good. */
  #written(uid) {
    clearTimeout(this.#draft);
    this.#draft = 0;
    this.reader.notes.drafted(uid);
  }
  /** Closes the card and keeps what was typed. Answers whether it was open. */
  closeCard(refocus) {
    if (this.card.hidden) return false;
    this.card.hidden = true;
    const { notes } = this.reader;
    const { note } = this;
    const text = this.#text();
    this.note = null;
    const known = notes.get(note.uid);
    if (text !== (known ?? note).text || (!known && (text || note.kind !== "text"))) {
      // A note that is nothing but its words goes with them; marked words stay marked.
      if (!text && note.kind === "text") notes.remove(note.uid);
      else notes.put({ ...(known ?? note), text });
    }
    this.#written(note.uid);
    if (refocus) this.reader.engine.focus();
    this.reader.statusChanged();
    return true;
  }
  #delete() {
    const { note } = this;
    this.field.value = note.text;
    this.card.hidden = true;
    this.note = null;
    this.reader.notes.remove(note.uid);
    this.#written(note.uid);
    this.reader.engine.focus();
    this.reader.statusChanged();
  }
}
