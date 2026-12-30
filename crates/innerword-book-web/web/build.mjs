// The reader's bundle: pdf.js, foliate-js and what is ours around them, built into one offline
// folder, ../dist (docs/books-design.md, section 5).
//
//   npm ci --ignore-scripts --no-audit --no-fund   # the only step that reaches the network
//   node build.mjs                                 # writes ../dist from nothing
//   node build.mjs --check                         # builds into a temporary folder and compares
//                                                  # it with ../dist, byte for byte
//
// The same inputs give the same bytes: nothing written here carries a time, an absolute
// path or the order a directory happened to be read in.
import * as esbuild from "esbuild";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const WEB = path.dirname(fileURLToPath(import.meta.url));
const DIST = path.resolve(WEB, "..", "dist");
const CHECK = process.argv.includes("--check");
const PDFJS = path.join(WEB, "node_modules", "pdfjs-dist");
const FOLIATE = path.join(WEB, "vendor", "foliate-js");
const FOLIATE_COMMIT = "78914aef44";

/** By ending; a file of any other ending fails the build. */
const MEDIA_TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".wasm": "application/wasm",
  ".json": "application/json",
  ".bcmap": "application/octet-stream",
  ".pfb": "application/octet-stream",
  ".icc": "application/octet-stream",
  ".txt": "text/plain; charset=utf-8",
};

function fail(message) {
  throw new Error(message);
}

function sha256(bytes) {
  return crypto.createHash("sha256").update(bytes).digest("hex");
}

function walk(dir, base = dir) {
  let found = [];
  for (const name of fs.readdirSync(dir).sort()) {
    const full = path.join(dir, name);
    if (fs.statSync(full).isDirectory()) found = found.concat(walk(full, base));
    else found.push(path.relative(base, full).split(path.sep).join("/"));
  }
  return found;
}

const readJson = (file) => JSON.parse(fs.readFileSync(file, "utf8"));

/** JSON as every file of dist/ writes it: two spaces, keys in the order given, a final newline. */
const jsonText = (value) => JSON.stringify(value, null, 2) + "\n";

// ---------------------------------------------------------------------------------------
// The patches. Each one must apply exactly as often as it says, or the build fails, so that a
// new version of either library cannot drop one quietly.

/** The imports of foliate's own opener, which the reader does not use (src/books.js opens
 * every format itself): each would bring a file that is not in vendor/, or a second way in. */
const LEFT_OUT = { "./pdf.js": 1, "./comic-book.js": 1, "./tts.js": 1 };
/** foliate shows a section in a frame behind a closed shadow root. The app asks the page which
 * link is under the pointer before it lets one be opened (innerword-web, `link_at`), and sees
 * only through open ones; nothing here is hidden from by a closed one, since no script but the
 * reader's own runs. */
const CLOSED = "this.attachShadow({ mode: 'closed' })";
const OPENED = { "view.js": 1, "paginator.js": 1, "fixed-layout.js": 1 };
const patches = {};

function plugin() {
  return {
    name: "innerword-reader",
    setup(build) {
      build.onResolve({ filter: /^\.\/(pdf|comic-book|tts)\.js$/ }, (args) => {
        if (!args.importer.startsWith(FOLIATE + path.sep)) return undefined;
        patches[args.path] = (patches[args.path] ?? 0) + 1;
        return { path: "left-out", namespace: "left-out" };
      });
      build.onLoad({ filter: /[/\\](view|paginator|fixed-layout)\.js$/ }, (args) => {
        const name = path.relative(FOLIATE, args.path);
        if (!OPENED[name]) return undefined;
        const parts = fs.readFileSync(args.path, "utf8").split(CLOSED);
        patches[name] = parts.length - 1;
        return { contents: parts.join("this.attachShadow({ mode: 'open' })"), loader: "js" };
      });
      // The sheet that goes into the root of foliate's fixed pages is taken as text.
      build.onResolve({ filter: /\.css\?text$/ }, (args) => ({ path: path.join(args.resolveDir, args.path.slice(0, -"?text".length)), namespace: "css-text" }));
      build.onLoad({ filter: /.*/, namespace: "css-text" }, (args) => ({ contents: fs.readFileSync(args.path, "utf8").replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, " ").trim(), loader: "text" }));
      build.onLoad({ filter: /.*/, namespace: "left-out" }, () => ({ contents: "export {};\n", loader: "js" }));
      build.onEnd((result) => {
        if (result.errors.length) return;
        for (const [name, times] of Object.entries(LEFT_OUT)) {
          if (patches[name] !== times) fail(`the import of ${name} was left out ${patches[name] ?? 0} times, expected ${times}`);
        }
        for (const [name, times] of Object.entries(OPENED)) {
          if (patches[name] !== times) fail(`the shadow root of ${name} was opened ${patches[name] ?? 0} times, expected ${times}`);
        }
      });
    },
  };
}

