function show(n: string, K: any, keys: string[]) {
  console.log(n, "own", Reflect.ownKeys(K).map((k) => String(k)).join(","));
  console.log(n, "keys", Object.keys(K).join(","));
  const f: string[] = [];
  for (const k in K) f.push(k);
  console.log(n, "in", f.join(","));
  for (const k of keys) console.log(n, k, Object.hasOwn(K, k), k in K);
}
class Box<T> { static made = 0; static of<T>(v: T) { Box.made++; return new Box<T>(v); } constructor(public v: T) {} }
abstract class Sh { static kinds = ["a"]; static mk() { return 1; } abstract area(): number; }
class Sq extends Sh { static sides = 4; area() { return 1; } }
Box.of(1); show("Box", Box, ["made", "of"]); show("Sh", Sh, ["kinds", "mk"]); show("Sq", Sq, ["kinds", "mk", "sides"]);
