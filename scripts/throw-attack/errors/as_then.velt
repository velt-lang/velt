const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
try { await Promise.resolve(1).then((x) => boom(x)); } catch (e: unknown) { show("x", e); }
try { await Promise.resolve(1).then((x) => { throw new Worse(x); }).catch((e: unknown) => { show("c", e); return boom(4); }); } catch (e: unknown) { show("c2", e); }
try { await Promise.resolve(1).finally(() => { boom(5); }); } catch (e: unknown) { show("fin", e); }
line(String(await Promise.reject(new Bad(1)).then(() => 1, (e: unknown) => { show("2nd", e); return 2; })));
}
main().then(() => line("end"));
export {};
