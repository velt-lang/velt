type bool = boolean; const sleep = (n: number) => new Promise((r) => setTimeout(r, n)); function channel<T>() { const q: T[] = []; const w: ((v: T) => void)[] = []; return { async send(v: T) { const r = w.shift(); if (r) r(v); else q.push(v); }, receive(): Promise<T> { return q.length ? Promise.resolve(q.shift()!) : new Promise((r) => w.push(r)); } }; }
const catchPanic = <T>(f: () => Promise<T>) => f(); const spawn = <T>(x: Promise<T> | (() => Promise<T>)): Promise<T> => (typeof x === "function" ? x() : x);
type Counter = { inc: () => number; get: () => number };
function counter(): Counter { let count = 0; return { inc: () => ++count, get: () => count }; }
async function tried(name: string, run: () => Promise<unknown>): Promise<void> {
  try { console.log(name, String(await catchPanic(run))); }
  catch (p) { console.log(name, "| reported:", (p as Error).message.slice(0, 60)); }
}
async function main() {
  await tried("returned, not kept", async () => { const w = async (): Promise<Counter> => { const c = counter(); c.inc(); await null; return c; }; const c = await spawn(w()); return c.inc(); });
  await tried("returned from a map", async () => { const w = async (): Promise<Map<string, () => number>> => { const m = new Map<string, () => number>(); m.set("a", counter().inc); await null; return m; }; const m = await spawn(w()); return m.get("a")!() + m.get("a")!(); });
  await tried("both halves of it", async () => { const w = async (): Promise<(() => number)[]> => { const c = counter(); await null; return [c.inc, c.get]; }; const [inc, get] = await spawn(w()); inc(); inc(); return get(); });
  await tried("as unknown", async () => { const w = async (): Promise<unknown> => { const c = counter(); c.inc(); await null; return c; }; const c = (await spawn(w())) as Counter; return c.inc(); });
  await tried("in an error, not kept", async () => { class E extends Error { constructor(public c: Counter) { super("e"); } } const w = async (): Promise<number> => { const c = counter(); c.inc(); await null; throw new E(c); }; try { return await spawn(w()); } catch (e) { return (e as E).c.inc(); } });
  await tried("three at once", async () => { const w = async (n: number): Promise<Counter> => { const c = counter(); for (let i = 0; i < n; i++) { c.inc(); } await null; return c; }; const cs = await Promise.all([spawn(w(1)), spawn(w(2)), spawn(w(3))]); return cs.map((c) => c.inc()).join(" "); });
  await tried("given and given back", async () => { const w = async (c: Counter): Promise<Counter> => { c.inc(); await null; c.inc(); return c; }; const c = counter(); const d = await spawn(w(c)); return d.inc(); });
  await tried("through two tasks", async () => { const w = async (): Promise<Counter> => { const c = counter(); await null; c.inc(); return c; }; const o = async (): Promise<Counter> => { const c = await spawn(w()); c.inc(); return c; }; return (await spawn(o())).inc(); });
  await tried("a class with one", async () => { class H { constructor(public c: Counter) {} up() { return this.c.inc(); } } const w = async (): Promise<H> => { const h = new H(counter()); h.up(); await null; return h; }; const h = await spawn(w()); return h.up() + h.up(); });
  await tried("a promise kept and awaited twice", async () => { const w = async (): Promise<Counter> => { const c = counter(); await null; return c; }; const p = spawn(w()); const a = await p; const b = await p; a.inc(); return b.get() + b.inc(); });
  await tried("only reads it", async () => { let n = 5; const w = async (): Promise<() => number> => { const k = 3; await null; return () => k + 1; }; n++; return (await spawn(w()))() + n; });
}
main();
