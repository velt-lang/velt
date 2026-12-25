const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
const mk = (v: any): ReadableStream<number> => new ReadableStream<number>({ start(k) { k.enqueue(1); }, pull(k) { k.error(v); } });
for (const v of [new Bad(1), "s", { a: 1 }] as any[]) { const rd = mk(v).getReader(); await rd.read(); try { await rd.read(); line("no"); } catch (e: unknown) { line(String(Object.is(e, v))); } }
const t = new ReadableStream<number>({ async pull() { boom(2); } }); try { await t.getReader().read(); } catch (e: unknown) { show("pull", e); }
const u = new ReadableStream<number>({ start(k) { k.enqueue(1); k.enqueue(2); } }); try { for await (const x of u as any) { boom(x); } } catch (e: unknown) { show("loop", e); }
}
main().then(() => line("end"));
export {};
