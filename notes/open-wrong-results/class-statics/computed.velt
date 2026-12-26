function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
const key = "dyn"; const mk = "mk";
class A { static ["lit"] = 1; static [mk]() { return 1; } static [key] = 2; static "quo-ted" = 3; static 5 = 1; static st() {} }
show("A", A, ["lit", "mk", "dyn", "quo-ted", "5", "st"]);
