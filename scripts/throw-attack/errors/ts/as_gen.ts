const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function* g(n: number): AsyncGenerator<number> { try { yield 1; boom(n); yield 2; } finally { line("fin"); } }
async function main(): Promise<void> {
try { for await (const x of g(3)) { line(String(x)); } } catch (e: unknown) { show("x", e); }
try { for await (const x of g(0)) { boom(x); } } catch (e: unknown) { show("body", e); }
try { for await (const x of [Promise.resolve(1), Promise.reject(new Bad(6))]) { line(String(x)); } } catch (e: unknown) { show("arr", e); }
}
main().then(() => line("end"));
export {};
