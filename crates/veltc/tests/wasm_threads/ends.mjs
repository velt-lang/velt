// What ends a run besides the program itself: a start that fails, an error of the page's `write`,
// a wrong number of workers. Each rejects, and no worker is left to keep this process alive.
import { readFileSync } from "node:fs";
import { runVelt } from "./velt_threads.mjs";

const module = readFileSync(process.argv[2]);
const workers = Number(process.env.VELT_THREADS);
const say = async (what, source, options) => {
  try {
    console.log(what, await runVelt(source, options));
  } catch (error) {
    // The engine's own sentences differ by its version.
    console.log(what, error.name, /^(velt:|the page)/.test(error.message) ? error.message : "");
  }
};

/** A module of host functions with `text` for its factory's body. */
const host = (text) => `data:text/javascript,export default () => { ${encodeURIComponent(text)} }`;
await say("no reason:", module, { workers, host: host("return Promise.reject()") });
await say("a reason:", module, { workers, host: host("throw new RangeError('the page')") });
await say("not to be sent:", module, { workers, host: host("throw () => 1") });
await say("no text:", module, { workers, host: host("throw { f() {}, toString: null }") });
const thrown = `class Refused extends TypeError {
  name = "Refused"; code = 7; at = { line: [1, 2] }; again() {} send = () => 1; self = this; none = undefined;
  get text() { throw 1; }
}
const error = new Refused("the page's rule", { cause: Object.assign(new RangeError("the page's limit"), { most: 3 }) });
Object.defineProperty(error, "bad", { enumerable: true, get() { throw 1; } });
`;
const fields = async (what, factory) => {
  const url = `data:text/javascript,${encodeURIComponent(thrown + factory)}`;
  const e = await runVelt(module, { workers, host: url }).catch((e) => e);
  console.log(what, e instanceof TypeError, e.name, e.message, /Refused/.test(e.stack), JSON.stringify(e), "none" in e, "send" in e);
  console.log(" cause:", e.cause instanceof RangeError, e.cause.message, JSON.stringify(e.cause));
};
await fields("fields:", "export default () => { throw error; }");
// While the program runs, by the way its host calls into it.
const inside = (value) =>
  `export default (_, program) => { program.then((p) => p.enter(() => { throw ${value}; })); return {}; }`;
await fields("fields inside:", inside("error"));
const many = `export default () => Promise.any([1, 2].map((n) => Promise.reject(Object.assign(new RangeError("no " + n), { n }))).concat(Promise.reject(() => 1)));`;
const all = await runVelt(module, { workers, host: `data:text/javascript,${encodeURIComponent(many)}` }).catch((e) => e);
console.log("many:", all instanceof AggregateError, all.name, Object.keys(all).length);
console.log(" errors:", all.errors.map((e) => `${e instanceof RangeError} ${e.message} ${JSON.stringify(e)}`).join(", "));
const odd = await runVelt(module, { workers, host: `data:text/javascript,${encodeURIComponent(inside("() => 1"))}` }).catch((e) => e);
console.log("not to be sent inside:", odd.name, odd.message);
await say("exit 1:", module, { workers, host: host("process.exit(1)") });
await say("exit 0:", module, { workers, host: host("process.exit(0)") });
const twice = new ArrayBuffer(16);
await say("transfer:", module, { workers, data: { twice }, transfer: [twice, twice] });
await say("module:", new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]), { workers });
let lines = 0;
await say("write:", module, {
  workers,
  write: () => {
    lines++;
    throw new RangeError("the page's own");
  },
});
console.log("writes heard:", lines);
for (const wrong of [0, -1, 1.5, NaN, Infinity, 1e9]) await say(`workers ${wrong}:`, module, { workers: wrong });
await say("whole:", module, { workers, write: () => {} });
