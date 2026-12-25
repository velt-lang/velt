const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const k = (a: number) => (b: number) => (d: number): number => boom(a + b + d);
const comp = <A2, B2, D2>(f: (a: A2) => B2, g: (b: B2) => D2) => (a: A2): D2 => g(f(a));
const one = comp((x: number): number => boom(x), (y: number): string => String(y));
const two = comp((x: number): number => x, (y: number): string => boom(y) + "");
try { line(String(k(1)(1)(1))); } catch (e: unknown) { show("x", e); }
try { line(one(4)); } catch (e: unknown) { show("one", e); }
try { line(two(5)); } catch (e: unknown) { show("two", e); }
line("end");
export {};
