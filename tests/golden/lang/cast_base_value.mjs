// check: no leaks
// `v as Sub` of any value of a base class (#6001), checked at run time: a call, a field, an
// element, a map's value once it is there, and a conditional of them; not only a variable.
class Base {
    b = 1;
    next = null;
    get me() {
        return this;
    }
}
class Sub extends Base {
    s = 2;
}
class Leaf extends Sub {
    t = 3;
}
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function make() {
    return new Leaf();
}
const x = new Sub();
const y = new Leaf();
const xs = [x, y];
const box = new Box(x);
const m = new Map([["k", y]]);
const n = xs.length;
// The object itself, which stays usable where it was.
const field = box.v;
field.s = 9;
console.log(make().t, x.s, field === box.v, x.me.s);
xs[0].s++;
console.log(xs[0].s, xs[1].t, xs.length);
const { s } = box.v;
console.log(s, m.get("k").s, m.get("k").t);
console.log(xs.find((e) => e === y).t, xs.map((e) => e).length);
// A variable that may hold a nothing, which is ruled out first or kept by the type.
function sub(v) {
    return v;
}
function leaf(v) {
    return v;
}
console.log(sub(x) === x, leaf(y)?.t, leaf(undefined));
console.log(x.next);
// A conditional, with and without a nothing arm.
const c = (n > 0 ? x : y);
const d = (n > 0 ? y : undefined);
const e = (n > 9 ? null : n > 0 ? y : undefined);
const f = (x.next ?? y);
const g = (n > 0 ? y : undefined);
console.log(c === x, d === y, e.t, f.t, g?.s);
// A union of subclasses.
class Other extends Base {
    o = 7;
}
function either(k) {
    return k == 0 ? new Other() : new Sub();
}
for (const k of [0, 1]) {
    const v = either(k);
    console.log(v instanceof Other ? v.o : v.s);
}
async function later() {
    return y;
}
console.log((await later()).t);
export {};
