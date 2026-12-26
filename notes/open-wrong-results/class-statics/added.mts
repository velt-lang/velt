function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static c = 1; static st() { return 1; } }
class B extends A {}
const k: any = B; k.c = 9; k.nw = 2;
show("B", B, ["c", "nw", "st"]); show("A", A, ["c", "nw"]); console.log(A.c, k.c);
const a: any = A; a.st = 5; show("A", A, ["st"]);
