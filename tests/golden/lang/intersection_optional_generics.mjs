// Optional fields beside type parameters in every kind of generic function: several parts and
// parameters, a default, arrows, methods, classes, async functions, generators and nested calls.
// Expected output: Node's.
function pq(x) {
    return `${x.extra} ${x.n}`;
}
function three(x) {
    return `${x.a} ${x.b}`;
}
function rev(x) {
    return `${x.a} ${x.z}`;
}
function def(x) {
    return x.a;
}
const arrow = (x) => x.a ?? -1;
class Box {
    get(x) {
        return x.a ?? "none";
    }
    static s(x) {
        return x.a;
    }
}
class G {
    p;
    constructor(p) {
        this.p = p;
    }
    read() {
        return this.p.a;
    }
}
async function later(x) {
    await Promise.resolve();
    return x.a;
}
function outer(x) {
    return `${inner(x)}/${inner(x)}/${x.a}`;
}
function inner(x) {
    return x.a ?? 0;
}
function* gen(x) {
    yield x.a;
    yield 2;
}
async function main() {
    console.log(pq({ p: 1, q: "q", extra: "e", n: 4 }), pq({ p: 1, q: "q" }));
    console.log(three({ size: 1, a: 2, b: "b" }), three({ size: 1 }), three({ size: 1, b: "q" }));
    console.log(rev({ s: "s", z: true }), rev({ s: "s", z: false, a: 0 }));
    console.log(outer({ s: "s", a: 6 }), outer({ s: "s" }));
    console.log(def({ size: 1, a: 5 }), def({ k: "" }));
    console.log(arrow({ s: "s", a: 3 }), arrow({ s: "s" }));
    console.log(new Box().get({ s: "s", a: "box" }), Box.s({ s: "s" }), new G({ s: "s", a: "g" }).read(), new G({ s: "s" }).read());
    console.log(await later({ s: "s", a: "later" }), await later({ s: "s" }));
    console.log(inner({ s: "s", a: 8 }), [...gen({ s: "s", a: 8 })]);
}
main();
