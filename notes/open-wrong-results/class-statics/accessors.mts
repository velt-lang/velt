function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static v = 1; static get g() { return A.v; } static set g(x: number) { A.v = x; } static get r() { return 7; } static set w(x: number) { A.v = x; } }
show("A", A, ["v", "g", "r", "w"]);
