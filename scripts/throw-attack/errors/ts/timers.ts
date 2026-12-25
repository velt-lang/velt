const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
await new Promise<void>((res) => { setTimeout(() => { try { boom(1); } catch (e: unknown) { show("t", e); } res(); }, 1); });
await new Promise<void>((res) => { queueMicrotask(() => { try { raise(3); } catch (e: unknown) { show("q", e); } res(); }); });
try { await Promise.race([new Promise<number>((_, rej) => { setTimeout(() => { rej(new Bad(2)); }, 2); }), new Promise<number>((r) => { setTimeout(() => { r(1); }, 40); })]); } catch (e: unknown) { show("race", e); }
}
main().then(() => line("end"));
export {};
