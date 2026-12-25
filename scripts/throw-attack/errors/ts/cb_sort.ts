const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
try { [3, 1, 2].sort((a, b) => boom(a) - b); } catch (e: unknown) { show("x", e); }
try { [1].map(boom); } catch (e: unknown) { show("map", e); }
try { [1].forEach((x) => { boom(x); }); } catch (e: unknown) { show("each", e); }
try { [1, 2].reduce((a, x) => a + boom(x), 0); } catch (e: unknown) { show("red", e); }
try { [1].flatMap((x) => [boom(x)]); } catch (e: unknown) { show("flat", e); }
try { Array.from([1], (x) => boom(x)); } catch (e: unknown) { show("from", e); }
try { [1, 2].some((x) => boom(x) > 1); } catch (e: unknown) { show("some", e); }
try { [1].toSorted((a, b) => a - b).findLast((x) => boom(x) > 0); } catch (e: unknown) { show("last", e); }
line("end");
export {};
