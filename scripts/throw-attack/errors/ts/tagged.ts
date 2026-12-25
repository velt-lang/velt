const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const tag = (s: TemplateStringsArray, ...v: number[]): string => s.join("_") + boom(v[0]);
try { line(tag`a${1}b`); } catch (e: unknown) { show("x", e); }
try { line(`x${boom(2)}`); } catch (e: unknown) { show("plain", e); }
try { line(tag`a${boom(3)}b`); } catch (e: unknown) { show("arg", e); }
line("end");
export {};
