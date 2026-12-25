const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const f = (a: number, b: number = boom(2)): number => a + b;
function g({ x = boom(3) }: { x?: number }): number { return x; }
class K { constructor(public q: number = boom(4)) {} }
try { line(String(f(1))); } catch (e: unknown) { show("x", e); }
try { line(String(g({}))); } catch (e: unknown) { show("des", e); }
try { new K(); } catch (e: unknown) { show("ctor", e); }
line(String(f(1, 1)), String(g({ x: 1 })));
line("end");
export {};
