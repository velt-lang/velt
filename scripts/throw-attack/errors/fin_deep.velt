const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const log: string[] = []; const f = (n: number): string => { try { try { boom(n); return "r"; } catch (e: unknown) { log.push("c" + String(e)); if (n > 1) { throw e; } return "h"; } finally { log.push("f1"); } } finally { log.push("f2"); } };
for (const n of [0, 1, 2]) { try { log.push(f(n)); } catch (e: unknown) { log.push("o" + String(e)); } }
line(log.join("|"));
line("end");
export {};
