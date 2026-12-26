function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { private static p = 1; private static pm() { return A.p; } protected static q = 2; static readonly r = 3; static pub() { return A.pm() + A.q; } }
show("A", A, ["p", "pm", "q", "r", "pub"]); console.log(A.pub());
