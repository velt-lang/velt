const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const xs = [3, 1, 2]; try { xs.sort((a, b) => { if (a === 2 || b === 2) { throw new Bad(1); } return a - b; }); } catch (e: unknown) { show("x", e); }
line(String(xs.length), [...xs].sort().join()); const out: number[] = []; try { xs.forEach((x) => { out.push(x); boom(out.length > 1 ? 2 : 0); }); } catch (e: unknown) { show("each", e); }
line(String(out.length));
const m = new Map([["a", 1], ["b", 2]]); try { for (const [k, v] of m) { m.delete(k); boom(v); } } catch (e: unknown) { show("map", e); }
line(String(m.size));
line("end");
export {};
