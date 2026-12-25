const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
const v: any = "s"; await Promise.reject(v).catch((e) => { line("h"); }); try { await Promise.reject(new Bad(4)); } catch (e) { if (e instanceof Bad) { line("b" + e.code); } }
const r = await Promise.reject(new Bad(5)).then(() => 0).catch((e) => (e instanceof Bad ? e.code : -1)); line(String(r));
}
main().then(() => line("end"));
export {};
