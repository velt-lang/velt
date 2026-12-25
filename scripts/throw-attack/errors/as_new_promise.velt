const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
try { await new Promise<number>((res) => { res(boom(3)); }); } catch (e: unknown) { show("x", e); }
try { await new Promise<number>((_, rej) => { setTimeout(() => { rej(new Bad(4)); }, 1); }); } catch (e: unknown) { show("late", e); }
try { await new Promise<number>((res, rej) => { res(1); rej(new Bad(4)); throw new Bad(5); }); } catch (e: unknown) { show("won", e); }
}
main().then(() => line("end"));
export {};
