const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
class Job { p: Promise<number>; constructor(n: number) { this.p = this.run(n); } async run(n: number): Promise<number> { await null; return boom(n); } }
const js = [new Job(1), new Job(0)]; for (const j of js) { try { line(String(await j.p)); } catch (e: unknown) { show("j", e); } }
const m = new Map<string, Promise<number>>(); m.set("a", js[0].p); try { await m.get("a")!; } catch (e: unknown) { show("m", e); }
try { await js[0].p; } catch (e: unknown) { show("again", e); }
}
main().then(() => line("end"));
export {};
