const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
for (const x of [new Worse(1), new Bad(2), new Error("p"), new TypeError("t")]) { try { throw x; } catch (e: unknown) { show("h", e); if (e instanceof Worse) { line(e.extra); } else if (e instanceof Bad) { line("b" + e.code); } else if (e instanceof TypeError) { line("tt"); } } }
line("end");
export {};
