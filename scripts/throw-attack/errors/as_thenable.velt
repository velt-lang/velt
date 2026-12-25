const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const t: any = { then(res: any, rej: any) { rej(new Bad(3)); } };
const u: any = { then() { throw new Bad(4); } };
async function main(): Promise<void> {
try { await t; } catch (e: unknown) { show("x", e); }
try { await u; } catch (e: unknown) { show("u", e); }
}
main().then(() => line("end"));
export {};
