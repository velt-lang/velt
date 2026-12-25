const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
async function main(): Promise<void> {
const vs: any[] = [undefined, null, 0, "", "s", true, [1, 2], { a: 1 }, new Bad(1), new Error("e")] as any[]; const id = (e: unknown, v: any): string => String(Object.is(e, v));
for (const v of vs) { const o: string[] = [];
try { await Promise.all([Promise.resolve(1), Promise.reject(v)]); } catch (e: unknown) { o.push(id(e, v)); }
try { await Promise.race([Promise.reject(v), Promise.resolve(1)]); } catch (e: unknown) { o.push(id(e, v)); }
try { await Promise.any([Promise.reject(v)]); } catch (e: any) { o.push(id(e.errors[0], v), String(e.errors.length), String(e instanceof AggregateError)); }
const s = await Promise.allSettled([Promise.reject(v)]); const r = s[0]; if (r.status === "rejected") { o.push(id(r.reason, v)); }
await new Promise<void>((_, rej) => { rej(v); }).catch((e: unknown) => { o.push(id(e, v)); });
await (async () => { throw v; })().then(() => {}, (e: unknown) => { o.push(id(e, v)); });
await Promise.resolve().then(() => { throw v; }).catch((e: unknown) => { o.push(id(e, v)); });
await Promise.reject(v).finally(() => { o.push("f"); }).catch((e: unknown) => { o.push(id(e, v)); });
line(o.join()); }
}
main().then(() => line("end"));
export {};
