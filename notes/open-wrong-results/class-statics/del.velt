function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static c = 1; static st() { return 1; } static d = 2; }
const a: any = A; try { console.log(delete a.c, delete a.st); } catch (e) { console.log("E", (e as Error).name); }
show("A", A, ["c", "st", "d"]);
