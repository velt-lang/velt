const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const xs: any = [1, 2];
try { xs.map((x: any) => boom(x)); } catch (e: unknown) { show("x", e); }
try { xs.forEach((x: any) => { raise("f" + x); }); } catch (e: unknown) { show("each", e); }
try { xs.sort(() => { throw new Bad(3); }); } catch (e: unknown) { show("sort", e); }
try { const s: any = "ab"; s.replace("a", () => { throw new Bad(4); }); } catch (e: unknown) { show("rep", e); }
try { const m: any = new Map([[1, 2]]); m.forEach(() => { throw new Bad(5); }); } catch (e: unknown) { show("map", e); }
line("end");
export {};