// ---------------------------------------------------------------------------------------
// pdf.js's own styles: its sheet is for its whole viewer; the reader takes the rules of the
// pages, their words and their links, and none of the dialogs, editors and forms of XFA.

const WANTED_RULES = [/^\.textLayer\b/, /^\.textLayerImages\b/, /^\.annotationLayer(?!Edit)/, /^\.canvasWrapper\b/, /^\.pdfViewer\b/];
const VIEWER_VARIABLES = ["--scale-factor", "--page-margin", "--page-border", "--spreadHorizontalWrapped-margin-LR", "--pdfViewer-padding-bottom", "--viewer-container-height"];

/** The rules at the top of a sheet, each with its selector. */
function topRules(css) {
  const out = [];
  let depth = 0;
  let start = 0;
  let quote = null;
  const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quote) {
      if (c === "\\") i++;
      else if (c === quote) quote = null;
    } else if (c === '"' || c === "'") quote = c;
    else if (c === "{") depth++;
    else if (c === "}" && --depth === 0) {
      const rule = text.slice(start, i + 1).trim();
      out.push({ selector: rule.slice(0, rule.indexOf("{")).trim().replace(/\s+/g, " "), rule });
      start = i + 1;
    }
  }
  if (depth || quote) fail("pdf_viewer.css could not be read");
  return out;
}

function viewerCss() {
  const rules = topRules(fs.readFileSync(path.join(PDFJS, "legacy", "web", "pdf_viewer.css"), "utf8"));
  const taken = rules.filter(({ selector, rule }) => (selector === ":root" ? VIEWER_VARIABLES.some((name) => rule.includes(`${name}:`)) && !rule.includes("--editor") : WANTED_RULES.some((wanted) => wanted.test(selector)) && !/annotationEditor|noUserSelect|loading/.test(selector)));
  for (const needed of [".textLayer", ".annotationLayer", ".canvasWrapper", ".pdfViewer", ".pdfViewer .page", ":root"]) {
    if (!taken.some(({ selector }) => selector === needed)) fail(`pdf_viewer.css has no rule ${needed} any more`);
  }
  return taken.map(({ rule }) => rule).join("\n") + "\n";
}

// ---------------------------------------------------------------------------------------
// What pdf.js loads by itself while it draws, copied as it is.

// The other standard fonts of a PDF are the Mac's own (useSystemFonts): pdf.js then asks for
// these two only. Its Liberation Sans is an old one under the GPL and must not come in.
const FONTS = ["FoxitDingbats.pfb", "FoxitSymbol.pfb"];
const WASM = ["jbig2.wasm", "jbig2_nowasm_fallback.js", "openjpeg.wasm", "openjpeg_nowasm_fallback.js", "qcms_bg.wasm"];

function copyPdfjs(out) {
  const to = path.join(out, "pdfjs");
  const copy = (from, name) => {
    fs.mkdirSync(path.dirname(path.join(to, name)), { recursive: true });
    fs.copyFileSync(path.join(PDFJS, from), path.join(to, name));
  };
  copy("legacy/build/pdf.worker.min.mjs", "pdf.worker.min.mjs");
  copy("legacy/build/pdf.renderer.min.mjs", "pdf.renderer.min.mjs");
  for (const name of FONTS) copy(`standard_fonts/${name}`, `standard_fonts/${name}`);
  for (const name of WASM) copy(`wasm/${name}`, `wasm/${name}`);
  for (const folder of ["cmaps", "iccs"]) {
    for (const name of fs.readdirSync(path.join(PDFJS, folder)).sort()) {
      if (!/^LICENSE/.test(name)) copy(`${folder}/${name}`, `${folder}/${name}`);
    }
  }
}

// ---------------------------------------------------------------------------------------
// The licences: everything that has bytes in the folder, each text once.

