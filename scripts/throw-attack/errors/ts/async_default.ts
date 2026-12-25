const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function f(a: number = boom(1)): Promise<number> { return a; }
const g = async ({ x = boom(2) }: { x?: number }): Promise<number> => x;
function* h(a: number = boom(3)): Generator<number> { yield a; }
async function main(): Promise<void> {
let p: Promise<number> | null = null; try { p = f(); line("made"); } catch (e: unknown) { show("x", e); }
try { if (p) { await p; } } catch (e: unknown) { show("aw", e); }
try { const q = g({}); line("made"); await q; } catch (e: unknown) { show("des", e); }
try { const i = h(); line("made"); i.next(); } catch (e: unknown) { show("gen", e); }
}
main().then(() => line("end"));
export {};
