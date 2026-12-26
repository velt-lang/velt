function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static c = 3; static st() { return 1; } static async as() { return 2; } static *gen() { yield 1; } m() {} }
show("A", A, ["st", "as", "gen", "c", "m", "name", "length", "prototype", "zz", "", "toString"]);
