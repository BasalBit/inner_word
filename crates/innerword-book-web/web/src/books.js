// Every format but PDF, opened by foliate-js as one kind of book: sections with documents,
// contents, places as CFIs. The file is read in ranges, and every section is cleaned on its way
// (clean.js), whatever the format.

import { cleanDocument, cleanText } from "./clean.js";
import { sha1 } from "./sha1.js";

const PICTURES = /\.(jpe?g|png|gif|bmp|webp|svg|avif|jxl)$/i;
/** Pages of a comic that stay ready around the one that is shown. */
const NEAR = 3;

/** An archive read in ranges: its directory first, then each file as it is asked for. */
async function archive(file) {
  const { configure, ZipReader, BlobReader, TextWriter, BlobWriter } = await import("../vendor/foliate-js/vendor/zip.js");
  configure({ useWebWorkers: false });
  const entries = (await new ZipReader(new BlobReader(file)).getEntries()).filter((entry) => !entry.directory);
  const named = new Map(entries.map((entry) => [entry.filename, entry]));
  return {
    entries,
    loadText: (name) => named.get(name)?.getData(new TextWriter()) ?? null,
    loadBlob: (name, type) => named.get(name)?.getData(new BlobWriter(type)) ?? null,
    getSize: (name) => named.get(name)?.uncompressedSize ?? 0,
  };
}

/** A comic: the pictures of an archive in the order of their names, a page each. */
function comic({ entries, loadBlob, getSize }) {
  const names = entries
    .map((entry) => entry.filename)
    .filter((name) => PICTURES.test(name) && !/(^|\/)(\.|__MACOSX\/)/.test(name))
    .sort(new Intl.Collator("en", { numeric: true }).compare);
  if (!names.length) throw new Error("there is no picture in this archive");
  const sections = names.map((name) => {
    let picture;
    return {
      id: name,
      size: getSize(name),
      async load() {
        const type = /\.svg$/i.test(name) ? "image/svg+xml" : "";
        picture = URL.createObjectURL(await loadBlob(name, type));
        // As a picture nothing in an SVG runs.
        const page = `<!DOCTYPE html><html><head><meta charset="utf-8"></head><body style="margin:0"><img alt="" style="display:block" src="${picture}"></body></html>`;
        return URL.createObjectURL(new Blob([page], { type: "text/html" }));
      },
      unload: () => URL.revokeObjectURL(picture),
    };
  });
  const index = (href) => sections.findIndex((section) => section.id === href);
  return {
    metadata: {},
    sections,
    toc: [],
    rendition: { layout: "pre-paginated" },
    resolveHref: (href) => ({ index: index(href) }),
    splitTOCHref: (href) => [href, null],
    getTOCFragment: (doc) => doc.documentElement,
  };
}

/** Makes `section` hand out cleaned documents: its `load` a `blob:` of its own, kept until
 * `unload`, its `createDocument` (what a find reads) the same tree the frame shows, so that a
 * place found in the one is there in the other. */
function clean(section) {
  const { load, unload, createDocument } = section;
  let made = null;
  if (load) {
    section.load = () => {
      made ??= (async () => {
        const from = await load();
        const blob = await (await fetch(from)).blob();
        const { text, type } = cleanText(await blob.text(), blob.type);
        return URL.createObjectURL(new Blob([text], { type }));
      })();
      made.catch(() => (made = null));
      return made;
    };
    section.unload = () => {
      const old = made;
      made = null;
      old?.then((url) => URL.revokeObjectURL(url), () => {});
      if (old) unload?.();
    };
  }
  if (createDocument) section.createDocument = async () => cleanDocument(await createDocument());
}

/** A Kindle book says at its beginning where each of its records begins. One that was cut off
 * would be shown as far as it goes, or empty, as if that were the book. */
async function isWhole(file) {
  const head = new DataView(await file.slice(0, 78).arrayBuffer());
  const records = head.getUint16(76);
  const last = new DataView(await file.slice(78 + 8 * (records - 1), 78 + 8 * records).arrayBuffer());
  if (!records || last.getUint32(0) >= file.size) throw new Error("the end of the file is missing");
}

/** Opens `file` (bytes.js) of `kind` as foliate's book. */
export async function makeBook(file, kind) {
  let book;
  if (kind === "epub") {
    const { EPUB } = await import("../vendor/foliate-js/epub.js");
    book = await new EPUB({ ...(await archive(file)), sha1: async (text) => sha1(text) }).init();
  } else if (kind === "cbz") book = comic(await archive(file));
  else if (kind === "fb2" || kind === "fbz") {
    const { makeFB2 } = await import("../vendor/foliate-js/fb2.js");
    if (kind === "fbz") {
      const { entries, loadBlob } = await archive(file);
      const entry = entries.find((entry) => /\.fb2$/i.test(entry.filename)) ?? entries[0];
      if (!entry) throw new Error("there is no book in this archive");
      file = await loadBlob(entry.filename, "application/x-fictionbook+xml");
    }
    book = await makeFB2(file);
  } else {
    const { MOBI } = await import("../vendor/foliate-js/mobi.js");
    const { unzlibSync } = await import("../vendor/foliate-js/vendor/fflate.js");
    await isWhole(file);
    book = await new MOBI({ unzlib: unzlibSync }).open(file);
  }
  book.sections = book.sections.filter(Boolean);
  if (!book.sections.length) throw new Error("there is nothing to read in this book");
  book.sections.forEach(clean);
  return book;
}

/** Keeps the pages around `index` ready and lets the others go. */
export function keepNear(book, index, forward = true) {
  book.sections.forEach((section, i) => {
    if (Math.abs(i - index) > NEAR) section.unload?.();
  });
  for (const i of forward ? [index + 1, index + 2] : [index - 1, index - 2]) book.sections[i]?.load?.()?.catch?.(() => {});
}
