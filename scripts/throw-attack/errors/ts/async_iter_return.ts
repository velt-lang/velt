const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const it = { [Symbol.asyncIterator]() { let n = 0; return { async next() { n++; return { value: n, done: n > 3 }; }, async return() { line("ret"); boom(7); return { value: 0, done: true }; } }; } };
async function main(): Promise<void> {
try { for await (const x of it) { line(String(x)); break; } } catch (e: unknown) { show("x", e); }
try { for await (const x of it) { boom(x); } } catch (e: unknown) { show("body", e); }
}
main().then(() => line("end"));
export {};
