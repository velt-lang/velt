// Node twin of any_object_extra_keys_listed.velt: its .out is this program's output.

function pass(x) {
  return x;
}

const s = Object.create(null);
s.z = 1;
s.a = 2;
s["7"] = 3;
s.y = 4;
const t = pass(s);
console.log(Object.keys(t), Object.hasOwn(t, "z"), Object.hasOwn(t, "q"), Object.hasOwn(t, "a"));
for (const k in t) {
  console.log(k, t[k]);
}
t.w = 9;
t[3] = "three";
delete t.z;
t.z = 10;
console.log(Object.keys(t), Object.values(t));

class C {
  a = 1;
  b = 2;
  m() {
    return 1;
  }
}

const c = pass(new C());
console.log(Object.keys(c), Object.hasOwn(c, "m"), "m" in c, Object.entries(c));
const lit = pass({ b: 1, a: 2 });
console.log(Object.keys(lit), Object.keys(pass({ a: 1 })));

function again(x) {
  return x;
}

const q = again(t);
console.log(Object.keys(q), q.w, q.y, "c" in q);

const mixed = Object.create(null);
for (const k of [
  "b",
  "10",
  "9",
  "a",
  "07",
  "0",
  "4294967294",
  "4294967295",
  "1.5",
  "-1",
  "é",
  "",
  "2",
]) {
  mixed[k] = 1;
}
const m = pass(mixed);
console.log(JSON.stringify(Object.keys(m)));
m["11"] = 1;
m["é2"] = 2;
delete m["9"];
delete m["zz"];
delete m.b;
m.b = 1;
console.log(JSON.stringify(Object.keys(m)));
