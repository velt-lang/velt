const s = { q: ["a"], p: { x: 1, y: 2 }, s: "x", m: new Map() };
s.q &&= null;
s.p &&= null;
s.s &&= null;
s.m &&= null;
console.log(s.q, s.p, s.s, s.m);
s.q &&= null;
console.log(s.q);
let t = ["x"];
t &&= null;
console.log(t);
t ||= ["z", "w"];
console.log(t.length);
function param(p) {
    p &&= null;
    return p;
}
console.log(param({ x: 1, y: 1 }), param(null));
function through(p) {
    p.x &&= null;
}
const px = { x: { x: 1, y: 1 } };
through(px);
console.log(px.x);
const xs = [{ x: 3, y: 3 }, null];
xs[0] &&= null;
xs[1] &&= null;
console.log(xs[0], xs[1]);
function locals() {
    let tuple = [1, 2];
    tuple &&= null;
    let map = new Map();
    map &&= null;
    let f = () => 3;
    f &&= null;
    let either = { x: 1, y: 1 };
    either &&= null;
    let u = { x: 1, y: 1 };
    u &&= undefined;
    console.log(tuple, map, f === null, either, u);
}
locals();
class A {
    held = { x: 1, y: 1 };
    static shared = [1];
    get v() {
        return this.held;
    }
    set v(p) {
        console.log("set", p);
        this.held = p;
    }
}
const o = new A();
o.v &&= null;
o.v &&= null;
A.shared &&= null;
console.log(o.v, A.shared);
let n = null;
n ||= null;
n ??= null;
console.log(n);
