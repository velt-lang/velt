const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
await Promise.reject(new Bad(1)).catch((e: any) => { line("code" + e.code); });
await Promise.reject(new Bad(2)).catch((e: Error) => { line(e.message, String(e instanceof Bad)); });
await Promise.reject(new Bad(3)).then(() => {}, (e) => { line(String(e instanceof Bad)); });
const v: any = "s"; await Promise.reject(v).catch((e: any) => { line(typeof e, String(e)); });
const r = await Promise.reject(v).then(() => "a", () => { throw new Bad(5); }).catch((e: unknown) => { show("h", e); return "b"; }); line(r);
}
main().then(() => line("end"));
export {};