const NODE = "node_modules/pdfjs-dist";
const LICENSES = [
  { name: "pdf.js (pdfjs-dist)", version: () => readJson(path.join(PDFJS, "package.json")).version, license: "Apache-2.0", text: `${NODE}/LICENSE`, says: /Apache License/ },
  { name: "foliate-js", version: () => FOLIATE_COMMIT, license: "MIT", text: "vendor/foliate-js/LICENSE", says: /Permission is hereby granted, free of charge/ },
  { name: "zip.js (in foliate-js)", license: "BSD-3-Clause", text: "licenses/zip.js.txt", says: /Redistribution and use in source and binary forms/ },
  { name: "fflate (in foliate-js)", license: "MIT", text: "licenses/fflate.txt", says: /Permission is hereby granted, free of charge/ },
  { name: "core-js (in pdf.js)", license: "MIT", text: "licenses/core-js.txt", says: /Permission is hereby granted, free of charge/ },
  { name: "Fluent (@fluent/bundle, @fluent/dom, cached-iterable; in pdf.js)", license: "Apache-2.0", text: `${NODE}/LICENSE`, says: /Apache License/ },
  { name: "Brotli's decoder (in pdf.js)", license: "MIT", text: "licenses/brotli.txt", says: /Permission is hereby granted, free of charge/ },
  { name: "OpenJPEG (pdfjs/wasm/openjpeg*)", license: "BSD-2-Clause", text: `${NODE}/wasm/LICENSE_OPENJPEG`, says: /Redistribution and use/ },
  { name: "PDFium's JBIG2 decoder (pdfjs/wasm/jbig2*)", license: "BSD-3-Clause", text: `${NODE}/wasm/LICENSE_JBIG2`, says: /Redistribution and use/ },
  { name: "qcms (pdfjs/wasm/qcms_bg.wasm)", license: "MIT", text: `${NODE}/wasm/LICENSE_QCMS`, says: /Permission is hereby granted, free of charge/ },
  { name: "pdf.js's build of OpenJPEG", license: "BSD-2-Clause", text: `${NODE}/wasm/LICENSE_PDFJS_OPENJPEG`, says: /Redistribution and use/ },
  { name: "pdf.js's build of the JBIG2 decoder", license: "Apache-2.0", text: `${NODE}/wasm/LICENSE_PDFJS_JBIG2`, says: /Apache License/ },
  { name: "pdf.js's build of qcms", license: "MIT", text: `${NODE}/wasm/LICENSE_PDFJS_QCMS`, says: /Permission is hereby granted/ },
  { name: "Foxit's symbol fonts (pdfjs/standard_fonts/Foxit*)", license: "BSD-3-Clause", text: `${NODE}/standard_fonts/LICENSE_FOXIT`, says: /Redistribution and use/ },
  { name: "Adobe's CMap resources (pdfjs/cmaps/)", license: "BSD-3-Clause", text: `${NODE}/cmaps/LICENSE`, says: /Redistribution and use/ },
  { name: "The CGATS001 colour profile (pdfjs/iccs/)", license: "CC0-1.0", text: `${NODE}/iccs/LICENSE`, says: /CC0|public domain/i },
];

function notices() {
  const texts = new Map();
  let list = "";
  for (const { name, version, license, text: file, says } of LICENSES) {
    const text = fs.readFileSync(path.join(WEB, file), "utf8").replace(/\r\n/g, "\n").trim();
    if (!says.test(text)) fail(`${file} is not the ${license} licence of ${name} any more`);
    const label = version ? `${name} ${version()}` : name;
    list += `${label}: ${license}\n`;
    if (!texts.has(text)) texts.set(text, []);
    texts.get(text).push(label);
  }
  const rule = "=".repeat(78);
  let out = `The reader of Inner Word: the licences of what is in this folder\n${rule}\n\n`;
  out += "This folder shows the books of the library: PDFs with Mozilla's pdf.js, every other format\n";
  out += "with foliate-js. What has bytes in it is listed below with its licence, then each licence\n";
  out += "text once with what is under it.\n\n";
  out += `${list}\n`;
  for (const [text, under] of texts) out += `${rule}\n${under.join("\n")}\n${rule}\n\n${text}\n\n`;
  return out;
}

// ---------------------------------------------------------------------------------------
// The build.

