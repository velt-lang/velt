// A function with properties and several call signatures: called, cast to a set of its signatures
// or to one of them, and held as `any` (#5461).
function sig(t) { return t; }
const f = function (i, name) { return i; };
const p = Object.assign((x) => x, { tag: 't', n: () => 4 });
console.log(p(1), p('a'), p.tag, p.n(), typeof p);
const q = p; console.log(q(1), q('a'));
const q1 = p; console.log(q1(1), q1('a'));
const one = p; console.log(one('one'));
const u = p; console.log(u(3), u.tag, u('k'));
const q2 = u; console.log(q2(1), q2('a'));
const back = u; console.log(back(1), back('b'), back.tag, back.n());
const w = ((x) => x); w.tag = 'later'; w.n = () => 5; console.log(w(1), w.tag, w.n());
