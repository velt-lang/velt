function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { x = 1; m() {} }
class B extends A {}
class S extends Error { static code = 1; }
function f() {} const g = () => 1;
show("A", A, ["name", "x", "m"]); show("B", B, ["name"]); show("S", S, ["code", "name", "captureStackTrace"]);
for (const [n, K] of [["f", f], ["g", g]] as [string, any][]) { console.log(n, Object.keys(K).length, Object.hasOwn(K, "name"), Object.hasOwn(K, "length")); }
