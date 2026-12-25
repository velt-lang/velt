const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
try { raise({ a: 1, b: 2 }); } catch (e: any) { line(Object.keys(e).join(), String("a" in e), JSON.stringify({ ...e }), String(Object.keys(new Bad(1)).join())); e.c = 3; line(JSON.stringify(e)); }
try { throw new Bad(3); } catch (e: any) { line(JSON.stringify({ ...e }), Object.keys(e).join()); }
line("end");
export {};
