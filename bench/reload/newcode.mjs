// What a save costs in `velt dev`, by phase: from writing the file until the running program shows
// the new code, for programs that keep running and the edits people make most.
//
//   node bench/reload/measure.mjs --velt target/release/velt [--runs 5] [--programs loop,server,large,views,app]
//     [--edits same,longer,constant,table] [--warm 1|off] [--json out.json]
//
// - `loop`: a program with a frame loop (a timer of 1 ms), one file.
// - `server`: an HTTP server on the package http-server, asked until it answers with the new text.
// - `large`: the frame loop over 50 modules of about 200 lines (10,000 lines), one of them edited.
//
// - `views`: components in 50 modules, each an arrow function in a call at module level that gives a
//   tree of nodes, drawn in every frame; one of them edited.
// - `app`: 20 packages of components on a JSX runtime of their own, a component a `const` with the
//   arrow that draws it, and `@gpu` functions in each; an arrow in the app's own package is edited.
//   `--features` sets the number of modules of the last three.
//
// Edits of a function that runs in every frame (or request): `same` keeps the text's length,
// `longer` changes it, `constant` changes a top-level number, `table` a top-level constant that
// holds an array.
//
// The phases are those of `velt dev -v`; `visible` is the whole time as a user sees it, `other` what no
// phase accounts for: noticing the change, reading it, handing over, the program's next frame, and
// before a cold build what the warm front end took until it gave up.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const opts = { velt: "target/release/velt", runs: "5", programs: "loop,server,large,views,app", edits: "same,longer,constant,table", warm: "1", json: "", features: "50" };
for (let i = 2; i < process.argv.length; i += 2) {
  const name = process.argv[i].replace(/^--/, "");
  if (!(name in opts)) throw new Error(`unknown option ${process.argv[i]}`);
  opts[name] = process.argv[i + 1];
}

const FRAME = `const SPEED: number = 1000;
const TINT = "#ffffff";
const WARM: f32 = 1;
const LOOK: { gap: number; names: string[] } = { gap: 1000, names: ["a", "b"] };

function frame(tick: number): string {
  return "text AAAA " + TINT + " " + (tick >= 0 ? SPEED + LOOK.gap : 0);
}

function after(n: number): number {
  return n + 1;
}
`;

const LOOP = `
let ticks = 0;
let shown = "";
setInterval(() => {
  ticks = after(ticks);
  const text = frame(ticks);
  if (text !== shown) {
    shown = text;
    console.log("shows " + text);
  }
}, 1);
`;

const SERVER = `
import { serve } from "http-server";

let requests = 0;
async function main() {
  const server = await serve({ port: 0 }, async (): Promise<Response> => {
    requests = after(requests);
    return new Response(frame(requests));
  });
  console.log("listening on " + server.port);
  await sleep(1000000000);
}
`;

const PACKAGE = `import type { Package } from "velt/package";

export const pkg: Package = {
  name: "server",
  version: "0.1.0",
  dependencies: { "http-server": { path: ${JSON.stringify(path.resolve(import.meta.dirname, "../../packages/http-server"))} } },
};
`;

/** One module of the large program: types, classes, generic and async functions, about 200 lines. */
function feature(i) {
  const out = [`// Feature ${i}: a small store with its views and rules.`];
  out.push(`export interface Item${i} { id: number; name: string; tags: string[]; price: number; done: boolean }`);
  out.push(`export class Store${i} {\n  items: Item${i}[] = [];\n  byName = new Map<string, Item${i}>();\n  constructor(public label: string) {}`);
  out.push(`  add(name: string, price: number): Item${i} {\n    const item: Item${i} = { id: this.items.length, name, tags: [], price, done: false };\n    this.items.push(item);\n    this.byName.set(name, item);\n    return item;\n  }`);
  out.push(`  total(): number {\n    let sum = 0;\n    for (const item of this.items) {\n      sum += item.done ? 0 : item.price;\n    }\n    return sum;\n  }\n}`);
  for (let k = 0; k < 13; k++) {
    out.push(`export function rule${i}_${k}(store: Store${i}, limit: number): string[] {
  const out: string[] = [];
  for (const item of store.items) {
    if (item.price > limit + ${k}) {
      out.push(item.name + ":" + item.tags.join("|"));
    } else if (item.done) {
      item.tags.push("t${k}");
    }
  }
  const found = store.byName.get("n${k}");
  if (found !== undefined) {
    found.price += ${k};
  }
  return out.map((s) => s + "${k}").filter((s) => s.length > ${k % 5});
}`);
  }
  out.push(`export function run${i}(tick: number): number {
  const store = new Store${i}("f${i}");
  store.add("n" + (tick % 7), tick % 11);
  let n = store.total();`);
  for (let k = 0; k < 13; k++) out.push(`  n += rule${i}_${k}(store, tick % 5).length;`);
  out.push(`  return n;\n}`);
  return out.join("\n") + "\n";
}

