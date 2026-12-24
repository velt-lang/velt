// node life.mjs <dir> <first> <count>: programs whose functions wait in chains and joins for promises that settle late, or never
import fs from "node:fs"; let S = 1; const rnd = () => { S = (S + 0x6d2b79f5) | 0; let t = Math.imul(S ^ (S >>> 15), 1 | S); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (n) => Math.floor(rnd() * n), pick = (a) => a[ri(a.length)], ch = (p) => rnd() < p;
const PRE = `function never(): Promise<number> { return new Promise<number>((_res) => {}); }
function wait(ms: number): Promise<void> { return new Promise<void>((r) => setTimeout(() => r(), ms)); }
async function later(ms: number, v: number): Promise<number> { await wait(ms); return v; }
async function fails(ms: number, v: number): Promise<number> { await wait(ms); throw new Error("f" + v); }
async function one(p: Promise<number>): Promise<number> { return await p; }
async function two(p: Promise<number>, k: number): Promise<number> { const v = await p; await null; return v + k; }
async function fin(p: Promise<number>, s: string): Promise<number> { try { return await p; } finally { console.log("fin", s); } }
async function guard(p: Promise<number>): Promise<number> { try { return await p; } catch (e) { return -1; } }
function sum(xs: number[]): number { return xs.reduce((a, b) => a + b, 0); }
class Def { res: (v: number) => void = () => {}; p: Promise<number>; constructor() { this.p = new Promise<number>((r) => { this.res = r; }); } }
const defs: Def[] = [];
function def(): Promise<number> { const d = new Def(); defs.push(d); return d.p; }
async function watch(s: string, p: Promise<number>): Promise<void> { try { console.log(s, await p); } catch (e) { console.log(s, "error", e instanceof Error ? e.message : "?"); } }
`;
function prog(seed) {
  S = seed * 104729 + 7; let ms = 0, uid = 0, nd = 0; const T = () => (ms += 4); let shared = [];
  const e = (d) => {
    if (shared.length && ch(0.18)) return pick(shared);
    if (d <= 0) return pick([() => "never()", () => "never()", () => `later(${T()}, ${ri(9)})`, () => `later(${T()}, ${ri(9)})`, () => { nd++; return "def()"; }, () => { nd++; return "def()"; }, () => `fails(${T()}, ${ri(9)})`, () => `Promise.resolve(${ri(9)})`])();
    const l = () => Array.from({ length: 1 + ri(3) }, () => e(d - 1)).join(", ");
    return pick([() => `one(${e(d - 1)})`, () => `spawn(one(${e(d - 1)}))`, () => `spawn(two(${e(d - 1)}, 1))`, () => `spawn(Promise.all([${l()}])).then(sum)`, () => `(async () => sum(await spawn(Promise.all([${l()}]))))()`, () => `(async () => await spawn(Promise.race([${l()}])))()`, () => `(async () => (await spawn(Promise.allSettled([${l()}]))).length)()`, () => `two(${e(d - 1)}, ${ri(5)})`, () => `fin(${e(d - 1)}, "${uid++}")`, () => `guard(${e(d - 1)})`,
      () => `Promise.all([${l()}]).then(sum)`, () => `Promise.all([${l()}].slice()).then(sum)`, () => `(async () => sum(await Promise.all([${l()}])))()`, () => `(async () => sum(await Promise.all([${l()}])))()`,
      () => `Promise.race([${l()}])`, () => `(async () => await Promise.race([${l()}]))()`, () => `Promise.any([${l()}])`, () => `(async () => (await Promise.allSettled([${l()}])).length)()`,
      () => `Promise.allSettled([${l()}]).then((x) => x.length)`, () => `${e(d - 1)}.then((v) => v + 1)`, () => `${e(d - 1)}.finally(() => console.log("f${uid++}"))`,
      () => `(async () => { const ps = [${l()}]; const c = ps.slice(); return (await Promise.race(ps)) + (await Promise.race(c)); })()`,
      () => `(async () => (await Promise.all([Promise.all([${l()}]), Promise.all([${l()}])])).length)()`])();
  };
  const body = (n) => { let s = ""; shared = []; for (let i = 0; i < n; i++) { if (ch(0.35)) { const v = `p${uid++}`, x = e(2); s += `  const ${v} = ${x}; ${v}.catch(() => {});\n`; shared.push(v); } const x = e(1 + ri(3)); s += `  void watch("${uid++}", ${x});\n`; if (ch(0.3)) s += `  await ${pick(["null", `wait(${T()})`])};\n`; } return s + (ch(0.5) ? `  await wait(${T()});\n` : ""); };
  const n = 1 + ri(3); let fs_ = "", m = "";
  for (let i = 0; i < n; i++) { fs_ += `async function h${i}(): Promise<void> {\n${body(1 + ri(4))}}\n`; m += "  " + pick([`await h${i}();`, `await catchPanic(h${i});`, `await catchPanic(h${i});`, `void h${i}();`, `await spawn(h${i}());`, `await spawn(catchPanic(h${i}));`, `await catchPanic(async () => { await spawn(h${i}()); });`]) + "\n"; }
  let r = ""; for (let i = 0; i < nd; i++) if (ch(0.6)) r += `  await wait(4); if (defs.length > ${i}) { console.log("res ${i}"); defs[${i}]!.res(${10 + i}); }\n`;
  return `${PRE}${fs_}async function main(): Promise<void> {\n${m}  await wait(${ms + 30});\n${r}  await wait(${ms + 40});\n  console.log("end");\n}\nvoid main();\n`;
}
const [, , dir, a, n] = process.argv; fs.mkdirSync(dir, { recursive: true });
for (let s = +a; s < +a + +n; s++) { const p = prog(s); fs.writeFileSync(`${dir}/p${s}.ts`, `const spawn = <T,>(p: Promise<T>): Promise<T> => p; const catchPanic = async <T,>(f: () => Promise<T>): Promise<T> => await f();\n${p}`); fs.writeFileSync(`${dir}/p${s}.body`, `import { catchPanic } from "velt/task";\n${p}`); }
