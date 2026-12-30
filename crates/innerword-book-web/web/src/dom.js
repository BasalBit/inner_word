// Small helpers to make elements.

const SVG = "http://www.w3.org/2000/svg";

function fill(element, attributes, children) {
  for (const [name, value] of Object.entries(attributes ?? {})) {
    if (value === undefined || value === null || value === false) continue;
    if (name.startsWith("on")) element.addEventListener(name.slice(2), value);
    else if (name === "text") element.textContent = value;
    else element.setAttribute(name, value === true ? "" : String(value));
  }
  element.append(...children.flat().filter(Boolean));
  return element;
}

export const el = (tag, attributes, ...children) => fill(document.createElement(tag), attributes, children);
export const svg = (tag, attributes, ...children) => fill(document.createElementNS(SVG, tag), attributes, children);

const ICONS = {
  read: "M4 2.8v10.4l2.9-2.7 1.8 3.7 1.7-.8-1.8-3.6 4-.3z",
  pencil: "M3 13l.7-3L10.9 2.800a1 1 0 0 1 1.400 0l.9.9a1 1 0 0 1 0 1.400L6 12.300zM9.700 4l2.300 2.300",
  highlighter: "M6.200 10.800L4.800 9.400l5.900-6.300a1 1 0 0 1 1.400 0l1 1a1 1 0 0 1 0 1.400zM4.800 9.400L4 12l2.200-1.200M2.500 14h7",
  write: "M3.500 5V3.300h9V5M8 3.300v9.400M6.200 12.700h3.600",
  eraser: "M6.300 13L3 9.700a1 1 0 0 1 0-1.400l5.300-5.300a1 1 0 0 1 1.400 0L13 6.300a1 1 0 0 1 0 1.400L7.700 13zM5.700 5.600l4.700 4.700M6.300 13H13",
  list: "M2.500 4h.01M2.500 8h.01M2.500 12h.01M5.500 4h8M5.500 8h8M5.500 12h8",
  bookmark: "M4.500 2.500h7v11L8 10.700 4.500 13.500z",
  note: "M3 3.500h10v7H8.500L5.700 13v-2.500H3z",
  bin: "M3 4.500h10M6.500 4.500V3h3v1.500M4.300 4.500l.6 8.500h6.200l.6-8.500M6.800 7v3.700M9.200 7v3.700",
  back: "M6.500 4L2.800 7.700l3.700 3.700M3 7.700h6.700a3 3 0 0 1 0 6",
  underline: "M4.800 3v4.300a3.200 3.200 0 0 0 6.400 0V3M4 13h8",
  close: "M4 4l8 8M12 4l-8 8",
};

export const icon = (name) =>
  svg("svg", { viewBox: "0 0 16 16", width: 16, height: 16, fill: "none", stroke: "currentColor", "stroke-width": 1.3, "stroke-linecap": "round", "stroke-linejoin": "round", "aria-hidden": "true" }, svg("path", { d: ICONS[name] }));

/** A button with an icon or a word; `title` is what it does, and its key where it has one. */
export const button = ({ icon: name, text, title, ...attributes }) =>
  el("button", { type: "button", title, "aria-label": title, ...attributes }, name ? icon(name) : null, text ?? null);
