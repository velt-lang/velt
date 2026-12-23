// `k in p` on a proxied record runs its `has` trap once, with the converted key, and no other trap
// (#5441): keys typed `any`, `string | symbol`, `PropertyKey` and `string`, and literal ones.
const seen = [];
const target = { a: 1, "3": 2 };
const p = new Proxy(target, {
  has(t, k) {
    seen.push(typeof k + ":" + String(k));
    return k in t;
  },
});
const sym = Symbol("s");
for (const k of ["a", 3, 4, sym, null, [3], true]) {
  console.log(k in p);
}
console.log(seen.join(" "));

class C {
  x = 1;
  run() {}
}

const view = (new C());
for (const k of ["x", "run", "zz", 1, sym]) {
  console.log(k in view);
}
seen.length = 0;
for (const k of ["a", "b"]) {
  console.log(k in p);
}
console.log(seen.join(" "));
for (const k of ["a", "b"]) {
  console.log(k in p);
}
console.log(seen.join(" "));
for (const k of ["a", 3, 4]) {
  console.log(k in p);
}
console.log(seen.join(" "));
console.log("a" in p, "b" in p);
console.log(seen.join(" "));
const traps = [];
const q = new Proxy(target, {
  has(t, k) {
    traps.push("has " + String(k));
    return true;
  },
  getOwnPropertyDescriptor(t, k) {
    traps.push("descriptor " + String(k));
    return undefined;
  },
});
for (const k of ["zz", "a", sym]) {
  console.log(k in q);
}
console.log("zz" in q, traps.join(", "));
