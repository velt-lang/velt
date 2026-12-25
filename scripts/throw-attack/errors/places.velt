const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
try { if (boom(1)) { line("x"); } } catch (e: unknown) { show("x", e); }
try { while (boom(2)) { line("x"); } } catch (e: unknown) { show("w", e); }
try { switch (boom(3)) { case 0: line("x"); } } catch (e: unknown) { show("s", e); }
try { switch (1) { case boom(4): line("x"); } } catch (e: unknown) { show("case", e); }
try { const a = [0, boom(5)]; line(a.join()); } catch (e: unknown) { show("arr", e); }
try { const a = { k: boom(6) }; line(String(a.k)); } catch (e: unknown) { show("obj", e); }
try { line(String(0 || boom(7))); } catch (e: unknown) { show("or", e); }
try { let q: number | null = null; q ??= boom(8); line(String(q)); } catch (e: unknown) { show("nn", e); }
try { line(String((line("l"), boom(9)))); } catch (e: unknown) { show("comma", e); }
try { for (let i = boom(10); i < 1; i++) { line("x"); } } catch (e: unknown) { show("for", e); }
line("end");
export {};
