function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static c = 3; static st() { return 1; } static get g() { return 1; } }
class B extends A {}
class C extends B { static d = 4; static c = 5; static own() { return 2; } }
class D extends C { static st() { return 9; } static override: number = 1; }
for (const [n, K] of [["A", A], ["B", B], ["C", C], ["D", D]] as [string, any][]) show(n, K, ["c", "st", "g", "d", "own", "override"]);
