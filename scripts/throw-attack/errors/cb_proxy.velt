const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const p: any = new Proxy({}, { get: (t, k) => { throw new Bad(1); }, set: () => { throw new Bad(2); }, has: () => { throw new Bad(3); }, deleteProperty: () => { throw new Bad(4); }, ownKeys: () => { throw new Bad(5); } });
try { p.x; } catch (e: unknown) { show("x", e); }
try { p.x = 1; } catch (e: unknown) { show("set", e); }
try { "x" in p; } catch (e: unknown) { show("has", e); }
try { delete p.x; } catch (e: unknown) { show("del", e); }
try { Object.keys(p); } catch (e: unknown) { show("keys", e); }
try { ({ ...p }); } catch (e: unknown) { show("spr", e); }
line("end");
export {};
