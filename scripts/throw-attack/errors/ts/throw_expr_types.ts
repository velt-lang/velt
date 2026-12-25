const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
abstract class Base extends Error { abstract readonly tag: string; }
class NotFound extends Base { readonly tag = "nf"; }
class Denied extends Base { readonly tag = "dn"; constructor(readonly who: string) { super("denied " + who); } }
const f = (n: number): void => { if (n === 1) { throw new NotFound("x"); } if (n === 2) { throw new Denied("me"); } raise(n); };
for (const n of [1, 2, 3]) { try { f(n); } catch (e: unknown) { if (e instanceof Denied) { line(e.tag, e.who, e.message); } else if (e instanceof Base) { line(e.tag, e.message); } else { line("other", String(e)); } } }
line("end");
export {};
