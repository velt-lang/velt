function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static c = 3; static st() { return 1; } } class B extends A { static e = 2; }
const b: any = B; console.log(JSON.stringify({ ...b }), JSON.stringify(Object.entries(b)), JSON.stringify(Object.assign({}, b)));
const { e, ...rest } = b; console.log(e, JSON.stringify(rest));
console.log(b["\0methods"], b["\0inherited"], "\0methods" in b);
