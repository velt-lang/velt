const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
const vs: any[] = [undefined, null, 0, NaN, "", "s", true, [1, 2], { a: 1 }];
const f = async (v: any): Promise<void> => { await null; throw v; };
for (const v of vs) { try { await f(v); } catch (e: unknown) { line(typeof e, String(Object.is(e, v))); } await f(v).catch((e: unknown) => { line("c", String(Object.is(e, v))); }); await f(v).then(() => {}, (e: any) => { line("t", String(Object.is(e, v))); }); }
const s = await Promise.allSettled(vs.map((v) => f(v))); line(s.map((r, i) => String(r.status === "rejected" && Object.is(r.reason, vs[i]))).join());
}
main().then(() => line("end"));
export {};
