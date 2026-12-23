// An overloaded function's value held as `any` or `unknown` is the function itself: called there,
// compared, and cast to another set of signatures (#5461). A value that is no function is a
// `TypeError` at the cast.
function sig(t) { return t; }
const f = function (i, name) { return i; };
const u0 = f;
console.log(u0(6), u0('x'), typeof u0);
const h0 = u0;
console.log(h0('y'));
const u = f;
const g = u;
console.log(g(6), g('x'));
const u2 = (x) => x;
const h = u2;
console.log(h('y'), h(3));
const o = { f, n: 1 };
console.log(o.f(1), o.f('z'));
const q = o;
console.log(q.f(3), q.f('w'), q.n);
const l = [f, sig];
const ll = l;
console.log(ll[0](1), ll[1]('b'), ll.length);
const mu = f;
const opt = mu;
console.log(opt ? opt(8) : 'none');
const no = undefined;
const opt2 = no;
console.log(opt2 === undefined);
const un = mu;
if (typeof un === 'function') console.log(un('u')); else console.log('s', un);
function impl(x) { return typeof x === 'number' ? x * 2 : x + x; }
const d = impl;
console.log(d(2), d('a'));
const held = d;
console.log(held === (impl), held(4), typeof held);
const back = held;
console.log(back(5), back('c'));
console.log(held.name);
const v = { a: 1 };
try { const k = v; console.log(k(1)); } catch (e) { console.log(e instanceof TypeError); }