const TREE = `export type Node = { tag: string; text: string; size: number; kids: Node[] };
export type View<P> = { name: string; draw: (props: P) => Node };

export function component<P>(name: string, draw: (props: P) => Node): View<P> {
  return { name, draw };
}

export function node(tag: string, size: number, kids: Node[]): Node {
  return { tag, text: "", size, kids };
}

export function text(of: string): Node {
  return { tag: "#text", text: of, size: of.length, kids: [] };
}

export function measure(n: Node): number {
  let sum = n.size;
  for (const kid of n.kids) {
    sum += measure(kid);
  }
  return sum;
}
`;

/** One module of components: arrows given to `component`, with handlers and a style constant each. */
function views(i) {
  const out = [`import { component, node, text } from "./tree";`, `import type { Node } from "./tree";`, `export interface Props${i} { title: string; tick: number; items: string[] }`];
  for (let k = 0; k < 8; k++) {
    out.push(`const STYLE${k} = { gap: ${k}.5, pad: ${k + 1}, names: ["n${i}", "k${k}"] };
export const Part${i}_${k} = component<Props${i}>("Part${i}_${k}", (props) => {
  const rows: Node[] = props.items.map((item, at) => node("row", at + STYLE${k}.gap, [text(item + ${k}), text(props.title)]));
  const press = (n: number) => {
    if (n > STYLE${k}.pad) {
      rows.push(text(STYLE${k}.names.join(" ")));
    }
  };
  press(props.tick % 9);
  return node("column", STYLE${k}.pad, [text(props.title + "${k}"), ...rows]);
});`);
  }
  out.push(`export const View${i} = component<Props${i}>("View${i}", (props) => node("page", ${i}, [${[...Array(8).keys()].map((k) => `Part${i}_${k}.draw(props)`).join(", ")}]));`);
  return out.join("\n") + "\n";
}

/** What the packages of `app` draw with: elements of a JSX runtime of their own. */
const UI = `export type Style = { gap?: number; pad?: number; color?: string };
export type AttrValue = string | number | boolean | Style | ((n: number) => void) | null;
export type Child = Element | Element[] | string | number | boolean | null;
export interface Box { key?: string; style?: Style; label?: string; onPress?: (n: number) => void; children?: Child[] }
export interface IntrinsicElements { view: Box; text: Box }

export class Element {
  constructor(public tag: string, public text: string, public kids: Element[]) {}

  /** The text of the element and of those in it. */
  shown(): string {
    return this.text + this.kids.map((k) => k.shown()).join("");
  }
}

function add(to: Element[], child: Child): void {
  if (child instanceof Element) {
    to.push(child);
  } else if (Array.isArray(child)) {
    for (const c of child) {
      to.push(c);
    }
  } else if (child !== null && typeof child !== "boolean") {
    to.push(new Element("#text", String(child), []));
  }
}

export function jsx(tag: string, names: string[], values: AttrValue[], children: Child[], key: string | null): Element {
  return new Element(tag, "", Fragment(children, key).kids);
}

export function Fragment(children: Child[], key: string | null): Element {
  const kids: Element[] = [];
  for (const c of children) {
    add(kids, c);
  }
  return new Element("", "", kids);
}

export function jsxComponent<P>(component: (props: P) => Element, props: P, key: string | null, name: string): Element {
  return component(props);
}

export type Component<P> = (props: P) => Element;

/** A component from its setup: what it gives draws it. */
export function component<P>(setup: (props: P) => () => Element): Component<P> {
  return (props) => setup(props)();
}
`;

const manifest = (name, needs) => `import type { Package } from "velt/package";

export const pkg: Package = {
  name: "${name}",
  version: "0.1.0",
  jsx: { importSource: "ui" },
  dependencies: { ${needs.map((n) => `${n}: { path: "../${n}" }`).join(", ")} },
};
`;

