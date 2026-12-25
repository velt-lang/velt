const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
class P { constructor(public q: number) {} hi(): string { return "hi" + this.q; } }
const p: any = new P(3);
try { throw p; } catch (e: unknown) { line(String(e === p), String(e instanceof P), String(e instanceof Error), e instanceof P ? e.hi() : "no"); }
line("end");
export {};
