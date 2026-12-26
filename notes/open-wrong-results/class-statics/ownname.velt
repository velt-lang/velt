function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static name = "nm"; static x = 1; static y() { return 1; } }
class B { static length = 7; static x = 1; }
class C { static name() { return "f"; } static z = 1; }
class D { static get length() { return 3; } static q = 1; }
class E extends A { static w = 2; }
for (const [n, K] of [["A", A], ["B", B], ["C", C], ["D", D], ["E", E]] as [string, any][]) show(n, K, ["name", "length", "x"]);
