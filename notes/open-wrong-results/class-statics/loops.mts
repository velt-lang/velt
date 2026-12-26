function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static c = 3; static f() { return 1; } } class B extends A { static q = 1; }
const vals: any[] = [B, { x: 1, y: 2 }, [1, 2], "ab", 5, () => 1, null, undefined, new Map([[1, 2]]), new B()];
vals.forEach((v, i) => { const r: string[] = []; if (v != null) { for (const k in v) { if (k === "y") continue; r.push(k); } } console.log(i, r.join(",")); });
const u: unknown = B; for (const k in u as any) { if (k === "q") { (B as any).late = 1; continue; } console.log(k, (u as any)[k]); }
outer: for (const k in B as any) { for (const j in A as any) { if (j === "c") continue outer; } console.log("no"); }
const o: any = B; delete o.late; for (const k in o) console.log(k);
let e: any = { a: 1, b: 2, c: 3 }; for (const k in e) { console.log(k); delete e.b; e.z = 1; }
