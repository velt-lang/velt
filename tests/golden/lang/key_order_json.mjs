function make(n) {
  return { name: "p" + n, id: n, tags: ["t"] };
}

function opt(withNote) {
  return withNote ? { b: 1, a: 2, note: "n" } : { b: 3, a: 4 };
}

function point() {
  return { y: 2, x: 1 };
}

const a = { y: "2", x: null };
console.log(JSON.stringify(a));
console.log(JSON.stringify(make(1)));
console.log(JSON.stringify(opt(true)));
console.log(JSON.stringify(opt(false)));
const n = { z: 1, 10: "ten", 2: "two" };
console.log(JSON.stringify(n));
const rows = [{ item: make(2), id: 2 }];
console.log(JSON.stringify(rows));
console.log(JSON.stringify(point()));
const p = point();
console.log(JSON.stringify(p) == JSON.stringify(p), Object.keys(p).join(","));
console.log(JSON.stringify(make(3), null, 2));
console.log(JSON.stringify(make(4), (k, v) => (k == "tags" ? undefined : v)));
