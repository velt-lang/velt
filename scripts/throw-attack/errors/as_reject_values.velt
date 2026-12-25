const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
for (const v of [undefined, null, 0, "", "s", [1], { a: 1 }] as any[]) { try { await Promise.reject(v); } catch (e: unknown) { show("x", e); }
}
const o: any = { a: 1 }; try { await Promise.reject(o); } catch (e: unknown) { line(String(e === o)); }
await Promise.reject(o).catch((e: unknown) => { line("c", String(e === o)); });
const r = await Promise.allSettled([Promise.reject(o)]); line(String((r[0] as any).reason === o));
try { await Promise.any([Promise.reject(o), Promise.reject(1)]); } catch (e: any) { line(e.constructor.name, String(e.errors[0] === o), String(e.errors[1])); }
}
main().then(() => line("end"));
export {};
