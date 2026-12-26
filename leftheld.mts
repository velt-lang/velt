type bool = boolean; const sleep = (n: number) => new Promise((r) => setTimeout(r, n)); function channel<T>() { const q: T[] = []; const w: ((v: T) => void)[] = []; return { async send(v: T) { const r = w.shift(); if (r) r(v); else q.push(v); }, receive(): Promise<T> { return q.length ? Promise.resolve(q.shift()!) : new Promise((r) => w.push(r)); } }; }
const catchPanic = <T>(f: () => Promise<T>) => f(); const spawn = <T>(x: Promise<T> | (() => Promise<T>)): Promise<T> => (typeof x === "function" ? x() : x);
type Counter = { inc: () => number; get: () => number };
function counter(): Counter { let count = 0; return { inc: () => ++count, get: () => count }; }
async function tried(name: string, run: () => Promise<unknown>): Promise<void> {
  try { console.log(name, String(await catchPanic(run))); }
  catch (p) { console.log(name, "| reported:", (p as Error).message.slice(0, 60)); }
}
const kept: Counter[] = [];
async function main() {
  await tried("kept in the module", async () => { const w = async (): Promise<Counter> => { const c = counter(); kept.push(c); await null; return c; }; const c = await spawn(w()); c.inc(); return kept[kept.length - 1].get(); });
  await tried("kept by its own task, which goes on", async () => { const go = channel<number>(); const said = channel<number>(); const w = async (): Promise<Counter> => { const c = counter(); void spawn((async () => { await go.receive(); await said.send(1); })()); await null; return c; }; const c = await spawn(w()); await go.send(1); await said.receive(); return c.inc(); });
  await tried("in an error it keeps", async () => { class E extends Error { constructor(public c: Counter) { super("e"); } } const w = async (): Promise<number> => { const c = counter(); kept.push(c); await null; throw new E(c); }; try { return await spawn(w()); } catch (e) { return (e as E).c.inc() * 10 + kept[kept.length - 1].get(); } });
  await tried("as unknown, settled before", async () => { const w = async (): Promise<unknown> => { const c = counter(); kept.push(c); return c; }; const p = spawn(w()); for (let i = 0; i < 20; i++) { await sleep(1); } const c = (await p) as Counter; c.inc(); return kept[kept.length - 1].get(); });
  await tried("in all", async () => { const w = async (k: bool): Promise<Counter> => { const c = counter(); if (k) { kept.push(c); } await null; return c; }; const cs = await Promise.all([spawn(w(false)), spawn(w(true))]); cs[1].inc(); return kept[kept.length - 1].get(); });
  await tried("goes on after all that", async () => { const w = async (): Promise<number> => { await null; return 7; }; return await spawn(w()); });
}
main();
