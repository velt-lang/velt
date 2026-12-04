// The Node twin of tests/golden/lang/nested_function_shared_identity.velt (the same program
// without its types).
function pair() {
  function a() { return b(); }
  function b() { return 1; }
  return [a, b];
}

function evenOdd() {
  function even(n) { return n === 0 ? true : odd(n - 1); }
  function odd(n) { return n === 0 ? false : even(n - 1); }
  return even;
}

const seen = new Set();
function reg() {
  function h() { return 1; }
  seen.add(h);
  seen.add(h);
}

const kept = [];
function keep(f) {
  kept.push(f);
}
function handOn() {
  function g() { return kept.length; }
  keep(g);
}

class Box {
  f;
  constructor(f) {
    this.f = f;
  }
}
function boxed() {
  function k() { return 3; }
  return new Box(k);
}

let calls = 0;
function listen(t, remove) {
  function h() { calls++; }
  t.addEventListener("x", h);
  if (remove) {
    t.removeEventListener("x", h);
  }
}

function mapped(xs) {
  function dbl(x) { return x * 2; }
  return xs.map(dbl).sort(cmp);
  function cmp(p, q) { return q - p; }
}

// A generator calling itself stays a declaration: a group can't hold it yet.
function gens() {
  function* g(n) {
    if (n > 0) {
      yield n;
      yield* g(n - 1);
    }
  }
  return g;
}

function main() {
  const [a1, b1] = pair();
  const [a2, b2] = pair();
  console.log(a1 === a2, b1 === b2, a1() + b1());
  console.log(evenOdd() === evenOdd(), evenOdd()(4), evenOdd()(7));
  reg();
  reg();
  console.log(seen.size);
  handOn();
  handOn();
  console.log(kept.length, kept[0] === kept[1], kept[1]());
  const x = boxed();
  const y = boxed();
  console.log(x.f === y.f, x.f() + y.f());
  const t = new EventTarget();
  listen(t, false);
  listen(t, false);
  listen(t, true);
  t.dispatchEvent(new Event("x"));
  console.log(calls);
  console.log(mapped([1, 3, 2]), [...gens()(3)]);
}
main();
