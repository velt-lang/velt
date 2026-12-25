const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
function* g(): Generator<number> { try { yield 1; yield 2; } finally { line("fin"); throw new Bad(9); } }
const i = g(); i.next(); try { i.return(0); } catch (e: unknown) { show("x", e); }
line(String(i.next().done)); const j = g(); j.next(); try { j.throw(new Bad(1)); } catch (e: unknown) { show("thr", e); }
const k = g(); try { k.throw(new Bad(2)); } catch (e: unknown) { show("unstarted", e); }
line(String(k.next().done));
line("end");
export {};
