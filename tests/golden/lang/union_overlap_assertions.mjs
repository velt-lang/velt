// Node twin of union_overlap_assertions.velt: the same program with its types removed.

class Z {
  x = 1;
}
class B extends Z {
  y = 2;
}
class D {
  hi() {
    return 9;
  }
}

function asBase() {
  const b = new B();
  const v = [b, "s"];
  console.log(v[0].x);
  const z = v[0];
  z.x = 5;
  console.log(b.x);
}

function asString() {
  const w = "a";
  const v = [w, "bc", 3];
  console.log(v[0].length, v[1].length);
}

function asIface() {
  const d = new D();
  const v = [d, "s"];
  console.log(v[0].hi());
}

function id(v) {
  return v;
}

function asSub() {
  const a = new B();
  const w = a;
  console.log(id(w).y);
  const plain = new Z();
  console.log(id(plain) instanceof B);
}

function mixed() {
  const s = ["a"][0];
  const xs = [s];
  console.log(xs[0] === "a");
}

function count(u) {
  return [...u].length;
}

function arrays() {
  const e = [1, 2];
  const nested = [[1, 2, 3]];
  const view = nested;
  let sum = 0;
  for (const n of view[0]) sum += n;
  console.log(count(e), [...view[0]].length, sum);
}

asBase();
asString();
asIface();
asSub();
mixed();
arrays();
