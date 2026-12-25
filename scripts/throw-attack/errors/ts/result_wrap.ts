const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
type R<T> = { ok: true; v: T } | { ok: false; e: unknown };
const wrap = <T>(f: () => T): R<T> => { try { return { ok: true, v: f() }; } catch (e: unknown) { return { ok: false, e }; } };
for (const f of [() => boom(0), () => boom(2), () => raise({ z: 1 })]) { const r = wrap(f); if (r.ok) { line("ok" + r.v); } else { show("r", r.e); line(JSON.stringify(r)); } }
line("end");
export {};
