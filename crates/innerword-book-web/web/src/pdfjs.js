// pdf.js as the reader uses it. The viewer half reads the library half from `globalThis`, so the
// library is put there first (an import runs before what stands under it).
import * as pdfjsLib from "pdfjs-dist/legacy/build/pdf.min.mjs";

globalThis.pdfjsLib = pdfjsLib;

const viewer = await import("pdfjs-dist/legacy/web/pdf_viewer.mjs");

export { pdfjsLib, viewer };
