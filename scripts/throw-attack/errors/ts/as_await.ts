const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const f = async (n: number): Promise<number> => { await null; return boom(n); };
async function main(): Promise<void> {
try { await f(1); } catch (e: unknown) { show("x", e); }
try { await Promise.all([f(0), f(2), f(3)]); } catch (e: unknown) { show("all", e); }
try { await Promise.any([f(2), f(3)]); } catch (e: unknown) { show("any", e); }
try { await Promise.race([f(4), f(0)]); } catch (e: unknown) { show("race", e); }
const s = await Promise.allSettled([f(0), f(5)]); for (const r of s) { if (r.status === "rejected") { show("set", r.reason); } else { line(String(r.value)); } }
}
main().then(() => line("end"));
export {};
