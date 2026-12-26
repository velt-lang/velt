const catchPanic = <T>(f: () => Promise<T>) => f(); const spawn = <T>(x: Promise<T> | (() => Promise<T>)): Promise<T> => (typeof x === "function" ? x() : x);
type Counter = { inc: () => number; get: () => number };
function counter(): Counter { let count = 0; return { inc: () => ++count, get: () => count }; }
async function tried(name: string, run: () => Promise<unknown>): Promise<void> {
  try { console.log(name, String(await catchPanic(run))); }
  catch (p) { console.log(name, "| reported:", (p as Error).message.slice(0, 60)); }
}
class Holder { constructor(public c: Counter, public n: number) {} 
  async go(k: number): Promise<number> { await null; this.n += this.c.inc(); return this.n + k; } }
async function go(run: (n: number) => Promise<number>): Promise<number> { return await spawn(run(1)); }
async function main() {
  await tried("a branch", async () => { const c = counter(); c.inc(); const run = async (n: number): Promise<number> => c.inc() + n;
    if (c.get() === 1) { return await spawn(run(1)); } return c.get(); });
  await tried("in try with finally", async () => { let log = ""; const c = counter(); const run = async (n: number): Promise<number> => { await null; return c.inc() + n; };
    try { return await spawn(run(1)); } catch (e) { log += "x"; return -1; } finally { log += "f"; } });
  await tried("a loop left after it", async () => { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; let r = 0;
    for (let i = 0; i < 3; i++) { if (i === 1) { r = await spawn(run(i)); break; } } return r; });
  await tried("two tasks, each its own", async () => { const a = counter(); const b = counter();
    const f = async (n: number): Promise<number> => { await null; return a.inc() + n; }; const g = async (n: number): Promise<number> => { await null; return b.inc() * 10 + n; };
    const [x, y] = await Promise.all([spawn(f(1)), spawn(g(2))]); return `${x} ${y}`; });
  await tried("through a helper", async () => { const c = counter(); c.inc(); return await go(async (n) => c.inc() + n); });
  await tried("only a part kept", async () => { const { inc } = counter(); const run = async (n: number): Promise<number> => { inc(); return inc() + n; }; return await spawn(run(1)); });
  await tried("a method", async () => { const h = new Holder(counter(), 5); return await spawn(h.go(2)); });
  await tried("from an array taken out", async () => { const all = [counter(), counter()]; const c = all.pop()!; const run = async (n: number): Promise<number> => c.inc() + n; const r = await spawn(run(1)); return r + all[0].get(); });
  await tried("spawned again inside", async () => { const c = counter(); const inner = async (n: number): Promise<number> => c.inc() + n;
    const outer = async (n: number): Promise<number> => { await null; return (await spawn(inner(n))) * 2; }; return await spawn(outer(3)); });
  await tried("a list of functions", async () => { const c = counter(); const fs = [c.inc, c.inc, c.get]; const run = async (k: number): Promise<number> => { let t = k; for (const f of fs) { t = t * 10 + f(); } return t; }; return await spawn(run(1)); });
  await tried("throws", async () => { const c = counter(); const run = async (k: number): Promise<number> => { c.inc(); if (k > 0) { throw new Error("no " + c.get()); } return 1; }; try { return await spawn(run(1)); } catch (e) { return (e as Error).message; } });
  await tried("a record made in the call", async () => { const c = counter(); const run = async (o: { p: Promise<number>; k: number }): Promise<number> => (await o.p) * 10 + c.inc() + o.k; const late = async (): Promise<number> => { await null; return 4; }; return await spawn(run({ p: late(), k: 1 })); });
  await tried("spread arguments", async () => { const c = counter(); const run = async (...ns: number[]): Promise<number> => { let t = c.inc(); for (const n of ns) { t = t * 10 + n; } return t; }; return await spawn(run(...[2, 3])); });
  await tried("a default argument", async () => { const c = counter(); const run = async (a: number, b: number = c.inc()): Promise<number> => a * 10 + b + c.inc(); return await spawn(run(3)); });
  await tried("a map of strings", async () => { const m = new Map<string, number>(); m.set("a", 1); const run = async (k: number): Promise<number> => { m.set("b", k); return m.size; }; return await spawn(run(1)); });
  await tried("not awaited at once", async () => { const c = counter(); const run = async (n: number): Promise<number> => { await null; return c.inc() + n; }; const p = spawn(run(5)); let t = 0; for (let i = 0; i < 1000; i++) { t += i; } return (await p) + t; });
}
main();
