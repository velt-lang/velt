function report(m, keys) {
  let out = "";
  for (const k of keys) {
    out += `${m.get(k)} `;
  }
  return `${m.size}: ${out}`;
}

// `upsert` and `getOrInsert` as Velt's `Map` defines them.
function upsert(m, key, init, f) {
  if (m.has(key)) {
    m.set(key, f(m.get(key)));
  } else {
    m.set(key, init);
  }
}
function getOrInsert(m, key, make) {
  if (!m.has(key)) {
    const v = make();
    m.set(key, v);
  }
  return m.get(key);
}

const m = new Map();
for (let i = 0; i < 1000; i++) {
  m.set(i * 3, i);
}
let sum = 0;
for (let i = 0; i < 1000; i++) {
  sum += m.get(i * 3);
}
console.log(m.size, sum, m.has(2.5), m.has(2), m.get(3));
m.set(2.5, -1);
sum = 0;
for (let i = 0; i < 1000; i++) {
  sum += m.get(i * 3);
}
console.log(m.size, sum, m.get(2.5), m.has(2), m.get(3), m.has(2.25), m.get(-0));
m.set(1, 10);
m.set(2.5, -2);
m.set(3, 30);
console.log(report(m, [0, 1, 2, 2.5, 3, 6, 2997, 2998]));

const n = new Map();
n.set(NaN, 1);
n.set(-0, 2);
n.set(7, 3);
console.log(report(n, [NaN, 0, -0, 7, 8]));
n.set(Infinity, 4);
console.log(report(n, [NaN, 0, 7, Infinity, -Infinity]));
const big = new Map();
big.set(5, 1);
big.set(18446744073709551616, 2);
big.set(-18446744073709551616, 3);
console.log(report(big, [5, 18446744073709551616, -18446744073709551616, 0]));

m.clear();
m.set(4, 4);
m.set(5, 5);
console.log(report(m, [4, 5, 2.5]));
m.set(0.125, 6);
console.log(report(m, [4, 5, 0.125]));
for (const k of [4, 5, 0.125]) {
  m.delete(k);
}
m.set(8, 8);
m.set(9.5, 9);
m.set(10, 10);
console.log(report(m, [8, 9.5, 10, 4]));

const d = new Map();
for (let i = 0; i < 64; i++) {
  d.set(i, i);
}
for (let i = 0; i < 64; i += 2) {
  d.delete(i);
}
d.set(0.5, 100);
for (let i = 64; i < 200; i++) {
  d.set(i, i);
}
sum = 0;
for (const [k, v] of d) {
  if (d.get(k) == v) {
    sum += v;
  }
}
console.log(d.size, sum, d.has(2), d.has(3), d.get(0.5));

const u = new Map();
u.set(1, 1);
u.set(2, 2);
const other = u;
upsert(u, 2, 0, (v) => {
  other.set(0.75, 75);
  return v + 1;
});
console.log(report(u, [1, 2, 0.75]));
const g = new Map();
g.set(1, 1);
const gref = g;
const got = getOrInsert(g, 3, () => {
  gref.set(1.5, 15);
  gref.set(3, 31);
  return 32;
});
console.log(got, report(g, [1, 1.5, 3]));
const g2 = new Map();
g2.set(1, 1);
const g2ref = g2;
const got2 = getOrInsert(g2, 4.5, () => {
  g2ref.set(2.5, 25);
  return 45;
});
console.log(got2, report(g2, [1, 2.5, 4.5]));

const c = new Map(m);
console.log(report(c, [8, 9.5, 10]));
const whole = new Map([[8, 8], [10, 10]]);
const mixed = new Map([[8, 8], [10, 10], [0.5, 0]]);
mixed.delete(0.5);
let same = 0;
for (const [k, v] of whole) {
  if (mixed.get(k) == v) {
    same++;
  }
}
console.log(same, whole.size == mixed.size);

const f = new Map();
f.set(1, 1);
f.set(2, 2);
f.set(2.5, 3);
console.log(f.size, f.get(1), f.get(2), f.get(2.5), f.has(3));
const s = new Set();
for (let i = 0; i < 100; i++) {
  s.add(i);
}
s.add(0.5);
let present = 0;
for (let i = 0; i < 100; i++) {
  if (s.has(i)) {
    present++;
  }
}
console.log(s.size, present, s.has(0.5), s.has(1.5));

const r = {};
r[1] = 1;
r[2.5] = 2;
r[3] = 3;
const r2 = { ...r };
console.log(r2[1], r2[2.5], r2[3], r2[4]);
