// The Node twin of tests/golden/lang/nested_function_self_identity.velt (the same program
// without its types).
// A function reading itself (or its recursive group) as a value is the value it was called
// as: `f() === f` where `f` returns itself, at top level, nested, as an arrow constant,
// stored, through a callback, declared in a loop, and in a group of two returning each
// other. A nested function only calling itself is still a new value per call of the
// enclosing function (#1582).
function self1() {
  return self1;
}

const s1 = self1;
console.log("top", s1() === s1, self1() === self1, self1() === s1);

function outer() {
  function inner() {
    return inner;
  }
  return inner;
}

const a = outer();
console.log("nested", a() === a);

function outer2() {
  function inner() {
    return inner;
  }
  const h = inner;
  return h() === h && inner() === inner;
}

console.log("nested inside", outer2());

const arr = [self1];
const m = new Map();
m.set("f", self1);
console.log("stored", arr[0]() === arr[0], m.get("f")() === m.get("f"), arr[0] === m.get("f"));

function even(n) {
  return n === 0 ? even : odd(n - 1);
}

function odd(n) {
  return n === 0 ? odd : even(n - 1);
}

const e = even;
console.log("group", even(2) === e, even(3) === odd, odd(1) === e, e(4) === even);

function pair() {
  function ev(n) {
    return n === 0 ? ev : od(n - 1);
  }
  function od(n) {
    return n === 0 ? od : ev(n - 1);
  }
  return [ev, od];
}

const p = pair();
console.log("group nested", p[0](2) === p[0], p[0](3) === p[1], p[1](1) === p[0]);

const arrow = () => arrow;
console.log("arrow", arrow() === arrow);

function arrowInside() {
  const ar = () => ar;
  const keep = ar;
  return ar() === keep;
}

console.log("arrow inside", arrowInside());

function viaCb(cb) {
  return cb(viaCb);
}

console.log("callback", viaCb((x) => x === viaCb));

function check(fn) {
  return fn() === fn;
}

function cbSelf() {
  return cbSelf;
}

function outerCb() {
  function n() {
    return n;
  }
  return check(n);
}

console.log("callback self", check(cbSelf), outerCb());

const fs = [];
for (let i = 0; i < 3; i++) {
  function loopFn() {
    return loopFn;
  }
  fs.push(loopFn);
  console.log("loop", i, loopFn() === loopFn);
}
console.log("loop later", fs[2]() === fs[2]);

function mkSet() {
  function me() {
    return me;
  }
  const s = new Set();
  s.add(me);
  return s.has(me()) && s.size === 1;
}

console.log("set", mkSet());

function counter(start) {
  let n = start;
  function tick() {
    n++;
    return tick;
  }
  return tick;
}

const t1 = counter(1);
console.log("capturing", t1() === t1, t1 === counter(1));

function mkFact() {
  function fact(n) {
    return n <= 1 ? 1 : n * fact(n - 1);
  }
  return fact;
}

const f1 = mkFact();
console.log("recursive", f1 === mkFact(), f1(5), f1 === f1);

// A nested function calling itself and passing itself on (to a call, a method, `new`, a
// spread, an array literal) is read as a value: it is the value it was called as.
function idOf(x) {
  return x;
}

class Box {
  constructor(v) {
    this.v = v;
  }
}

class Keeper {
  last = null;
  map(f) {
    this.last = f;
    return f;
  }
  sort(f) {
    this.last = f;
    return f;
  }
}

const ks = [];
const kp = new Keeper();

function viaArg() {
  function r(n) {
    return n === 0 ? idOf(r) : r(n - 1);
  }
  const k = r;
  return r(3) === k;
}

function viaPush() {
  function r(n) {
    if (n === 0) {
      ks.push(r);
      return 0;
    }
    return r(n - 1);
  }
  r(2);
  return ks[0] === r;
}

function viaNew() {
  function r(n) {
    return n === 0 ? new Box(r).v : r(n - 1);
  }
  const k = r;
  return r(2) === k;
}

function viaMap() {
  function r(n) {
    return n === 0 ? kp.map(r) : r(n - 1);
  }
  const k = r;
  return r(2) === k && kp.last === k;
}

function viaSort() {
  function r(n) {
    return n === 0 ? kp.sort(r) : r(n - 1);
  }
  const k = r;
  return r(2) === k && kp.last === k;
}

function viaSpread() {
  function r(n) {
    return n === 0 ? [...[r]][0] : r(n - 1);
  }
  const k = r;
  return r(2) === k;
}

function viaArray() {
  function r(n) {
    const xs = [r];
    return n === 0 ? xs[0] : r(n - 1);
  }
  const k = r;
  return r(2) === k;
}

console.log("passed on", viaArg(), viaPush(), viaNew(), viaMap(), viaSort());
console.log("spread, array", viaSpread(), viaArray());

// A held nested function with a parameter initializer stays a declaration: called without
// the argument, typed and through `any`, and a default reading the function itself or
// calling another nested function.
function mkDefault() {
  function inner(n, m = 3) {
    return n + m;
  }
  return inner;
}

function typedDefault() {
  function inner(n, m = 3) {
    return n + m;
  }
  const k = inner;
  return inner(1) + k(1);
}

function selfDefault() {
  function r(n, self = r) {
    return n === 0 ? self : r(n - 1);
  }
  const k = r;
  return r(2) === k;
}

function callDefault() {
  function base() {
    return 7;
  }
  function inner(n, m = base()) {
    return n + m;
  }
  const k = inner;
  return inner(1) + k(2) + k(1, 1);
}

function optionalAndPattern() {
  function opt(n, m) {
    return `${n}:${m ?? "none"}`;
  }
  function pat({ a = 5 }) {
    return a;
  }
  const o = opt;
  const p = pat;
  return `${o(1)} ${opt(1, 2)} ${p({})} ${pat({ a: 6 })}`;
}

const fd = mkDefault();
console.log("defaults", fd(1), fd(1, 5), typedDefault());
console.log("default reads", selfDefault(), callDefault(), optionalAndPattern());
