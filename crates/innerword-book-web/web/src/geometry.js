// The shapes of notes, in shares of a page (0 to 1 across and down).

export const clamp = (x, least = 0, most = 1) => Math.min(most, Math.max(least, x));

/** Five places after the point: a hundred-thousandth of a page, as the library keeps it. */
export const short = (x) => Math.round(x * 1e5) / 1e5;

/** A selection's rectangles as one box a line: the rectangles of the words of a line are put
 * together where they stand on one line and next to each other (a gap wider than two and a half
 * line heights is the space between two columns). `rects` have left, top, right, bottom. */
export function lines(rects) {
  const out = [];
  for (const { left, top, right, bottom } of rects) {
    if (right - left < 0.5 || bottom - top < 0.5) continue;
    const height = bottom - top;
    const line = out.find((line) => {
      const shared = Math.min(line.bottom, bottom) - Math.max(line.top, top);
      const smaller = Math.min(line.bottom - line.top, height);
      const gap = Math.max(left - line.right, line.left - right);
      return shared > smaller * 0.5 && gap < Math.max(height, line.bottom - line.top) * 2.5;
    });
    if (!line) out.push({ left, top, right, bottom });
    else {
      line.left = Math.min(line.left, left);
      line.right = Math.max(line.right, right);
      line.top = Math.min(line.top, top);
      line.bottom = Math.max(line.bottom, bottom);
    }
  }
  return out;
}

/** Calls `take(part)` with a range of each stretch of text in `range`, one a text node. (A range's
 * own rectangles have those of every whole paragraph in it too, words or not.) */
export function texts(range, take) {
  const root = range.commonAncestorContainer;
  const doc = root.ownerDocument;
  const one = (node) => {
    if (!range.intersectsNode(node)) return;
    const part = doc.createRange();
    part.setStart(node, node === range.startContainer ? range.startOffset : 0);
    part.setEnd(node, node === range.endContainer ? range.endOffset : node.length);
    if (!part.collapsed) take(part);
  };
  if (root.nodeType === Node.TEXT_NODE) return one(root);
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) one(walker.currentNode);
}

/** The rectangles of the words of `range`, or its own where it has none (a picture). */
export function textRects(range) {
  const rects = [];
  texts(range, (part) => {
    if (/\S/.test(part.toString())) rects.push(...part.getClientRects());
  });
  return rects.length ? rects : Array.from(range.getClientRects());
}

/** The words of a selection as one line: a word broken at the end of a line is put together. */
export function oneLine(text) {
  return text
    .replace(/\u00ad/g, "")
    .replace(/(\p{Ll})-\s*\n\s*(\p{Ll})/gu, "$1$2")
    .replace(/\s+/g, " ")
    .trim();
}

/** How far the point `x`, `y` is from the stroke through `points`, all in page widths
 * (`ratio`: the page's height by its width). */
export function distanceToStroke(points, x, y, ratio) {
  const py = y * ratio;
  let nearest = Infinity;
  for (let i = 0; i < points.length; i++) {
    const [ax, ay] = points[Math.max(0, i - 1)];
    const [bx, by] = points[i];
    const dx = bx - ax;
    const dy = (by - ay) * ratio;
    const length = dx * dx + dy * dy;
    const t = length ? clamp(((x - ax) * dx + (py - ay * ratio) * dy) / length) : 0;
    nearest = Math.min(nearest, Math.hypot(x - ax - t * dx, py - ay * ratio - t * dy));
  }
  return nearest;
}

/** The width of the line where it was pressed `p` hard: a mouse and a trackpad say a half. */
const pressed = (width, p) => width * (0.45 + 1.1 * p);

/**
 * A stroke as curves: `[{d, width}]`, SVG path data of a page `w` wide and `h` high. The line goes
 * through the middle between every two points, so it is smooth and never leaves the hand by more
 * than half a step; its last piece ends at the last point. Pieces pressed about as hard are one
 * path.
 */
export function strokePaths(points, width, w, h) {
  const at = ([x, y]) => [x * w, y * h];
  const text = (x) => String(Math.round(x * 100) / 100);
  const pair = ([x, y]) => `${text(x)} ${text(y)}`;
  if (points.length === 1) {
    const [x, y] = at(points[0]);
    return [{ d: `M${pair([x, y])}l0.01 0`, width: pressed(width, points[0][2]) * w }];
  }
  const out = [];
  const step = (p) => Math.round(p * 12) / 12;
  let from = at(points[0]);
  let current = null;
  for (let i = 1; i < points.length; i++) {
    const control = at(points[i - 1]);
    const next = at(points[i]);
    const to = i === points.length - 1 ? next : [(control[0] + next[0]) / 2, (control[1] + next[1]) / 2];
    const p = step((points[i - 1][2] + points[i][2]) / 2);
    if (!current || current.p !== p) {
      current = { p, d: `M${pair(from)}`, width: pressed(width, p) * w };
      out.push(current);
    }
    current.d += `Q${pair(control)} ${pair(to)}`;
    from = to;
  }
  return out;
}

/** The points of a stroke with those left out that say nothing: nearer to the line between
 * their neighbours than `tolerance` (in page widths). The curve goes the same way. */
export function thin(points, ratio, tolerance) {
  if (points.length < 3) return points;
  const kept = new Uint8Array(points.length);
  kept[0] = kept[points.length - 1] = 1;
  const stack = [[0, points.length - 1]];
  while (stack.length) {
    const [a, b] = stack.pop();
    let worst = tolerance;
    let at = -1;
    for (let i = a + 1; i < b; i++) {
      const pressure = Math.abs(points[i][2] - (points[a][2] + points[b][2]) / 2) > 0.12;
      const away = distanceToStroke([points[a], points[b]], points[i][0], points[i][1], ratio) * (pressure ? 4 : 1);
      if (away > worst) {
        worst = away;
        at = i;
      }
    }
    // A curve drawn through too few points cuts its corners: a stretch is at most 12 points.
    if (at < 0 && b - a > 12) at = (a + b) >> 1;
    if (at > 0) {
      kept[at] = 1;
      stack.push([a, at], [at, b]);
    }
  }
  return points.filter((_, i) => kept[i]);
}
