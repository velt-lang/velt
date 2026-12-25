const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
class Ai implements AsyncIterableIterator<number> { n = 0; async next(): Promise<IteratorResult<number>> { this.n++; if (this.n > 2) { throw new Bad(this.n); } return { value: this.n, done: false }; } async return(): Promise<IteratorResult<number>> { line("ret"); return { value: 0, done: true }; } [Symbol.asyncIterator](): AsyncIterableIterator<number> { return this; } }
async function main(): Promise<void> {
try { for await (const x of new Ai()) { line(String(x)); } } catch (e: unknown) { show("x", e); }
try { for await (const x of new Ai()) { boom(x); } } catch (e: unknown) { show("body", e); }
}
main().then(() => line("end"));
export {};
