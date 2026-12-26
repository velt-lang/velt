function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class A { static c = 3; static st() { return 1; } static get g() { return 1; } } class B extends A {}
const a: any = A, b: any = B;
console.log(a.propertyIsEnumerable("c"), a.propertyIsEnumerable("st"), a.propertyIsEnumerable("g"), a.propertyIsEnumerable("name"), b.propertyIsEnumerable("c"));
console.log(a.hasOwnProperty("c"), a.hasOwnProperty("st"), a.hasOwnProperty("g"), b.hasOwnProperty("st"), b.hasOwnProperty("c"));
