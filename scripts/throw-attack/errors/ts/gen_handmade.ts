const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const it = { [Symbol.iterator]() { let n = 0; return { next() { n++; if (n > 2) { throw new Bad(n); } return { value: n, done: false }; }, return() { line("ret"); return { value: 0, done: true }; } }; } };
try { for (const x of it) { line(String(x)); } } catch (e: unknown) { show("x", e); }
try { for (const x of it) { boom(x); } } catch (e: unknown) { show("body", e); }
line("end");
export {};
