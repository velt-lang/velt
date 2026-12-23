// `set`, `get`, `has` and `delete` through `any` on collections with string keys.
const m: any = new Map<string, i32>();
const s: any = new Set<string>();
let sum = 0;
for (let r: number = 0; r < 4; r++) {
  for (let i: number = 0; i < 20000; i++) {
    m.set("k" + i, i + r);
    s.add("k" + i);
    if (m.has("k" + i) && s.has("k" + i)) {
      sum += m.get("k" + i);
    }
  }
  for (let i: number = 0; i < 20000; i += 2) {
    if (s.delete("k" + i)) {
      sum -= 1;
    }
  }
}
console.log(sum, m.size, s.size);
