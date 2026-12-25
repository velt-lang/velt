const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
function retry<T>(n: number, f: (i: number) => T): T { let last: unknown; for (let i = 0; i < n; i++) { try { return f(i); } catch (e: unknown) { last = e; } } throw last; }
line(String(retry(3, (i) => boom(1 - i))));
try { retry(2, (i) => boom(i + 1)); } catch (e: unknown) { show("x", e); }
try { retry(2, () => { raise({ q: 1 }); }); } catch (e: unknown) { show("val", e); }
try { retry(0, () => 1); } catch (e: unknown) { show("none", e); }
line("end");
export {};
