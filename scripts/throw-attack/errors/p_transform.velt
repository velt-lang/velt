const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
const t = new TransformStream<number, number>({ transform(x, k) { k.enqueue(boom(x)); } }); const w = t.writable.getWriter(); const r = t.readable.getReader(); w.write(1).catch(() => {}); try { await r.read(); } catch (e: unknown) { show("x", e); }
}
main().then(() => line("end"));
export {};
