function show(o) {
  console.log(Object.keys(o).join(","));
  const ks = [];
  for (const k in o) {
    ks.push(k);
  }
  console.log(ks.join(","));
  console.log(o);
}

// One literal, the keys out of the declared order.
const a = { y: "2", x: null };
show(a);

// Literals in two functions that agree on one order.
function make(n) {
  return { name: "p" + n, id: n, tags: ["t"] };
}
function makeShort(n) {
  return { name: "q" + n, id: n, tags: [] };
}
show(make(1));
show(makeShort(2));

// An optional key written in some literals only, after the others.
function opt(withNote) {
  return withNote ? { b: 1, a: 2, note: "n" } : { b: 3, a: 4 };
}
show(opt(true));
show(opt(false));

// Array-index keys come first in any order.
const n = { z: 1, 10: "ten", 2: "two" };
show(n);

// A spread lists the keys it takes in its source's order.
const s = { ...a };
console.log(Object.keys(s).join(","));
console.log(s);
const t = { ...a, w: 1 };
console.log(Object.keys(t).join(","));
console.log(t);