/** One module of components of package `p`: a style constant, handlers, a list and an arrow that draws. */
function parts(p, i) {
  const out = [`// Components of package ${p}.`, `import { component, Element, Style } from "ui";`];
  for (let k = 0; k < 6; k++) {
    const at = `${p}_${i}_${k}`;
    out.push(`const ROW${k}: Style = { gap: ${k}.5, pad: ${k + 1} };
const NAMES${k}: string[] = ["n${i}", "k${k}"];
export type Props${at} = { title: string; tick: number; items: string[] };

/** Part ${k}: a title over a row for each item. */
export const Part${at} = component<Props${at}>((props) => {
  let pressed = 0;
  const press = (n: number) => {
    pressed += n % ${k + 2};
  };
  press(props.tick);
  return () => (
    <view style={ROW${k}}>
      <text label="title${k}">{props.title}</text>
      {props.items.map((item, at) => (
        <view key={item} style={{ gap: at, pad: ${k} }} onPress={press}>
          <text>{item + NAMES${k}[at % 2]}</text>
          {pressed > ${k} ? <text>{pressed}</text> : null}
        </view>
      ))}
    </view>
  );
});
`);
  }
  out.push(`export const Page${p}_${i} = component<Props${p}_${i}_0>((props) => () => (
  <>
${[...Array(6).keys()].map((k) => `    <Part${p}_${i}_${k} title={props.title} tick={props.tick} items={props.items} />`).join("\n")}
  </>
));`);
  return out.join("\n") + "\n";
}

/** Functions for the graphics card in package `p`: code the compiler writes in the check. */
const gpuPart = (p) => `import { gpu } from "velt/gpu";

@gpu
export function rise${p}(y: f32[], speed: readonly f32[], dt: f32): void {
  for (let i = 0; i < y.length; i++) {
    y[i] = y[i] + speed[i] * dt * ${p + 1};
  }
}
`;

/** The packages of `app` beside the one with the elements. */
const PACKAGES = 20;
const FEATURES = Number(opts.features);
const PROGRAMS = {
  loop: () => ({ files: { "main.velt": FRAME + LOOP }, edited: "main.velt" }),
  server: () => ({ files: { "package.velt": PACKAGE, "main.velt": SERVER.replace("\nlet requests", `\n${FRAME}\nlet requests`) }, edited: "main.velt" }),
  large: () => {
    const files = { "frame.velt": FRAME.replaceAll("\nfunction ", "\nexport function ") };
    const names = [...Array(FEATURES).keys()];
    for (const i of names) files[`feature${i}.velt`] = feature(i);
    files["main.velt"] = `import { after, frame } from "./frame";\n${names.map((i) => `import { run${i} } from "./feature${i}";`).join("\n")}
const runs: ((tick: number) => number)[] = [${names.map((i) => `run${i}`).join(", ")}];
let sum = 0;
${LOOP.replace("const text", "sum += runs[ticks % runs.length](ticks);\n  const text")}`;
    return { files, edited: "frame.velt" };
  },
  views: () => {
    const arrow = FRAME.replace("function frame(tick: number): string {", "export const Frame = component<number>(\"Frame\", (tick) => {")
      .replace('return "text', 'return node("page", 1, [text("text').replace(": 0);\n}", ": 0))]);\n});").replaceAll("\nfunction ", "\nexport function ");
    const names = [...Array(FEATURES).keys()];
    const files = { "tree.velt": TREE, "frame.velt": `import { component, node, text } from "./tree";\n${arrow}` };
    for (const i of names) files[`views${i}.velt`] = views(i);
    files["main.velt"] = `import { measure } from "./tree";\nimport { after, Frame } from "./frame";\n${names.map((i) => `import { View${i} } from "./views${i}";`).join("\n")}
const items = ["one", "two"];
const pages: ((tick: number) => number)[] = [${names.map((i) => `(tick) => measure(View${i}.draw({ title: "t", tick, items }))`).join(", ")}];
let sum = 0;
function frame(tick: number): string {
  return Frame.draw(tick).kids[0].text;
}
${LOOP.replace("const text", "sum += pages[ticks % pages.length](ticks);\n  const text")}`;
    return { files, edited: "frame.velt" };
  },
  app: () => {
    const files = { "ui/package.velt": manifest("ui", []).replace(/ {2}jsx.*\n/, ""), "ui/src/lib.velt": `export * from "./jsx-runtime";\n`, "ui/src/jsx-runtime.velt": UI };
    const packages = [...Array(PACKAGES).keys()];
    const pages = [...Array(Math.max(1, Math.round(FEATURES / PACKAGES))).keys()];
    for (const p of packages) {
      files[`kit${p}/package.velt`] = manifest(`kit${p}`, ["ui"]);
      files[`kit${p}/src/lib.velt`] = pages.map((i) => `export * from "./parts${i}";\n`).join("") + `export * from "./cards";\n`;
      files[`kit${p}/src/cards.velt`] = gpuPart(p);
      for (const i of pages) files[`kit${p}/src/parts${i}.velt`] = parts(p, i);
    }
    files["app/package.velt"] = manifest("app", ["ui", ...packages.map((p) => `kit${p}`)]);
    files["app/frame.velt"] = `import { component } from "ui";
import { gpu } from "velt/gpu";
${FRAME.replace("LOOK.gap", "LOOK.gap + Number(WARM)").replace("function frame(tick: number): string {", "export const Frame = component<{ tick: number }>((props) => {\n  const tick = props.tick;\n  return () => (\n    <view style={{ gap: 2 }}>")
      .replace(/ {2}return "text (\w+) " \+ (.*);\n}/, "      <text>{\"text $1 \" + $2}</text>\n    </view>\n  );\n});").replaceAll("\nfunction ", "\nexport function ")}
@gpu
export function tint(y: f32[]): void {
  for (let i = 0; i < y.length; i++) y[i] = y[i] * WARM;
}
`;
    files["app/main.velt"] = `import { after, Frame, tint } from "./frame";
${packages.map((p) => `import { rise${p}, ${pages.map((i) => `Page${p}_${i}`).join(", ")} } from "kit${p}";`).join("\n")}
const items = ["one", "two"];
const pages: ((tick: number) => string)[] = [${packages.flatMap((p) => pages.map((i) => `(tick) => (<Page${p}_${i} title="t" tick={tick} items={items} />).shown()`)).join(", ")}];
const y: f32[] = [1, 2];
${packages.map((p) => `rise${p}(y, [1, 1], 0.5);`).join("\n")}
tint(y);
let sum = y.length;
function frame(tick: number): string {
  return (<Frame tick={tick} />).shown();
}
${LOOP.replace("const text", "sum += pages[ticks % pages.length](ticks).length;\n  const text")}`;
    return { files, edited: "app/frame.velt", main: "app/main.velt" };
  },
};

