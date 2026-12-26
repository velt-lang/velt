// Node twin of any_sort_comparator.velt.
class K {
  constructor(n, s) {
    this.n = n;
    this.s = s;
  }
  n;
  s;
}
const ks = [];
for (let i = 0; i < 50; i++) {
  ks.push(new K(i * 37 % 11, "s" + i));
}
const a = ks;
const first = ks[0];
a.sort((x, y) => x.n - y.n);
console.log(ks.map((k) => k.n + k.s).join(" "), ks.includes(first), a === ks);
const few = [new K(3, "c"), new K(1, "a"), new K(3, "b"), new K(2, "z")];
few.sort((x, y) => x.n - y.n);
console.log(few.map((k) => k.s).join(""));
const lits = [
  { v: 2, t: ["b"] },
  { v: 1, t: ["a"] }
];
lits.sort((x, y) => {
  x.t.push("seen");
  return x.v - y.v;
});
console.log(JSON.stringify(lits));
const un = [3, void 0, 1, null, "2", void 0];
un.sort((x, y) => x > y ? 1 : -1);
console.log(un);
const un2 = Array.from({ length: 30 }, (_, i) => i % 7 === 3 ? void 0 : 30 - i);
un2.sort((x, y) => x - y);
console.log(un2.length, un2[0], un2[25], un2[26], un2[29]);
for (const n of [0, 1, 2, 3, 6, 7, 16, 17, 21, 300]) {
  const src = Array.from({ length: n }, (_, i) => "k" + i * 7919 % 1e3);
  const v = src.slice();
  v.sort((x, y) => x < y ? -1 : x > y ? 1 : 0);
  const w = src.slice().sort();
  console.log(n, v.join() === w.join());
  let k = 0;
  const t = src.slice();
  let msg = "none";
  try {
    t.sort((x, y) => {
      if (++k === Math.max(1, n - 2)) {
        throw new RangeError("at " + k);
      }
      return x < y ? -1 : 1;
    });
  } catch (e) {
    msg = String(e);
  }
  console.log(msg, t.join() === src.join());
}
const r = [5, 4, 3, 2, 1];
console.log(
  r.sort(() => NaN),
  r.sort(() => "x"),
  r.sort((x, y) => String(x - y)),
  r.sort((x, y) => x < y)
);
const big = Array.from({ length: 40 }, (_, i) => i);
big.sort((x, y) => {
  return y - x;
});
console.log(big[0], big[39]);
const own = [3, 1, 2];
own.sort((x, y) => {
  own.length;
  return x - y;
});
console.log(own);
const nest = [
  [3, 1, 2],
  [9, 8]
];
nest.sort((x, y) => {
  x.sort((p, q) => p - q);
  y.sort((p, q) => p - q);
  return x.length - y.length;
});
console.log(nest);
try {
  [1, 2].sort((x, y) => {
    try {
      throw new Error("in");
    } catch {
      return y - x;
    }
  });
} catch (e) {
  console.log("no");
}
for (const n of [2, 3, 6, 7, 8, 16, 17, 21, 33, 300]) {
  const src = Array.from({ length: n }, (_, i) => "k" + i * 7919 % 1e3);
  const changes = [
    ["pop", (v) => v.pop()],
    [
      "empty",
      (v) => {
        v.length = 0;
      }
    ],
    ["splice", (v) => v.splice(0, 2)],
    [
      "write",
      (v) => {
        v[0] = "new";
      }
    ],
    ["push", (v) => v.push("more")]
  ];
  const said = [];
  for (const [name, change] of changes) {
    const v = src.slice();
    let calls = 0;
    v.sort((x, y) => {
      if (++calls === Math.min(2, n - 1)) {
        change(v);
      }
      return x < y ? -1 : x > y ? 1 : 0;
    });
    said.push(name + " " + v.length + " " + (v.slice(0, n).join() === src.slice().sort().join()));
  }
  console.log(n, said.join(", "));
}
const nums = [9, 8, 7, 6, 5, 4, 3, 2, 1];
let once = 0;
nums.sort((x, y) => {
  if (once++ === 0) {
    nums[0] = 100;
  }
  return x - y;
});
console.log(nums);
