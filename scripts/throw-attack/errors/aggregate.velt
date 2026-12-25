const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
try { await Promise.any([Promise.reject(new Bad(1)), Promise.reject(new Worse(2))]); } catch (e: unknown) { line(String(e instanceof AggregateError)); if (e instanceof AggregateError) { for (const x of e.errors) { show("a", x); } } }
const v: any = { z: 1 }; const g = new AggregateError([v, 1, new Bad(4)], "agg"); try { throw g; } catch (e: any) { line(e.message, String(e.errors[0] === v), String(e.errors.length), String(e.errors[2] instanceof Bad)); }
}
main().then(() => line("end"));
export {};
