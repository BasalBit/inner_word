// The file of a book, read in ranges: what pdf.js, zip.js and the Kindle reader take for a
// `Blob` although the file is never whole in memory (a comic can have hundreds of MB).

/** What one request asks for, and what is kept of the file. */
const BLOCK = 256 * 1024;
const KEPT_BLOCKS = 24;
/** The most one answer of the app holds (MAX_PART_BYTES in innerword-web is 8 MB). */
const LARGEST_REQUEST = 4 * 1024 * 1024;

/** How many requests are under way at once. pdf.js looks for the last page of a long book at the
 * opening and asks for hundreds of stretches in one moment: each would hold a thread of the app. */
const AT_ONCE = 4;

export class UnreadableError extends Error {}

const waiting = []; // {from, go}
let underWay = 0;
let last = 0;
/** Runs `ask` when it is its turn: the stretch that follows the one before goes first, because
 * the app reads the file in pieces of 8 MB and keeps two. */
async function inTurn(from, ask) {
  if (underWay >= AT_ONCE) await new Promise((go) => waiting.push({ from, go }));
  else underWay++;
  last = from;
  try {
    return await ask();
  } finally {
    const on = waiting.filter((other) => other.from >= last);
    const next = (on.length ? on : waiting).reduce((a, b) => (!a || b.from < a.from ? b : a), null);
    if (next) {
      waiting.splice(waiting.indexOf(next), 1);
      next.go();
    } else underWay--;
  }
}

/** The bytes from `from` to `to` (not included) of `url`. */
export async function readRange(url, from, to) {
  const out = new Uint8Array(to - from);
  let at = from;
  while (at < to) {
    const end = Math.min(to, at + LARGEST_REQUEST) - 1;
    const part = await inTurn(at, async () => {
      const response = await fetch(url, { headers: { Range: `bytes=${at}-${end}` } });
      if (response.status !== 206) throw new UnreadableError(`the book's file answered ${response.status}`);
      return new Uint8Array(await response.arrayBuffer());
    });
    if (!part.length || at + part.length > to) throw new UnreadableError("the book's file is not as long as it should be");
    out.set(part, at - from);
    at += part.length;
  }
  return out;
}

class Blocks {
  #kept = new Map(); // number of the block -> promise of its bytes, the last used last
  constructor(url, size) {
    this.url = url;
    this.size = size;
  }
  #block(number) {
    let block = this.#kept.get(number);
    if (block) this.#kept.delete(number);
    else {
      block = readRange(this.url, number * BLOCK, Math.min(this.size, (number + 1) * BLOCK));
      block.catch(() => this.#kept.delete(number));
    }
    this.#kept.set(number, block);
    if (this.#kept.size > KEPT_BLOCKS) this.#kept.delete(this.#kept.keys().next().value);
    return block;
  }
  async read(from, to) {
    // A long stretch (a picture of a comic) goes past the blocks: it is read once.
    if (to - from > BLOCK) return readRange(this.url, from, to);
    const out = new Uint8Array(to - from);
    for (let number = Math.floor(from / BLOCK); number * BLOCK < to; number++) {
      const start = number * BLOCK;
      const block = await this.#block(number);
      const a = Math.max(from, start);
      const b = Math.min(to, start + block.length);
      out.set(block.subarray(a - start, b - start), a - from);
    }
    return out;
  }
}

/** A stretch of the file, with the methods of a `Blob` that its readers use. */
export class BookFile {
  #blocks;
  #from;
  #to;
  constructor(blocks, from, to, type, name) {
    this.#blocks = blocks;
    this.#from = from;
    this.#to = to;
    this.type = type;
    this.name = name;
  }
  static of(url, size, type, name) {
    return new BookFile(new Blocks(url, size), 0, size, type, name);
  }
  get size() {
    return this.#to - this.#from;
  }
  slice(start = 0, end = this.size, type = "") {
    const at = (x) => (x < 0 ? Math.max(0, this.size + x) : Math.min(this.size, x));
    const from = at(start);
    const to = Math.max(from, at(end));
    return new BookFile(this.#blocks, this.#from + from, this.#from + to, type, this.name);
  }
  async bytes() {
    return this.#blocks.read(this.#from, this.#to);
  }
  async arrayBuffer() {
    return (await this.bytes()).buffer;
  }
  async text() {
    return new TextDecoder().decode(await this.bytes());
  }
  stream() {
    let at = 0;
    return new ReadableStream({
      pull: async (controller) => {
        const next = Math.min(this.size, at + LARGEST_REQUEST);
        if (at >= next) return controller.close();
        controller.enqueue(await this.slice(at, next).bytes());
        at = next;
      },
    });
  }
}
