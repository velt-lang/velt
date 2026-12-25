const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
abstract class V { abstract go(n: number): any; all(n: number): any[] { const out: any[] = []; for (const k of [0, n]) { try { out.push(this.go(k)); } catch (e: unknown) { out.push(e); } } return out; } }
class V1 extends V { go(n: number): any { return boom(n); } }
class V2 extends V { go(n: number): any { if (n) { raise({ n }); } return "z"; } }
for (const v of [new V1(), new V2()]) { const r = v.all(3); line(String(r[0]), r[1] instanceof Bad ? "bad" : JSON.stringify(r[1])); }
line("end");
export {};
