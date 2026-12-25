const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const k = (a: number) => (b: number) => (c2: number): number => boom(a + b + c2);
const comp = <A, B, C2>(f: (a: A) => B, g: (b: B) => C2) => (a: A): C2 => g(f(a));
try { line(String(k(1)(1)(1))); } catch (e: unknown) { show("x", e); }
try { line(comp((x: number) => boom(x), String)(4)); } catch (e: unknown) { show("comp", e); }
try { line(comp((x: number) => x, (y) => boom(y) + "")(5)); } catch (e: unknown) { show("comp2", e); }
line("end");
export {};
