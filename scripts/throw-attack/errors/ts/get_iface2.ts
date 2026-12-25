const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
interface I { readonly x: number }
class G implements I { get x(): number { return boom(3); } }
const f = (i: I): number => i.x + 1;
try { line(String(f(new G()))); } catch (e: unknown) { show("x", e); }
try { const { x } = new G() as I; line(String(x)); } catch (e: unknown) { show("des", e); }
line("end");
export {};
