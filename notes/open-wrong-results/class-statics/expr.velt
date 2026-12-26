function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
const K = class { static c = 1; static m() { return 1; } };
const L = class extends K { static d = 1; };
show("K", K, ["c", "m"]); show("L", L, ["c", "m", "d"]);
enum En { X = 1, Y } show("En", { ...En }, ["X"]);
