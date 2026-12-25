const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
class E2 extends Error { say(): string { return "say" + this.message; } get kind(): string { return "k"; } }
try { throw new E2("m"); } catch (e: unknown) { if (e instanceof E2) { line(e.say(), e.kind); } }
try { throw new E2("m"); } catch (e: any) { line(e.say(), e.kind, e.message); }
line("end");
export {};
