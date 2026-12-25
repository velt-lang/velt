const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
interface Job { run: () => void; name?: string }
class Q { jobs: Job[] = []; add(j: Job): this { this.jobs.push(j); return this; } go(): void { for (const j of this.jobs) { try { j.run(); line("ok"); } catch (e: unknown) { show(j.name ?? "?", e); } } } }
new Q().add({ run: () => {} }).add({ run: () => { boom(1); }, name: "b" }).add({ run: () => { raise("v"); }, name: "v" }).go();
line("end");
export {};
