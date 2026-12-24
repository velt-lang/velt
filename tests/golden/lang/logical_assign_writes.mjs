// `??=`, `||=` and `&&=` write only when they assign (#5801), as JavaScript does: on variables,
// fields, elements, accessors, statics and records, each target evaluated once and before the
// value, the value only when it is stored.
const log = [];
class C {
    _v = null;
    _t = "";
    get v() {
        log.push("get v");
        return this._v;
    }
    set v(x) {
        log.push("set v " + x);
        this._v = x;
    }
    get t() {
        log.push("get t");
        return this._t;
    }
    set t(x) {
        log.push("set t " + x);
        this._t = x;
    }
    own = null;
    list = undefined;
    static shared = null;
    add(n) {
        (this.list ??= []).push(n);
        return this.list.length;
    }
}
function obj(c) {
    log.push("obj");
    return c;
}
function val(x) {
    log.push("val");
    return x;
}
const c = new C();
obj(c).v ??= val(3);
obj(c).v ??= val(4);
obj(c).v &&= val(0);
obj(c).v ||= val(8);
c.v &&= null;
c.t ||= "a";
c.t ||= "b";
c.t &&= "";
obj(c).own ??= val(new C());
obj(c).own ??= val(new C());
c.own &&= null;
console.log(log.join("|"));
console.log(c.add(1), c.add(2), c.own);
C.shared ??= [1];
C.shared.push(2);
console.log(C.shared.length);
C.shared &&= null;
console.log(C.shared);
const r = {};
(r["a"] ??= []).push(1);
(r["a"] ??= []).push(2);
console.log(r["a"].length);
const g = [
    [1, 0],
    [0, 2],
];
g[0][1] ||= 7;
g[1][0] ??= 9;
g[1][1] &&= 5;
console.log(g);
function gen(x, d) {
    x ??= d;
    return x;
}
console.log(gen(null, 4), gen("s", "d"));
async function later(n) {
    log.push("later " + n);
    return n;
}
async function main() {
    let a = null;
    a ??= await later(1);
    a ??= await later(2);
    const o = { k: 0, b: "x" };
    o.k ||= await later(3);
    o.k &&= await later(4);
    o.b &&= await later(5) > 4 ? null : "q";
    console.log(a, o.k, o.b, log.filter((l) => l.startsWith("later")).join());
}
main();
let cap = null;
const add = () => {
    (cap ??= []).push(1);
};
add();
add();
console.log(cap.length);
