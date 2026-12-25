class C {
  n = 2;
  s = "a" + 1;
  go() {
    return 1;
  }
}
class C2 extends C {
  go() {
    return 9;
  }
}
class D {
  m = "d" + 1;
}
const z = null;
const zx = null;
function t(a) {
  try {
    console.log(a.go());
  } catch (e) {
    console.log(e instanceof TypeError, e.message);
  }
  try {
    console.log(a.n);
  } catch (e) {
    console.log(e.message);
  }
  try {
    a.n = 4;
    console.log("set");
  } catch (e) {
    console.log(e.message);
  }
}
t(z);
t(new C());
t(new C2());
function tc(c) {
  try {
    console.log(c.go());
  } catch (e) {
    console.log(e.message);
  }
  try {
    console.log(c.s);
  } catch (e) {
    console.log(e.message);
  }
}
tc(z);
tc(new C2());
const u = undefined;
tc(u);
t(u);
function ident(x) {
  return x;
}
console.log(ident(z) === null, ident(z) === null, ident(z) === null, ident(new C())?.s);
function dflt(x, d) {
  return x ?? d;
}
console.log(dflt(z, new C()).s, dflt(z, new C()) instanceof C);
function arr(x) {
  return [x, null, x];
}
console.log(
  arr(z).map((x) => x === null),
  arr(zx).map((x) => x === null),
);
function nn(x) {
  if (x === null) {
    throw new Error("null");
  }
  return x;
}
try {
  nn(z);
} catch (e) {
  console.log(e.message);
}
console.log(nn(new C()).s);
class Box {
  v = null;
  set(x) {
    this.v = x;
    return this;
  }
  get() {
    return this.v;
  }
}
console.log(
  new Box().set(z).get() === null,
  new Box().set(zx).get() === null,
  new Box().set(new C()).get()?.s,
);
const y = z;
function useA(a) {
  return a === null ? "N" : a.s;
}
console.log(useA(y), useA(y));
const o = {
  y,
  z,
};
console.log(
  o,
  o.y === null,
  {
    ...o,
  }.y === null,
);
const [first] = [y];
console.log(first === null);
let mu = z;
mu = new C();
console.log(mu.s);
mu = z;
console.log(mu === null);
mu = null;
console.log(mu);
const st = new Set([z, null, new C()]);
console.log(st.size, st.has(null));
const mk = new Map();
mk.set(z, 1);
mk.set(null, 2);
console.log(mk.size, mk.get(null));
