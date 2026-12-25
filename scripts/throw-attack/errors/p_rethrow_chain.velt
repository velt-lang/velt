const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
const v: any = { k: 1 }; const a = async (): Promise<void> => { throw v; }; const b = async (): Promise<void> => { try { await a(); } catch (e: unknown) { throw e; } }; const d = async (): Promise<void> => { try { await b(); } finally { line("f"); } };
try { await d(); } catch (e: unknown) { line(String(e === v)); }
let kept: unknown = null; await d().catch((e: unknown) => { kept = e; }); line(String(kept === v)); try { throw kept; } catch (e: unknown) { line(String(e === v)); }
}
main().then(() => line("end"));
export {};
