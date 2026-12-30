// A book is a stranger's document. Every section of one is cleaned here before it becomes a
// `blob:` that a frame shows (docs/books-design.md, section 5, "Isolation"): nothing in it can
// run, load something of its own, or go anywhere. The policy of the view forbids the same once
// more; neither relies on the other.

/** Elements that go with everything in them. */
const GONE = new Set([
  "script", "iframe", "frame", "frameset", "object", "embed", "applet", "portal", "base", "param",
  "template", "plaintext", "xmp", "noembed", "noframes", "handler", "listener",
]);
/** Elements that go and leave what is in them: a frame that may run scripts would hide it. */
const UNWRAPPED = new Set(["noscript", "form"]);
/** Animations of SVG can set an attribute after the document was cleaned. */
const ANIMATED = new Set(["animate", "set", "animatetransform", "animatemotion"]);
const ADDRESSES = new Set([
  "href", "src", "action", "formaction", "poster", "data", "background", "cite", "longdesc", "srcset", "values",
  "to", "from", "by", "codebase", "classid", "manifest", "profile", "icon", "lowsrc", "dynsrc",
]);
/** Attributes that go whatever they say. */
const NEVER = new Set(["srcdoc", "ping", "action", "formaction", "target", "autofocus", "nonce", "download", "is", "contenteditable"]);

/** What a section may do, said once more in the section itself. */
const POLICY = "script-src 'none'; object-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'";

/** An address that would run something, or a document of its own, however it is spelled. */
export function runs(address) {
  // eslint-disable-next-line no-control-regex
  const plain = address.replace(/[\u0000-\u0020\u007f-\u00a0\u200b-\u200f\u2028\u2029\ufeff]/g, "").toLowerCase();
  return /(^|[;,])(javascript|vbscript|livescript|mocha):/.test(plain) || /^data:(?!image\/(?!svg)|font\/|audio\/|video\/|application\/(x-)?font|text\/css)/.test(plain);
}

/** Attributes whose address is loaded without anybody asking; `href` is one but on a link. */
const LOADED = new Set(["src", "srcset", "poster", "background", "data", "lowsrc", "dynsrc", "href"]);

/** An address on the web: what a book does not bring with it is not fetched. */
function remote(address) {
  return /(^|[\s,])([a-z][a-z+.-]*:)?\/\//i.test(address.replace(/\b(blob|data):\S*/gi, ""));
}

function local(name) {
  return name.toLowerCase().split(":").pop();
}

function unsafeAttribute(attribute) {
  const name = local(attribute.name);
  if (name.startsWith("on") || NEVER.has(name)) return true;
  if (!ADDRESSES.has(name)) return false;
  const link = name === "href" && /^(a|area)$/i.test(local(attribute.ownerElement.localName));
  return runs(attribute.value) || (LOADED.has(name) && !link && remote(attribute.value));
}

function unsafeElement(element) {
  const name = local(element.localName);
  if (GONE.has(name) || UNWRAPPED.has(name)) return true;
  if (name === "meta") return element.hasAttribute("http-equiv") && !element.hasAttribute("data-innerword");
  if (name === "link") return !/^\s*(alternate\s+)?stylesheet\s*$/i.test(element.getAttribute("rel") ?? "");
  if (ANIMATED.has(name)) {
    const target = local(element.getAttribute("attributeName") ?? "");
    return target.startsWith("on") || ADDRESSES.has(target);
  }
  return false;
}

function elementsOf(doc) {
  return doc.documentElement ? [doc.documentElement, ...doc.documentElement.querySelectorAll("*")] : [];
}

/** Whether anything in `doc` is what `cleanDocument` takes out. */
export function isClean(doc) {
  return elementsOf(doc).every((element) => !unsafeElement(element) && !Array.from(element.attributes).some(unsafeAttribute));
}

/** Takes everything out of `doc` that could run or load on its own, in place. */
export function cleanDocument(doc) {
  const others = doc.createTreeWalker(doc, NodeFilter.SHOW_COMMENT | NodeFilter.SHOW_PROCESSING_INSTRUCTION);
  const gone = [];
  while (others.nextNode()) {
    const node = others.currentNode;
    // An XML section names its styles with <?xml-stylesheet ?>; an XSLT one would make another document.
    const styles = node.nodeType === Node.PROCESSING_INSTRUCTION_NODE && node.target === "xml-stylesheet" && /type\s*=\s*["']text\/css["']/i.test(node.data);
    if (!styles) gone.push(node);
  }
  for (const node of gone) node.remove();
  for (const element of elementsOf(doc)) {
    if (!element.isConnected) continue;
    if (unsafeElement(element) && element !== doc.documentElement) {
      if (UNWRAPPED.has(local(element.localName))) element.replaceWith(...element.childNodes);
      else element.remove();
      continue;
    }
    for (const attribute of Array.from(element.attributes)) {
      if (unsafeAttribute(attribute)) element.removeAttributeNode(attribute);
    }
  }
  return doc;
}

const XHTML = "http://www.w3.org/1999/xhtml";

function addPolicy(doc) {
  if (doc.documentElement?.namespaceURI !== XHTML) return;
  let head = doc.head;
  if (!head) {
    head = doc.createElementNS(XHTML, "head");
    doc.documentElement.prepend(head);
  }
  head.querySelectorAll("meta[data-innerword]").forEach((meta) => meta.remove());
  const meta = doc.createElementNS(XHTML, "meta");
  meta.setAttribute("data-innerword", "");
  meta.setAttribute("http-equiv", "Content-Security-Policy");
  meta.setAttribute("content", POLICY);
  head.prepend(meta);
}

const isXml = (type) => type !== "text/html";

function parse(text, type) {
  const doc = new DOMParser().parseFromString(text, type);
  if (isXml(type) && (doc.querySelector("parsererror") || !doc.documentElement?.namespaceURI)) return null;
  return doc;
}

function serialize(doc, type) {
  if (isXml(type)) return new XMLSerializer().serializeToString(doc);
  const doctype = doc.doctype ? "<!DOCTYPE html>" : "";
  return doctype + doc.documentElement.outerHTML;
}

/** The type a section is read as: XHTML that is not well formed is read as HTML, as every
 * browser would show it. */
function typeOf(text, type) {
  const plain = String(type ?? "").split(";")[0].trim().toLowerCase();
  const wanted = plain === "image/svg+xml" ? plain : plain === "application/xhtml+xml" ? plain : "text/html";
  return parse(text, wanted) ? wanted : "text/html";
}

/**
 * The text of a section, cleaned, with its type. What was cleaned is read again as a browser
 * reads it and must still be clean, because a document can be written so that it reads
 * differently the second time; one that never settles is shown as its bare text.
 */
export function cleanText(text, type) {
  const as = typeOf(text, type);
  for (let round = 0; round < 3; round++) {
    const doc = cleanDocument(parse(text, as) ?? parse(text, "text/html"));
    addPolicy(doc);
    text = serialize(doc, as);
    const again = parse(text, as);
    if (again && isClean(again)) return { text, type: as };
  }
  const bare = document.implementation.createHTMLDocument("");
  bare.body.textContent = new DOMParser().parseFromString(text, "text/html").body?.textContent ?? "";
  addPolicy(bare);
  return { text: serialize(bare, "text/html"), type: "text/html" };
}
