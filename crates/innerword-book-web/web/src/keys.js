// The keys the reader acts on by itself, when the keyboard is on the book. They are listed in
// keys.json, which the Rust side holds against its own list (../../src/keys.rs). No key with
// cmd, ctrl or option is ever one of them: those are the app's.

import KEYS from "./keys.json";

const NAMES = { ArrowRight: "right", ArrowLeft: "left", ArrowUp: "up", ArrowDown: "down", " ": "space", PageDown: "pagedown", PageUp: "pageup", Home: "home", End: "end", Escape: "escape", Enter: "enter", Backspace: "backspace", Delete: "delete" };
/** What a keyboard says for a key with shift, or for plus wherever it is. */
const SHIFTED = { "?": "shift-/", "+": "=" };

const DOES = new Map(KEYS.flatMap(({ keys, does }) => keys.map((key) => [key, does])));

/** What the key of `event` does, or undefined. */
export function doing(event) {
  if (event.metaKey || event.ctrlKey || event.altKey || event.isComposing) return undefined;
  const name = NAMES[event.key];
  if (name) return DOES.get(event.shiftKey ? `shift-${name}` : name);
  return DOES.get(SHIFTED[event.key] ?? event.key);
}

/** Whether what has the keyboard is written in. */
export function typing(target) {
  return Boolean(target?.closest?.("input, textarea, select, [contenteditable]"));
}
