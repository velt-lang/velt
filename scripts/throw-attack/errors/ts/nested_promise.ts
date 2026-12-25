const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
try { await Promise.resolve(Promise.reject(new Bad(1))); } catch (e: unknown) { show("x", e); }
try { await new Promise<number>((res) => { res(Promise.reject(new Bad(2)) as Promise<number>); }); } catch (e: unknown) { show("res", e); }
try { await Promise.resolve().then(() => Promise.reject(new Bad(3))); } catch (e: unknown) { show("then", e); }
try { await Promise.all([[1, 2].map(async (x) => boom(x))].flat()); } catch (e: unknown) { show("flat", e); }
}
main().then(() => line("end"));
export {};
