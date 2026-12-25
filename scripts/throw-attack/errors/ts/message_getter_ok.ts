const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
class M extends Error { constructor(public n: number) { super("base"); } override get message(): string { return "m" + this.n; } }
try { throw new M(4); } catch (e: unknown) { line((e as Error).message, e instanceof M ? String(e.n) : ""); }
try { throw new M(5); } catch (e: any) { line(e.message, `${e}`); }
line("end");
export {};
