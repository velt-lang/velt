// `set`, `get`, `has` and `delete` on integer collections, with typed calls.
const m = new Map<i32, i32>();
const s = new Set<i32>();
let sum = 0;
for (let r: number = 0; r < 20; r++) {
  for (let i: i32 = 0; i < 20000; i++) {
    m.set(i, i);
    s.add(i);
    if (m.has(i) && s.has(i)) {
      sum += m.get(i)!;
    }
  }
  for (let i: i32 = 0; i < 20000; i += 2) {
    if (s.delete(i)) {
      sum -= 1;
    }
  }
}
console.log(sum, m.size, s.size);
