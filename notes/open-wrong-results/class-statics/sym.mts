function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
const s = Symbol("s");
class A { static c = 3; static st() { return 1; } static [Symbol.hasInstance](x: any) { return true; } static [Symbol.iterator]() { return [1][Symbol.iterator](); } }
show("A", A, ["c"]); console.log(Object.hasOwn(A as any, Symbol.iterator), Object.hasOwn(A as any, s));
