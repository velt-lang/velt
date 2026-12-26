const catchPanic = <T>(f: () => Promise<T>) => f(); const spawn = <T>(x: Promise<T> | (() => Promise<T>)): Promise<T> => (typeof x === "function" ? x() : x);
type Counter = { inc: () => number; get: () => number };
function counter(): Counter { let count = 0; return { inc: () => ++count, get: () => count }; }
function pair(): [() => number, () => number] { let count = 0; return [() => ++count, () => count]; }
class K { constructor(public c: Counter, public n: number) {} }
async function tried(name: string, run: () => Promise<unknown>): Promise<void> {
  try { console.log(name, String(await catchPanic(run))); } catch (p) { console.log(name, "| reported"); }
}
async function main() {
  await tried("object, one of two", async () => { const { inc } = counter(); const run = async (n: number): Promise<number> => inc() + n; return await spawn(run(1)); });
  await tried("object, both, one used", async () => { const { inc, get } = counter(); const run = async (n: number): Promise<number> => inc() + n; return await spawn(run(1)); });
  await tried("object, renamed", async () => { const { inc: up } = counter(); const run = async (n: number): Promise<number> => up() + n; return await spawn(run(1)); });
  await tried("object, rest", async () => { const { inc, ...rest } = counter(); const run = async (n: number): Promise<number> => inc() + rest.get() + n; return await spawn(run(1)); });
  await tried("array, first", async () => { const [inc] = pair(); const run = async (n: number): Promise<number> => inc() + n; return await spawn(run(1)); });
  await tried("nested", async () => { const { c: { inc } } = new K(counter(), 1); const run = async (n: number): Promise<number> => inc() + n; return await spawn(run(1)); });
  await tried("a field of a made one", async () => { const c = new K(counter(), 1).c; const run = async (n: number): Promise<number> => c.inc() + n; return await spawn(run(1)); });
  await tried("in a parameter", async () => { const f = async ({ inc }: Counter): Promise<number> => { const run = async (n: number): Promise<number> => inc() + n; return await spawn(run(1)); }; return await f(counter()); });
  await tried("a literal given to spawn", async () => { const { inc } = counter(); return await spawn(async () => inc()); });
}
main();