/** The text of the edited file after edit `n` of a kind, and what the program shows then. */
const EDITS = {
  call: (text, n) => [text.replace(/(SPEED \+)/, `Math.max(tick, 0) - Math.max(tick, 0) + $1`).replace(/text \w+/, `text ${"C".repeat(5 + (n % 20))}`)],
  jsx: (text, n) => [text.replace(/( *)<text>/, (all, pad) => `${pad}<text>{""}</text>\n${all}`).replace(/text ([A-Z]+)/, `text ${"J".repeat(5 + (n % 20))}`)],
  same: (text, n) => [text.replace(/text \w+/, `text ${String.fromCharCode(66 + (n % 20)).repeat(4)}`)],
  longer: (text, n) => [text.replace(/text \w+/, `text ${"L".repeat(5 + (n % 20))}`)],
  constant: (text, n) => [text.replace(/SPEED: number = \d+/, `SPEED: number = ${1001 + n}`)],
  colour: (text, n) => [text.replace(/TINT = "#\w+"/, `TINT = "#ffff${100 + n}"`)],
  gpu: (text, n) => [text.replace(/WARM: f32 = \d+/, `WARM: f32 = ${2 + n}`)],
  line: (text, n) => [text.replace(/( *)(const text2|return)/, (all, pad, w) => `${pad}const more${n} = ${n};\n${pad}${w}`).replace(/text \w+/, `text ${String.fromCharCode(66 + (n % 20)).repeat(4)}`)],
  table: (text, n) => [text.replace(/gap: \d+,/, `gap: ${2001 + n},`)],
};

const gpu = (text) => text.includes("@gpu");
/** What `frame` returns for the edited text. */
function shows(text) {
  const num = (re) => Number(text.match(re)[1]);
  return `text ${text.match(/text (\w+)/)[1]} ${text.match(/TINT = "(.*?)"/)[1]} ${num(/SPEED: number = (\d+)/) + num(/gap: (\d+),/) + (gpu(text) ? num(/WARM: f32 = (\d+)/) : 0)}`;
}

