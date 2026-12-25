const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
const log: string[] = []; const f = async (n: number): Promise<void> => { log.push("s" + n); try { await null; boom(n); log.push("ok" + n); } catch (e: unknown) { log.push("c" + n); throw e; } finally { log.push("f" + n); } };
const r = await Promise.allSettled([f(1), f(0), f(2)]); line(log.join(), r.map((x) => x.status[0]).join(""));
}
main().then(() => line("end"));
export {};
