// The notes of the open book and their undo. Every change of a note goes through `change`: it is
// posted to the app the moment it is made, and one gesture of the reader is one step to undo.

import { post } from "./bridge.js";

const STEPS_KEPT = 300;

/** 32 lowercase hex digits. */
export function newUid() {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

export class Notes {
  #notes = new Map();
  #undo = [];
  #redo = [];
  #drafted = new Map(); // uid -> what was posted of a note that is still being written
  /** `changed(uids)`: called after every change with the notes that are another now. */
  constructor(notes, nextRev, changed) {
    for (const note of notes) this.#notes.set(note.uid, note);
    this.nextRev = nextRev;
    this.changed = changed;
  }
  get(uid) {
    return this.#notes.get(uid);
  }
  /** Every note, in the book's order. */
  all() {
    return Array.from(this.#notes.values()).sort((a, b) => a.sort - b.sort || (a.uid < b.uid ? -1 : 1));
  }
  of(test) {
    return this.all().filter(test);
  }
  get canUndo() {
    return this.#undo.length > 0;
  }
  get canRedo() {
    return this.#redo.length > 0;
  }
  /** Makes each `[uid, note]` what is said (`null`: the note goes), as one step to undo. */
  change(changes) {
    const step = [];
    for (const [uid, after] of changes) {
      const before = this.#notes.get(uid) ?? null;
      if (!same(before, after)) step.push({ uid, before, after });
    }
    if (!step.length) return false;
    this.#undo.push(step);
    if (this.#undo.length > STEPS_KEPT) this.#undo.shift();
    this.#redo = [];
    this.#make(step, "after");
    return true;
  }
  put(note) {
    return this.change([[note.uid, note]]);
  }
  remove(...uids) {
    return this.change(uids.map((uid) => [uid, null]));
  }
  undo() {
    return this.#again(this.#undo, this.#redo, "before");
  }
  redo() {
    return this.#again(this.#redo, this.#undo, "after");
  }
  #again(from, to, side) {
    const step = from.pop();
    if (!step) return null;
    to.push(step);
    this.#make(step, side);
    return step.map(({ uid }) => uid);
  }
  /** Tells the app of a note as it is while it is written, so that a page that goes down takes
   * no words with it. It is no step to undo: that is the note when it is finished. */
  draft(note) {
    if (same(this.#drafted.get(note.uid) ?? this.#notes.get(note.uid), note)) return;
    this.#drafted.set(note.uid, note);
    post({ kind: "note", rev: this.nextRev(), note });
  }
  /** The note is not written in any more: the app has it as it is here, or not at all. */
  drafted(uid) {
    const draft = this.#drafted.get(uid);
    const note = this.#notes.get(uid);
    this.#drafted.delete(uid);
    if (!draft || same(draft, note)) return;
    if (note) post({ kind: "note", rev: this.nextRev(), note });
    else post({ kind: "note_gone", rev: this.nextRev(), uid });
  }
  #make(step, side) {
    for (const change of step) {
      const note = change[side];
      this.#drafted.delete(change.uid);
      if (note) {
        this.#notes.set(change.uid, note);
        post({ kind: "note", rev: this.nextRev(), note });
      } else {
        this.#notes.delete(change.uid);
        post({ kind: "note_gone", rev: this.nextRev(), uid: change.uid });
      }
    }
    this.changed(step.map(({ uid }) => uid));
  }
}
