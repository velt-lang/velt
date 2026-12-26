const catchPanic = <T>(f: () => Promise<T>) => f(); const spawn = <T>(x: Promise<T> | (() => Promise<T>)): Promise<T> => (typeof x === "function" ? x() : x);
type Counter = { inc: () => number; get: () => number };
function counter(): Counter { let count = 0; return { inc: () => ++count, get: () => count }; }
async function tried(name: string, run: () => Promise<unknown>): Promise<void> {
  try { console.log(name, String(await catchPanic(run))); } catch (p) { console.log(name, "| reported"); }
}
async function main() {
  await tried("used on the other branch", async () => { const c = counter(); const run = async (n: number): Promise<number> => c.inc() + n; if (process.argv.length < 90) { return await spawn(run(1)); } return c.get(); });
  await tried("asked before, then spawned", async () => { const c = counter(); c.inc(); const run = async (n: number): Promise<number> => c.inc() + n; const g = c.get(); return (await spawn(run(1))) + g; });
  await tried("one part by destructuring", async () => { const { inc } = counter(); const run = async (n: number): Promise<number> => inc() + n; return await spawn(run(1)); });
  await tried("both parts by destructuring", async () => { const { inc, get } = counter(); const run = async (n: number): Promise<number> => inc() + get() + n; return await spawn(run(1)); });
  await tried("one part by a member", async () => { const inc = counter().inc; const run = async (n: number): Promise<number> => inc() + n; return await spawn(run(1)); });
  await tried("spawned in a spawned task", async () => { const c = counter(); const inner = async (n: number): Promise<number> => c.inc() + n; const outer = async (n: number): Promise<number> => (await spawn(inner(n))) * 2; return await spawn(outer(3)); });
  await tried("spawned in a called one", async () => { const c = counter(); const inner = async (n: number): Promise<number> => c.inc() + n; const outer = async (n: number): Promise<number> => (await spawn(inner(n))) * 2; return await outer(3); });
  await tried("a no-argument inner", async () => { const c = counter(); const inner = async (): Promise<number> => c.inc(); const outer = async (): Promise<number> => (await spawn(inner())) * 2; return await spawn(outer()); });
}
main();
