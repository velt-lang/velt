const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
let rej: (e: unknown) => void = () => {}; const p = new Promise<number>((_, r) => { rej = r; }); setTimeout(() => { rej({ d: 1 }); }, 1);
try { await p; } catch (e: unknown) { line(JSON.stringify(e)); }
const w = (Promise as any).withResolvers ? 1 : 0; line(String(w));
}
main().then(() => line("end"));
export {};