async function build(out) {
  fs.rmSync(out, { recursive: true, force: true });
  fs.mkdirSync(out, { recursive: true });
  for (const key of Object.keys(patches)) delete patches[key];

  const result = await esbuild.build({
    absWorkingDir: WEB,
    entryPoints: { main: "src/main.js" },
    bundle: true,
    format: "esm",
    splitting: true,
    outdir: out,
    entryNames: "[name]",
    chunkNames: "chunk-[hash]",
    minify: true,
    target: ["safari17"],
    loader: { ".svg": "dataurl" },
    plugins: [plugin()],
    metafile: true,
    legalComments: "none",
    charset: "utf8",
    logLevel: "warning",
  });

  // The sheet of pdf.js goes before ours, so that ours decides.
  const sheet = await esbuild.build({
    stdin: { contents: viewerCss(), resolveDir: path.join(PDFJS, "legacy", "web"), loader: "css" },
    bundle: true,
    minify: true,
    write: false,
    target: ["safari17"],
    loader: { ".svg": "dataurl" },
    logLevel: "error",
  });
  const css = path.join(out, "main.css");
  fs.writeFileSync(css, sheet.outputFiles[0].text + fs.readFileSync(css, "utf8"));

  fs.copyFileSync(path.join(WEB, "src", "index.html"), path.join(out, "index.html"));
  fs.copyFileSync(path.join(WEB, "src", "boot.js"), path.join(out, "boot.js"));
  copyPdfjs(out);
  fs.writeFileSync(path.join(out, "NOTICES.txt"), notices());

  const ours = ["package.json", "package-lock.json", "build.mjs", ...walk(path.join(WEB, "src")).map((name) => `src/${name}`), ...walk(path.join(WEB, "vendor")).map((name) => `vendor/${name}`), ...walk(path.join(WEB, "licenses")).map((name) => `licenses/${name}`)];
  fs.writeFileSync(
    path.join(out, "BUILD-INFO.json"),
    jsonText({
      about: "What this folder was built from: the versions, and the SHA-256 of every file of web/ that went into it. Written by build.mjs.",
      versions: { "pdfjs-dist": readJson(path.join(PDFJS, "package.json")).version, "foliate-js": FOLIATE_COMMIT, esbuild: esbuild.version },
      inputs: Object.fromEntries(ours.map((name) => [name, sha256(fs.readFileSync(path.join(WEB, name)))])),
      patches: Object.fromEntries([...Object.keys(LEFT_OUT), ...Object.keys(OPENED)].sort().map((name) => [name, patches[name]])),
      vendored: Object.keys(result.metafile.inputs).filter((name) => name.startsWith("vendor/")).sort(),
    })
  );

  const files = walk(out).map((name) => {
    const bytes = fs.readFileSync(path.join(out, name));
    const type = MEDIA_TYPES[path.extname(name)] ?? fail(`${name} has an ending without a media type`);
    return { path: name, bytes: bytes.length, sha256: sha256(bytes), type };
  });
  fs.writeFileSync(
    path.join(out, "MANIFEST.json"),
    jsonText({ about: "Every file of this folder but this one. The app serves these and nothing else. Written by build.mjs.", files })
  );
  return files;
}

const total = (files) => `${files.length} files, ${(files.reduce((sum, file) => sum + file.bytes, 0) / 1e6).toFixed(1)} MB`;

if (CHECK) {
  const temporary = fs.mkdtempSync(path.join(os.tmpdir(), "innerword-reader-"));
  try {
    const files = await build(temporary);
    const [made, there] = [walk(temporary), fs.existsSync(DIST) ? walk(DIST) : []];
    const wrong = [
      ...made.filter((name) => !there.includes(name)).map((name) => `${name} is missing`),
      ...there.filter((name) => !made.includes(name)).map((name) => `${name} is not built any more`),
      ...made.filter((name) => there.includes(name) && !fs.readFileSync(path.join(temporary, name)).equals(fs.readFileSync(path.join(DIST, name)))).map((name) => `${name} differs`),
    ];
    if (wrong.length) {
      console.error(`dist/ is not what web/ builds:\n  ${wrong.join("\n  ")}`);
      process.exitCode = 1;
    } else console.log(`dist/ is what web/ builds: ${total(files)}`);
  } finally {
    fs.rmSync(temporary, { recursive: true, force: true });
  }
} else console.log(`dist/: ${total(await build(DIST))}`);
