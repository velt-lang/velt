const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const u: any = undefined; const n: any = null; const x: any = 5;
try { u.a; } catch (e: unknown) { show("x", e); }
try { n.a.b; } catch (e: unknown) { show("n", e); }
try { u.a = 1; } catch (e: unknown) { show("set", e); }
try { u(); } catch (e: unknown) { show("call", e); }
try { x.foo(); } catch (e: unknown) { show("m", e); }
try { new x(); } catch (e: unknown) { show("new", e); }
try { const { a } = n; line(String(a)); } catch (e: unknown) { show("des", e); }
try { for (const q of x) { line(String(q)); } } catch (e: unknown) { show("iter", e); }
try { "a" in x; } catch (e: unknown) { show("in", e); }
line("end");
export {};
