const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
try { [2, 1].sort(() => raise({ s: 1 })); } catch (e: unknown) { show("sort", e); }
try { [1].map(() => raise("m")); } catch (e: unknown) { show("map", e); }
try { "a".replace(/a/, () => raise(5)); } catch (e: unknown) { show("rep", e); }
try { [1, 2].reduce((a) => { raise(null); return a; }); } catch (e: unknown) { show("reduce", e); }
try { Array.from([1], () => raise(undefined)); } catch (e: unknown) { show("from", e); }
try { [1].find(() => raise([1])); } catch (e: unknown) { show("find", e); }
try { [1].every(() => raise(true)); } catch (e: unknown) { show("every", e); }
try { [1].flatMap(() => raise("fm")); } catch (e: unknown) { show("flat", e); }
try { [2, 1].toSorted(() => raise("ts")); } catch (e: unknown) { show("ts", e); }
try { new Map([[1, 1]]).forEach(() => { raise("me"); }); } catch (e: unknown) { show("mapeach", e); }
try { new Array(3).fill(0).map((_, i) => (i === 2 ? raise(i) : i)); } catch (e: unknown) { show("fill", e); }
line("end");
export {};
