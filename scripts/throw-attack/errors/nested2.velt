const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
const no = (n: number): Promise<number> => Promise.reject(new Bad(n));
try { await Promise.resolve(no(1)); } catch (e: unknown) { show("x", e); }
try { await new Promise<number>((res) => { res(no(2)); }); } catch (e: unknown) { show("res", e); }
try { await Promise.resolve().then(() => no(3)); } catch (e: unknown) { show("then", e); }
try { await Promise.all([no(4), no(5)]); } catch (e: unknown) { show("all", e); }
try { await (async () => { try { return await no(6); } finally { line("f"); } })(); } catch (e: unknown) { show("fin", e); }
}
main().then(() => line("end"));
export {};
