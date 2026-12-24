// Node twin of any_int_keys_kept.velt; a 64-bit integer past 2^53 is a BigInt here.
const m = new Map();
m.set(2, 255).set(-0, 0).set(-7, 1).set(2, 254);
console.log(m.size, m.get(2), m.get(0), m.get(-7));
for (const [k, v] of m) {
  console.log(k, v);
}

const s = new Set();
s.add(255).add(-0).add(255);
console.log(s.size, [...s].join(","));

const past = 9007199254740993n;
const l = new Set();
l.add(past).add(9007199254740992).add(-1);
console.log(l.size, [...l].join(","));

const n = new Map();
n.set(null, 1).set(3, null);
console.log(n.size, n.get(null), n.get(3), n.get(4));

const f = new Map();
f.set(2.5, 0.1).set(NaN, -0);
console.log(f.size, f.get(2.5), f.get(NaN), f.has(2));

class U {
  constructor(v, w) {
    this.v = v;
    this.w = w;
  }
}
const c = new U(2.5, 7);
console.log(c.v, c.w, new U("x", null).w, new U(3, "y").w);
const mixed = (v) => v;
console.log(mixed(2.5), mixed(3), mixed("m"), mixed(-0.5));
c.w = 8;
console.log(c.v, c.w);

const t = "velt";
console.log(t.charAt(1.5), t.at(-1.5), t.slice(0.9, 2.9), t.repeat(1.9));
