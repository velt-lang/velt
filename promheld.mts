const catchPanic = <T>(f: () => Promise<T>) => f(); const spawn = <T>(x: Promise<T> | (() => Promise<T>)): Promise<T> => (typeof x === "function" ? x() : x);
type Counter = { inc: () => number; get: () => number };
function counter(): Counter { let count = 0; return { inc: () => ++count, get: () => count }; }
async function tried(name: string, run: () => Promise<unknown>): Promise<void> {
  try { console.log(name, String(await catchPanic(run))); }
  catch (p) { console.log(name, "| reported:", (p as Error).message.slice(0, 60)); }
}
async function main() {
  await tried("a promise of a closure, both use it", async () => { const mk = async (): Promise<Counter> => { await null; return counter(); }; const p = mk(); const run = async (n: number): Promise<number> => (await p).inc() + n; const q = spawn(run(1)); const c = await p; const r = await q; return r * 10 + c.get(); });
  await tried("the same, settled", async () => { const mk = async (): Promise<Counter> => counter(); const p = mk(); const c = await p; const run = async (n: number): Promise<number> => (await p).inc() + n; const r = await spawn(run(1)); return r * 10 + c.get(); });
  await tried("an object of it is changed", async () => { const mk = async (): Promise<{ n: number }> => { await null; return { n: 1 }; }; const p = mk(); const o = await p; const run = async (k: number): Promise<number> => (await p).n + k; const r = await spawn(run(1)); return r * 10 + o.n; });
}
main();
