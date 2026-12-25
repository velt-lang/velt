const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const o: any = { a: 1 }; const f = (): number => { try { throw o; } finally { line("f"); } };
try { f(); } catch (e: unknown) { line(String(e === o)); }
try { try { throw o; } catch { throw "z" as any; } } catch (e: unknown) { line(String(e)); }
line("end");
export {};
