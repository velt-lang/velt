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
function t1(v) {
  const y = v;
  console.log(f(y));
}
t1(z);
t1(new C());
function t2(v) {
  const y = v;
  console.log(g(y));
}
t2(z);
t2(new C());
function t3(v) {
  const y = v;
  return y;
}
console.log(t3(z) === null, t3(new C()).s);
function t5(v) {
  const y = v;
  return [y, y];
}
console.log(t5(z)[1] === null, t5(new C())[1].s);
function t6(v) {
  const y = v;
  return () => y;
}
console.log(t6(z)() === null, t6(new C())().s);
class H {
  c;
  constructor(v) {
    const y = v;
    this.c = y;
  }
}
console.log(new H(z).c === null, new H(new C()).c.s);
function t7(v) {
  const y = v;
  console.log(un(y), u(y));
}
t7(z);
t7(new C());
function t8(v) {
  const y = v;
  return [y, y];
}
console.log(t8(z)[0] === null, u(t8(new C())[1]));
async function as(v) {
  await null;
  const y = v;
  return y;
}
async function main() {
  console.log(await as(z), (await as(new C()))?.s);
}
main();
function f(a) {
  return a === null ? "null" : a.s;
}
function g(a) {
  return a === null ? "null" : a.s;
}
function u(a) {
  return a === null ? "null" : a instanceof C ? a.s : a.m;
}
function un(a) {
  return a === null ? "null" : a instanceof C ? a.s : a.m;
}
function c1(v) {
  const y = v;
  return [y];
}
console.log(c1(z)[0] === null, c1(new C())[0].s);
async function c2(v) {
  await null;
  const y = v;
  return y;
}
console.log(await c2(z), (await c2(new C()))?.s);
async function a1(v) {
  const y = v;
  await null;
  if (y === null) {
    return "null";
  }
  await null;
  return y.s;
}
async function a2(v) {
  const y = v;
  await Promise.resolve(1);
  return y;
}
function* gen(v) {
  const y = v;
  yield y;
  yield y;
}
async function more() {
  console.log(
    await a1(z),
    await a1(new C()),
    await a2(z),
    (await a2(new C()))?.s,
    [...gen(z)],
    [...gen(new C())].map((x) => x?.s),
  );
  const ps = await Promise.all([a2(z), a2(new C())]);
  console.log(ps.map((x) => x === null));
  setTimeout(() => {
    const y = z;
    console.log(y === null);
  }, 0);
}
more();
