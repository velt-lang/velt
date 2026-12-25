const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const f = (...n: number[]): number => n.length;
function* g(): Generator<number> { yield 1; boom(2); }
class K { constructor(...n: number[]) { line("ctor" + n.length); } }
try { line(String(f(...g()))); } catch (e: unknown) { show("x", e); }
try { new K(...g()); } catch (e: unknown) { show("new", e); }
try { const xs = [0, ...g()]; line(String(xs.length)); } catch (e: unknown) { show("arr", e); }
line("end");
export {};
