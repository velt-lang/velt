const catchPanic = <T>(f: () => Promise<T>) => f(); const spawn = <T>(x: Promise<T> | (() => Promise<T>)): Promise<T> => (typeof x === "function" ? x() : x);
type Counter = { inc: () => number; get: () => number };
function counter(): Counter { let count = 0; return { inc: () => ++count, get: () => count }; }
async function tried(name: string, run: () => Promise<unknown>): Promise<void> {
  try { console.log(name, String(await catchPanic(run))); }
  catch (p) { console.log(name, "| reported:", (p as Error).message.slice(0, 60)); }
}
function both(a: Counter, r: number): number { return a.get() * 100 + r; }
function first(xs: unknown[]): Counter { return xs[0] as Counter; }
class Box { constructor(public c: Counter, public log: string[] = []) {} add(r: number): string { this.log.push("r" + r); return this.log.join() + this.c.get(); } get now(): number { return this.c.get(); } }
async function main() {
  const mk = (c: Counter) => async (n: number): Promise<number> => { await null; return c.inc() + n; };
  const cases: [string, () => Promise<unknown>][] = [
    ["operand before", async () => { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; return both(c, await spawn(run(1))); }],
    ["array before", async () => { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; const xs: unknown[] = [c, await spawn(run(1))]; return first(xs).get() + " " + (xs[1] as number); }],
    ["object before", async () => { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; const o = { c, r: await spawn(run(1)) }; return o.c.get() + " " + o.r; }],
    ["receiver before", async () => { const b = new Box(counter()); const c = b.c; const run = async (n: number): Promise<number> => c.inc() + n; return b.add(await spawn(run(1))); }],
    ["string before", async () => { const s = ["a long string on the heap", "x"]; const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; return s[0] + (await spawn(run(1))) + s[1]; }],
    ["loop, next round", async () => { const c = counter(); let t = 0; const run = async (n: number): Promise<number> => c.inc() + n; for (let i = 0; i < 3; i++) { t = t * 10 + c.get(); t += await spawn(run(0)); } return t; }],
    ["while condition", async () => { const c = counter(); let t = 0; const run = async (n: number): Promise<number> => c.inc() + n; while (c.get() < 2 && t < 5) { t += await spawn(run(0)); } return t; }],
    ["finally", async () => { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; let r = 0; try { r = await spawn(run(1)); } finally { r = r * 10 + c.get(); } return r; }],
    ["catch", async () => { const c = counter(); const run = async (n: number): Promise<number> => { c.inc(); throw new Error("e" + n); }; try { return await spawn(run(1)); } catch (e) { return (e as Error).message + c.get(); } }],
    ["labelled continue", async () => { const c = counter(); let t = 0; const run = async (n: number): Promise<number> => c.inc() + n; outer: for (let i = 0; i < 3; i++) { for (const k of [1, 2]) { if (i === 1) { t += await spawn(run(k)); continue outer; } t = t * 10 + c.get(); } } return t; }],
    ["closure made before", async () => { const c = counter(); const look = () => c.get(); const run = async (n: number): Promise<number> => c.inc() + n; const r = await spawn(run(1)); return r * 10 + look(); }],
    ["closure kept outside", async () => { const c = counter(); const looks = [() => c.get()]; const run = async (n: number): Promise<number> => c.inc() + n; const r = await spawn(run(1)); return r * 10 + looks[0](); }],
    ["alias", async () => { const c = counter(); const d = c; const run = async (n: number): Promise<number> => c.inc() + n; const r = await spawn(run(1)); return r * 10 + d.get(); }],
    ["getter", async () => { const b = new Box(counter()); const c = b.c; const run = async (n: number): Promise<number> => c.inc() + n; const r = await spawn(run(1)); return r * 10 + b.now; }],
    ["any", async () => { const c: any = counter(); const d: any = { c }; const run = async (n: number): Promise<number> => (c.inc() as number) + n; const r = await spawn(run(1)); return r * 10 + (d.c.get() as number); }],
    ["assigned after", async () => { let c = counter(); const run = mk(c); const r = await spawn(run(1)); c = counter(); c.inc(); c.inc(); return r * 10 + c.get(); }],
    ["for of a local", async () => { const cs = [counter(), counter()]; let t = 0; for (const c of cs) { const run = async (n: number): Promise<number> => n + 1; t += (await spawn(run(1))) + c.inc(); } return t; }],
    ["others in scope", async () => { const list = ["long text number one", "long text number two"]; const m = new Map<string, () => number>(); m.set("k", counter().inc); const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; const r = await spawn(run(1)); return r + list.length + m.get("k")!(); }],
    ["switch", async () => { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; let r = 0; switch (r) { case 0: r = await spawn(run(1)); case 1: r = r * 10 + c.get(); } return r; }],
    ["nullish", async () => { const c = counter(); const run = async (n: number): Promise<number | null> => (n > 5 ? 1 : null); return (await spawn(run(1))) ?? c.inc(); }],
    ["two spawns, last use between", async () => { const c = counter(); const a = async (n: number): Promise<number> => n; const run = async (n: number): Promise<number> => c.inc() + n; const x = await spawn(a(1)); c.inc(); return x * 10 + (await spawn(run(0))); }],
    ["not awaited, then used", async () => { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; const p = spawn(run(1)); const g = c.get(); return g * 10 + (await p); }],
    ["conditional spawn", async () => { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; const r = c.get() === 0 ? await spawn(run(1)) : c.get(); return r; }],
    ["last use before", async () => { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; const g = c.get(); return (await spawn(run(1))) + g; }],
    ["spawned call in a call", async () => { const c = counter(); const run = mk(c); return [await spawn(run(1)), await spawn(run(1))].join(); }],
  ];
  for (const [name, run] of cases) { await tried(name, run); }
  async function* gen() { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; yield c.get(); const r = await spawn(run(1)); yield r; }
  await tried("async generator", async () => { let t = ""; for await (const x of gen()) { t += x; } return t; });
}
main();
