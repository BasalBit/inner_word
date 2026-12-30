// The page's half of the contract with the app (../../src/bridge.rs and calls.rs): JSON
// messages to it, and calls from it, each with one JSON argument and one JSON answer.

/** The name of the script message handler (BRIDGE_NAME in src/lib.rs). */
export const BRIDGE_NAME = "innerwordBook";

/** JSON the app can read whatever a book says: half a character (a surrogate alone, which
 * JSON.stringify writes as an escape) becomes the sign for one that cannot be read. */
export function jsonText(value) {
  const text = JSON.stringify(value);
  return text.includes("\\ud") ? text.replace(/\\(ud[89a-f][0-9a-f]{2}|.)/g, (escape) => (escape.length > 2 ? "\\ufffd" : escape)) : text;
}

let held = null;

/** Runs `run` and answers what it would have posted, instead of posting it. */
export function holdPosts(run) {
  const messages = (held = []);
  try {
    run();
  } finally {
    held = null;
  }
  return messages;
}

/** Posts one message. Outside the app (a browser, while the reader is built) it is dropped. */
export function post(message) {
  if (held) return void held.push({ v: 1, ...message });
  const text = jsonText({ v: 1, ...message });
  window.webkit?.messageHandlers?.[BRIDGE_NAME]?.postMessage(text);
}

/** Answers the app's calls with `calls`, by name. An answer is `{"ok":true, ...}` or
 * `{"ok":false,"why":"..."}`; a call never rejects, so the app always hears what happened. */
export function answerCalls(calls) {
  window.innerwordBook = {
    async call(name, argument) {
      try {
        const call = Object.hasOwn(calls, name) ? calls[name] : null;
        if (!call) return JSON.stringify({ ok: false, why: `there is no call named ${name}` });
        const answer = await call(argument ? JSON.parse(argument) : {});
        return jsonText({ ok: true, ...answer });
      } catch (error) {
        return jsonText({ ok: false, why: String(error?.message ?? error) });
      }
    },
  };
}
