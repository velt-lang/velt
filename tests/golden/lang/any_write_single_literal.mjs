class C {
    kind = "one";
    set on(v) {
        console.log("on", v);
    }
    set key(v) {
        console.log("key", v);
    }
    set size(v) {
        console.log("size", v);
    }
}
const c = new C();
c.on = true;
c.key = "k";
c.size = 3;
c.kind = "one";
console.log(c.kind);
const r = {
    a: "k"
};
const held = r;
held.b = "k";
held.a = "k";
console.log(Object.keys(r).join(), r.b, held.a);
class Loud {
    set g(v) {
        throw new Error("in g " + v);
    }
}
const loud = new Loud();
try {
    loud.g = "x";
} catch (e) {
    console.log(e.message);
}
const log = [];
const base = {
    i: "k",
    n: 1,
    f: 3,
    b: true
};
const t = new Proxy(base, {
    set (o, k, v) {
        log.push(String(k) + "=" + String(v));
        o[k] = v;
        return true;
    }
});
t.i = "k";
t.f = 3;
t.b = true;
t.n = 4;
console.log(log.join(), base.i, base.n);
function kind(x) {
    x.i = "k";
    return x.i;
}
console.log(kind(t), kind(base), log.length);
const plain = {
    i: "k",
    n: 1,
    z: 1
};
const view = plain;
view.i = "k";
view.n = 9;
console.log(plain.n, plain.i, view.i);
let calls = 0;
function make() {
    calls++;
    return base;
}
make().i = "k";
console.log(calls);