/** How long to wait for an answer, in ms. */
const LIMIT = 600000;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** `velt dev -v` on the program in `dir`, its output by lines with their times. */
function start(dir, main) {
  const env = { ...process.env, VELT_DEV_WARM: opts.warm };
  const child = spawn(path.resolve(opts.velt), ["dev", "-v", path.basename(main)], { cwd: path.join(dir, path.dirname(main)), env, detached: true, stdio: ["ignore", "pipe", "pipe"] });
  const lines = [];
  const waiting = new Set();
  for (const stream of [child.stdout, child.stderr]) {
    let rest = "";
    stream.on("data", (data) => {
      const at = performance.now();
      const parts = (rest + data).split("\n");
      rest = parts.pop();
      for (const line of parts) lines.push({ at, line });
      for (const check of waiting) check();
    });
  }
  child.on("exit", (code) => {
    lines.push({ at: performance.now(), line: `(velt dev ended: ${code})` });
    for (const check of waiting) check();
  });
  /** The first line from index `from` that `test` takes. */
  const until = (test, from, limit = LIMIT) =>
    new Promise((resolve, reject) => {
      const check = () => {
        const i = lines.findIndex((l, i) => i >= from && test(l.line));
        const dead = lines.findIndex((l, i) => i >= from && /velt dev ended|^ICE|^velt dev: build failed/.test(l.line));
        if (i < 0 && dead < 0) return;
        waiting.delete(check);
        clearTimeout(timer);
        if (i < 0) reject(new Error(lines.slice(from).map((l) => l.line).join("\n")));
        else resolve({ ...lines[i], index: i });
      };
      const timer = setTimeout(() => reject(new Error(`no answer in ${limit} ms:\n${lines.slice(from).map((l) => l.line).join("\n")}`)), limit);
      waiting.add(check);
      check();
    });
  const stop = () => {
    try {
      process.kill(-child.pid, "SIGKILL");
    } catch (e) {
      if (e.code !== "ESRCH") throw e; // Ended by itself.
    }
  };
  return { lines, until, stop };
}

async function measure(program, edit) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "velt-reload-"));
  const { files, edited, main = "main.velt" } = PROGRAMS[program]();
  for (const [name, text] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(dir, name)), { recursive: true });
    fs.writeFileSync(path.join(dir, name), text);
  }
  const dev = start(dir, main);
  const results = [];
  try {
    let text = files[edited];
    let ask = null;
    if (program === "server") {
      const line = await dev.until((l) => l.startsWith("listening on "), 0);
      const url = `http://127.0.0.1:${line.line.slice(13)}/`;
      ask = async (want) => {
        for (const end = performance.now() + LIMIT; performance.now() < end; await sleep(1)) {
          if ((await (await fetch(url)).text()) === want) return performance.now();
        }
        throw new Error(`the server doesn't answer with ${want}`);
      };
      await ask(shows(text));
    } else {
      await dev.until((l) => l === `shows ${shows(text)}`, 0);
    }
    await dev.until((l) => l.startsWith("velt dev: started"), 0);
    let n = 0;
    const saves = new Map();
    const write = () => {
      [text] = EDITS[edit](text, n++);
      fs.writeFileSync(path.join(dir, edited), text);
      saves.set(`shows ${shows(text)}`, performance.now());
      return `shows ${shows(text)}`;
    };
    const took = async (want, from) => (await dev.until((l) => l === want, from)).at - saves.get(want);
    const whole = (from) => dev.lines.slice(from).filter((l) => l.line.includes("lowered all")).length;
    const ms = (xs) => xs.map((x) => x.toFixed(0)).join(", ");
    const single = [];
    for (let k = 0; k < 1; k++) {
      await sleep(1000);
      const from = dev.lines.length;
      single.push(await took(write(), from));
    }
    console.log(`${program} ${edit}: one save: ${ms(single)}`);
    for (const apart of []) {
      const out = [];
      let all = 0;
      for (let k = 0; k < 3; k++) {
        await sleep(1500);
        const from = dev.lines.length;
        write();
        await sleep(apart);
        out.push(await took(write(), from));
        await sleep(1000);
        all += whole(from);
      }
      console.log(`${program} ${edit}: two saves ${apart} ms apart, the second: ${ms(out)} (lowered whole: ${all})`);
    }
    const from = 0;
    console.log(dev.lines.slice(from).map((l) => `${(l.at).toFixed(0)} ${l.line.slice(0, 220)}`).join("\n"));
  } finally {
    dev.stop();
    fs.rmSync(dir, { recursive: true, force: true });
  }
  return results;
}

for (const program of opts.programs.split(",")) {
  for (const edit of opts.edits.split(",")) {
    try {
      await measure(program, edit);
    } catch (e) {
      console.log(`${program} ${edit}: failed: ${e.message.split("\n").slice(-60).filter((l) => /error|-->|main|frame/.test(l)).slice(0, 8).join("\n")}`);
    }
  }
}
