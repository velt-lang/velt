// Node twin of object_view_accessors.velt.
let n = 1;
const o = {
  get value() {
    return n;
  },
  set value(v) {
    n = v;
  },
  z: 1,
};
const u = o;
const a = u;
const b = u;
console.log(a === b, a === (o));
a.value++;
a.value += 2;
console.log(n, b.value, Object.keys(a).join(), JSON.stringify(a));
const { value } = a;
console.log(value, "extra" in a, a.extra);
for (const k in a) {
  console.log(k);
}
[a.value] = [9];
console.log(n);
({ value: a.value } = { value: 11 });
console.log(n);

const d = { m: o, q: 2 };
const dd = d;
dd.m.value = 12;
console.log(n, d.m.value);

function box   (g, s) {
  const l = {
    get cur() {
      return g();
    },
    set cur(v) {
      s(v);
    },
    tag: "t",
  };
  return l;
}

let str = "a";
const bs = box(
  () => str,
  (v) => {
    str = v;
  },
);
const bn = box(
  () => n,
  (v) => {
    n = v;
  },
);
bs.cur = "b";
bn.cur = 30;
bs.tag = "u";
console.log(str, n, bs.cur, bn.cur, bs.tag, bn.tag);

const r = {
  get twice() {
    return n * 2;
  },
};
const t = r;
console.log(t.twice);
n = 20;
console.log(t.twice);

function set(m, v) {
  m.value = v;
}

set(a, 21);
console.log(n);
const list = [a, b];
for (const m of list) {
  m.value += 1;
}
console.log(n);
