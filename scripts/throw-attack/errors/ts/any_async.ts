const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const f: any = async (n: number) => { await null; if (n > 1) { raise({ n }); } return boom(n); };
async function main(): Promise<void> {
try { await f(1); } catch (e: unknown) { show("x", e); }
try { await f(2); } catch (e: unknown) { show("val", e); }
await f(1).catch((e: any) => { show("c", e); });
const r: any = await f(2).then(() => 0, (e: any) => e.n); line(String(r));
const s: any = await Promise.allSettled([f(1), f(2)]); line(s[0].reason.message, String(s[1].reason.n));
}
main().then(() => line("end"));
export {};
