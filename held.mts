const catchPanic = <T>(f: () => Promise<T>) => f(); const spawn = <T>(x: Promise<T> | (() => Promise<T>)): Promise<T> => (typeof x === "function" ? x() : x);
type Counter = { inc: () => number; get: () => number };
function counter(): Counter { let count = 0; return { inc: () => ++count, get: () => count }; }
async function tried(name: string, run: () => Promise<unknown>): Promise<void> {
  try { console.log(name, String(await catchPanic(run))); }
  catch (p) { console.log(name, "| reported:", (p as Error).message.slice(0, 60)); }
}
async function main() {
  await tried("read after, unknown argument", async () => { const c = counter(); const run = async (o: unknown): Promise<number> => c.inc() + (o as number); return (await spawn(run(1))) * 10 + c.get(); });
  await tried("in a record", async () => { const c = counter(); const r: Record<string, () => number> = { up: c.inc }; const run = async (n: number): Promise<number> => r.up() + n; return (await spawn(run(1))) * 10 + c.get(); });
  await tried("in an array", async () => { const c = counter(); const fs = [c.inc]; const run = async (n: number): Promise<number> => fs[0]() + n; return (await spawn(run(1))) * 10 + c.get(); });
  await tried("in a map", async () => { const c = counter(); const m = new Map<string, () => number>(); m.set("up", c.inc); const run = async (n: number): Promise<number> => m.get("up")!() + n; return (await spawn(run(1))) * 10 + c.get(); });
  await tried("in a class", async () => { class H { constructor(public f: () => number) {} } const c = counter(); const h = new H(c.inc); const run = async (n: number): Promise<number> => h.f() + n; return (await spawn(run(1))) * 10 + c.get(); });
  await tried("bound", async () => { const c = counter(); const add = (a: number, b: number) => c.inc() + a + b; const run = async (n: number): Promise<number> => add(n, 1); return (await spawn(run(1))) * 10 + c.get(); });
  await tried("spread arguments", async () => { const c = counter(); const run = async (...ns: number[]): Promise<number> => c.inc() + ns.length; return (await spawn(run(...[2, 3]))) * 10 + c.get(); });
  await tried("a default argument", async () => { const c = counter(); const run = async (a: number, b: number = c.inc()): Promise<number> => a + b; return (await spawn(run(3))) * 10 + c.get(); });
  await tried("two tasks, one counter", async () => { const c = counter(); const run = async (n: number): Promise<number> => { await null; return c.inc() + n; }; const [a, b] = await Promise.all([spawn(run(0)), spawn(run(0))]); return a + b; });
  await tried("a method, kept", async () => { class H { constructor(public c: Counter) {} async go(k: number): Promise<number> { return this.c.inc() + k; } } const h = new H(counter()); return (await spawn(h.go(1))) * 10 + h.c.get(); });
  await tried("one that awaits first", async () => { const c = counter(); const run = async (n: number): Promise<number> => { await null; return c.inc() + n; }; const p = spawn(run(1)); return c.get() * 100 + (await p) * 10 + c.get(); });
}
main();
