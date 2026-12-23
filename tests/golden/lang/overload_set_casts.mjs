// A cast of an overloaded function's value to another overloaded function type takes, for each
// signature of the target, one of the source's that fits it, in any order (#5461): written
// directly, through `unknown` or `any`, and where a value is assigned, passed or returned.
function sig(t) { return t; }
const f = function (i, name) { return i; };
const g0 = f;
console.log(g0(6), g0("x"));
const g1 = f;
console.log(g1(6), g1("x"));
const g2 = f;
console.log(g2(6), g2("x"));
const one = f;
console.log(one('x'));
const one1 = f;
console.log(one1(4));
const r = sig;
console.log(r(1), r('a'));
const s = f;
console.log(s(1), s('a'));
const big = ((x, y) => Array.isArray(x) ? x.length : typeof x === 'number' ? x + y : typeof x === 'boolean' ? 'b' + x : x + '!');
function use(s) { return s('a') + s(true); }
console.log(use(big));
class H { s; constructor(b) { this.s = b; } go() { return this.s('q'); } }
console.log(new H(big).go());
function ret(b) { return b; }
console.log(ret(big)(false));
const arr = [big, ret(big)];
console.log(arr.map((s) => s('m')).join());
const o = { s: big };
o.t = big;
console.log(o.s('o'), o.t('t'));
const len = big;
console.log(len(['a', 'b']));
const n = Math.random() > 2 ? null : big;
console.log(n ('n'));
const cb = [1, 2].map((x) => (big)(x, 1));
console.log(cb.join());
