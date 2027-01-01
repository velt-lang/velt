// node bench/any_keys/shapes.mjs <dir>: one small program per shape and kind of key (#8399), so that no program's
// other code decides what an object can do. W(x) is the write of key "a" to x.
import { writeFileSync, mkdirSync } from "node:fs";

const dir = process.argv[2];
mkdirSync(dir, { recursive: true });

const shapes = {
  const: (W) => `const o: any = {};\n${W("o")}\nconsole.log(o.a, JSON.stringify(o));`,
  let: (W) => `let o: any = {};\n${W("o")}\nconsole.log(o.a, JSON.stringify(o));`,
  local: (W) => `function f(): void {\n  const o: any = {};\n  ${W("o")}\n  console.log(o.a, JSON.stringify(o));\n}\nf();`,
  param: (W) => `function fill(t: any): void {\n  ${W("t")}\n}\nconst o: any = {};\nfill(o);\nconsole.log(o.a, JSON.stringify(o));`,
  arg: (W) => `function fill(t: any): any {\n  ${W("t")}\n  return t;\n}\nconst o = fill({});\nconsole.log(o.a, JSON.stringify(o));`,
  returned: (W) => `function make(): any {\n  return {};\n}\nconst o = make();\n${W("o")}\nconsole.log(o.a, JSON.stringify(o));`,
  field: (W) => `class Holder {\n  bag: any = {};\n}\nconst h = new Holder();\n${W("h.bag")}\nconsole.log(h.bag.a, JSON.stringify(h.bag));`,
  element: (W) => `const xs: any[] = [{}];\n${W("xs[0]")}\nconsole.log(xs[0].a, JSON.stringify(xs));`,
  nested: (W) => `const o: any = { in: {} };\n${W("o.in")}\nconsole.log(o.in.a, JSON.stringify(o));`,
  nonempty: (W) => `const o: any = { b: 1 };\n${W("o")}\nconsole.log(o.a, JSON.stringify(o));`,
  nonempty_param: (W) => `function fill(t: any): void {\n  ${W("t")}\n}\nconst o: any = { b: 1 };\nfill(o);\nconsole.log(o.a, JSON.stringify(o));`,
  generic: (W) => `function g<T>(v: T): any {\n  const o: any = {};\n  ${W("o")}\n  return o;\n}\nconsole.log(JSON.stringify(g(1)), JSON.stringify(g("s")));`,
  async: (W) => `async function later(): Promise<any> {\n  const o: any = {};\n  await null;\n  ${W("o")}\n  return o;\n}\nlater().then((o) => console.log(o.a, JSON.stringify(o)));`,
  closure: (W) => `const o: any = {};\nconst put = (): void => {\n  ${W("o")}\n};\nput();\nconsole.log(o.a, JSON.stringify(o));`,
  unknown: (W) => `const u: unknown = {};\n${W("(u as any)")}\nconsole.log(JSON.stringify(u));`,
  typed: (W) => `const e = {};\nconst o: any = e;\n${W("o")}\nconsole.log(o.a, JSON.stringify(o), JSON.stringify(e));`,
  alias: (W) => `type E = {};\nconst e: E = {};\nconst o: any = e;\n${W("o")}\nconsole.log(o.a, JSON.stringify(o));`,
  optional: (W) => `const h: { bag?: any } = {};\nh.bag = {};\n${W("h.bag")}\nconsole.log(JSON.stringify(h));`,
  readonly: (W) => `const h: Readonly<{ bag: any }> = { bag: {} };\n${W("h.bag")}\nconsole.log(JSON.stringify(h));`,
  ternary: (W) => `const o: any = process.argv.length > 99 ? { b: 1 } : {};\n${W("o")}\nconsole.log(o.a, JSON.stringify(o));`,
  class: (W) => `class P {\n  x: number = 1;\n}\nconst o: any = new P();\n${W("o")}\nconsole.log(o.a, JSON.stringify(o));`,
};

const keys = {
  named: (x) => `${x}.a = 1;`,
  computed: (x) => `${x}[["a"][0]] = 1;`,
  variable: (x) => `{ const k = "a".slice(process.argv.length * 0); ${x}[k] = 1; }`,
  anykey: (x) => `{ const k: any = "a".slice(process.argv.length * 0); ${x}[k] = 1; }`,
  number: (x) => `{ const n = process.argv.length * 0 + 7; ${x}[n] = 1; ${x}.a = ${x}[7]; }`,
};

for (const [s, make] of Object.entries(shapes)) {
  for (const [k, W] of Object.entries(keys)) {
    writeFileSync(`${dir}/${s}__${k}.velt`, make(W) + "\n");
  }
}
