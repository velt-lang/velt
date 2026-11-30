// The Node twin of record_view_unknown_writes.velt.
"use strict";
// Writes through `Record<string, unknown>` views of a class instance of values its members may
// not hold (velt_vir lower/any_try_set.rs): a string of a literal type's (written to the object),
// one that isn't, `null` and `undefined` into a `number` field, `null` and an object literal into
// a class field, `null` into a `Map` and a function field, a function into one, a method
// replaced, `constructor`, a `readonly` field, and an index of a typed array. Each fresh view
// reads back what was written, as in Node; where the object can't hold it, the view became the
// copy that has it, never a stop.
class In {
    v = 1;
}
class Q {
    lit = "a";
    n = 1;
    in = new In();
    m = new Map();
    f = (x) => x + 1;
    ro = 5;
    meth() {
        return "m";
    }
}
function view() {
    const x = new Q();
    return x;
}
const xa = new Q();
const a = xa;
a.lit = "b";
const b = view();
b.lit = "c";
const c = view();
c.n = null;
const d = view();
d.n = undefined;
const e = view();
e.in = null;
const f = view();
f.in = { v: 4 };
const g = view();
g.m = null;
const h = view();
h.f = null;
const i = view();
i.f = () => 1;
const j = view();
j.meth = () => "new";
const k = view();
k["construct" + "or"] = 1;
const l = view();
l.ro = 6;
console.log(xa.lit, a.lit, b.lit, c.n, d.n, e.in, f.in.v, g.m, h.f);
console.log(typeof i.f, typeof j.meth, k["construct" + "or"], l.ro);
const u = new Uint8Array(3);
const ru = u;
ru["0"] = 9;
console.log(ru["0"]);
