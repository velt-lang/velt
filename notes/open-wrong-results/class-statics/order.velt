function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static z = 1; static m2() {} static a = 2; static m1() {} static 10 = 1; static get acc() { return 1; } static 2 = 1; }
show("A", A, ["z", "m2"]);
(A as any).later = 1; (A as any)[1] = 1;
show("A", A, ["later", "1"]);
