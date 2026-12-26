const catchPanic = <T>(f: () => Promise<T>) => f(); const spawn = <T>(x: Promise<T> | (() => Promise<T>)): Promise<T> => (typeof x === "function" ? x() : x);
type Counter = { inc: () => number; get: () => number };
function counter(): Counter { let count = 0; return { inc: () => ++count, get: () => count }; }
async function tried(name: string, run: () => Promise<unknown>): Promise<void> {
  try { console.log(name, String(await catchPanic(run))); }
  catch (p) { console.log(name, "| reported:", (p as Error).message.slice(0, 60)); }
}
const later = async (n: number, turns: number): Promise<number> => { for (let i = 0; i < turns; i++) { await null; } return n; };
const words = async (n: number): Promise<string[]> => { await null; return ["a long word on the heap " + n, "b"]; };
const fails = async (): Promise<number> => { await null; throw new Error("no luck"); };
async function main() {
  await tried("pending, both await", async () => { const p = later(5, 3); const run = async (n: number): Promise<number> => (await p) + n; const q = spawn(run(1)); return (await p) * 10 + (await q); });
  await tried("settled, both await", async () => { const p = later(5, 1); await p; const run = async (n: number): Promise<number> => (await p) + n; const q = spawn(run(1)); return (await p) * 10 + (await q); });
  await tried("awaited after the spawn", async () => { const p = later(5, 40); const run = async (n: number): Promise<number> => (await p) + n; const r = await spawn(run(1)); return r * 10 + (await p); });
  await tried("three tasks, one promise", async () => { const p = later(2, 5); const run = async (n: number): Promise<number> => (await p) * n; const rs = await Promise.all([spawn(run(1)), spawn(run(2)), spawn(run(3))]); return rs.join(" ") + " " + (await p); });
  await tried("strings", async () => { const p = words(1); const run = async (n: number): Promise<number> => (await p)[0].length + n; const q = spawn(run(1)); return (await p).join("+") + (await q); });
  await tried("rejects, both told", async () => { const p = fails(); const run = async (n: number): Promise<string> => { try { return "" + ((await p) + n); } catch (e) { return "task " + (e as Error).message; } }; const q = spawn(run(1)); let own = ""; try { await p; } catch (e) { own = "own " + (e as Error).message; } return own + ", " + (await q); });
  await tried("in an array", async () => { const ps = [later(1, 2), later(2, 4), later(3, 0)]; const run = async (n: number): Promise<number> => { let t = n; for (const x of await Promise.all(ps)) { t = t * 10 + x; } return t; }; const q = spawn(run(9)); let own = 0; for (const p of ps) { own += await p; } return own + " " + (await q); });
  await tried("in an object", async () => { const o = { p: later(7, 3), name: "o" }; const run = async (n: number): Promise<string> => o.name + ((await o.p) + n); const q = spawn(run(1)); return (await o.p) + " " + (await q); });
  await tried("task ends first, promise later", async () => { const p = later(4, 200); const run = async (n: number): Promise<number> => { const r = await Promise.race([p, later(n, 1)]); return r; }; const r = await spawn(run(1)); return r * 10 + (await p); });
  await tried("maker is done with it", async () => { const go = async (): Promise<number> => { const p = later(6, 10); const run = async (n: number): Promise<number> => (await p) + n; return await spawn(run(1)); }; return await go(); });
  await tried("spawned in a spawned one", async () => { const p = later(3, 8); const inner = async (n: number): Promise<number> => (await p) + n; const outer = async (n: number): Promise<number> => (await spawn(inner(n))) + (await p); const q = spawn(outer(1)); return (await q) * 10 + (await p); });
  await tried("a promise of a spawned call", async () => { const p = spawn(later(8, 3)); const run = async (n: number): Promise<number> => (await p) + n; const q = spawn(run(1)); return (await p) * 10 + (await q); });
  await tried("many", async () => { let t = 0; for (let i = 0; i < 200; i++) { const p = words(i); const run = async (n: number): Promise<number> => (await p)[0].length + n; const q = spawn(run(1)); t += (await p)[1].length + (await q); } return t; });
}
main();
