const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const t: Record<string, (n: number) => number> = { b: boom, c: (n) => boom(n + 1) };
const m = new Map<string, () => number>([["k", () => boom(5)]]);
try { line(String(t["b"](1))); } catch (e: unknown) { show("x", e); }
try { line(String(t.c(1))); } catch (e: unknown) { show("c", e); }
try { line(String(m.get("k")!())); } catch (e: unknown) { show("map", e); }
try { line(String([boom][0](3))); } catch (e: unknown) { show("arr", e); }
line("end");
export {};
