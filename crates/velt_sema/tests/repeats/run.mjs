// Runs generated programs in Node: node run.mjs <esbuild's folder> <program.tsx>…
// For each component: what each value was after each change, and which places it read.
import { createRequire } from "node:module";
const { transformSync } = createRequire(process.argv[2] + "/")("esbuild");
import { readFileSync } from "node:fs";
let log = null, values = null, acts = null, names = null;
// An object is which one it is; a list is what it holds.
const ids = new Map();
const which = (x) => `#${ids.get(x) ?? (ids.set(x, ids.size), ids.size - 1)}`;
const say = (v) => JSON.stringify(v, (_, x) => (typeof x === "function" ? "function" : typeof x === "object" && x !== null && !Array.isArray(x) ? which(x) : x));
class Signal {
  constructor(v) { this.now = v; }
  get value() { log?.add(names.get(this) ?? "?"); return this.now; }
  set value(v) { this.now = v; }
}
const lib = {
  Signal,
  signal: (v) => new Signal(v),
  component: (setup) => setup,
  acts: (xs) => { acts = xs; },
  names: (xs) => { names = new Map(xs.map(([n, s]) => [s, n])); },
  H: (id, run) => {
    const outer = log;
    log = new Set();
    try {
      const v = run();
      const at = (values[id] ??= { out: [], read: new Set() });
      at.out.push(say(v));
      log.forEach((x) => at.read.add(x));
      return v;
    } finally {
      outer?.size !== undefined && log.forEach((x) => outer.add(x));
      log = outer;
    }
  },
  jsx: (tag, props) => ({ tag, props }),
};
for (const file of process.argv.slice(3)) {
  const js = transformSync(readFileSync(file, "utf8"), { loader: "tsx", jsx: "transform", jsxFactory: "jsx", jsxFragment: "''" }).code;
  const all = new Function(...Object.keys(lib), `${js.replace(/^import .*$/gm, "").replace(/^export /gm, "")}\nreturn all;`)(...Object.values(lib));
  const out = all.map((setup) => {
    const props = { title: "t", n: 3, list: [1, 2, 3], mark: new Signal(5) };
    const render = setup(props);
    names.set(props.mark, "props.mark.value");
    const look = () => { values = {}; let stopped = null; try { render(); } catch (e) { stopped = String(e); } return { values: Object.fromEntries(Object.entries(values).map(([k, v]) => [k, { out: v.out, read: [...v.read] }])), stopped }; };
    const steps = [{ act: null, ...look() }];
    const more = [["props.title", () => { props.title += "!"; }], ["props.n", () => { props.n += 1; }], ["props.list", () => { props.list = [...props.list, 9]; }], ["props.mark.value", () => { props.mark.value += 1; }]];
    for (let round = 0; round < 2; round++) for (const [name, run] of [...acts, ...more]) { run(); steps.push({ act: name, ...look() }); }
    return steps;
  });
  // One line each: C a component, S a step with what changed, V a value: number, what it was, what it read.
  const lines = [];
  for (const steps of out) {
    lines.push("C");
    for (const s of steps) {
      if (s.stopped) throw new Error(`${file}: ${s.stopped}`);
      lines.push(`S\t${s.act ?? "-"}`);
      for (const id in s.values) lines.push(`V\t${id}\t${s.values[id].out.join(";")}\t${s.values[id].read.join(" ")}`);
    }
  }
  console.log(lines.join("\n"));
}
