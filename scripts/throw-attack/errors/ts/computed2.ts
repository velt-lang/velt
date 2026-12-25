const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
try { const o: Record<string, number> = { ["a" + boom(1)]: 1 }; line(String(o)); } catch (e: unknown) { show("x", e); }
try { const o: Record<string, number> = {}; o["a" + boom(2)] = 1; } catch (e: unknown) { show("w", e); }
try { const xs = [1]; xs[boom(3)] = 2; } catch (e: unknown) { show("i", e); }
try { const xs = [1]; xs[0] += boom(4); } catch (e: unknown) { show("add", e); }
line("end");
export {};
