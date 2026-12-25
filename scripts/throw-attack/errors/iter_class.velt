const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
class It implements Iterator<number> { n = 0; next(): IteratorResult<number> { this.n++; if (this.n > 2) { throw new Bad(this.n); } return { value: this.n, done: false }; } return(): IteratorResult<number> { line("ret"); return { value: 0, done: true }; } }
class Src implements Iterable<number> { [Symbol.iterator](): Iterator<number> { return new It(); } }
try { for (const x of new Src()) { line(String(x)); } } catch (e: unknown) { show("x", e); }
try { for (const x of new Src()) { boom(x); } } catch (e: unknown) { show("body", e); }
try { line([...new Src()].join()); } catch (e: unknown) { show("spr", e); }
try { const [a] = new Src(); line(String(a)); boom(a); } catch (e: unknown) { show("des", e); }
try { new Set(new Src()); } catch (e: unknown) { show("set", e); }
try { Array.from(new Src(), (x) => x); } catch (e: unknown) { show("from", e); }
line("end");
export {};
