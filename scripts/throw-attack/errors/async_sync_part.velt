const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const f = async (): Promise<number> => { boom(1); return 1; };
async function main(): Promise<void> {
try { const p = f(); line("made"); await p; } catch (e: unknown) { show("x", e); }
let s = "none"; f().catch((e: unknown) => { s = String(e); }); line(s); await null; await null; line(s);
}
main().then(() => line("end"));
export {};
