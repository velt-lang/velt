function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static #p = 1; static #m() { return A.#p; } static #x = 3; static get #q() { return 2; } static pub() { return A.#m() + A.#q + A.#x; } static open = 2; }
show("A", A, ["#p", "#m", "#q", "pub", "open"]); console.log(A.pub());
