const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const f: any = () => { throw new Bad(1); };
try { f(); } catch (e: unknown) { show("x", e); }
try { f.call(null); } catch (e: unknown) { show("call", e); }
try { f.apply(null, []); } catch (e: unknown) { show("apply", e); }
try { f.bind(null)(); } catch (e: unknown) { show("bind", e); }
try { Reflect.apply(f, null, []); } catch (e: unknown) { show("refl", e); }
line("end");
export {};
