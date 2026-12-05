// Node twin of async_default_rejects.velt (#4084): prints async_default_rejects.out.
"use strict";
// A default of an async function that throws rejects the promise the call returns, as in
// Node (#4084); the arguments run first, then the defaults, left to right, then the body.
function boom() {
    throw new Error("boom");
}
let n = 0;
function next() {
    n++;
    return n;
}
function arg(s) {
    console.log("arg", s);
    return 1;
}
function report(what, p) {
    return p.then((v) => console.log(what, "ok", v), (e) => console.log(what, "rejected", e.message));
}
async function f(x = boom()) {
    return x;
}
async function g(a, b = a + next()) {
    return a + b;
}
async function order(a, b = arg("default")) {
    console.log("body");
    return (a ?? 0) + b;
}
async function k(a, b = boom()) {
    return a + b;
}
function bad() {
    throw new Error("bad argument");
}
async function nl(x = boom()) {
    return `${x}`;
}
class A {
    async m(x = 1) {
        return x;
    }
    async q(x = next()) {
        return x;
    }
    static async s(x = boom()) {
        return x;
    }
}
class B extends A {
    async m(x = next() + 100) {
        return x * 10;
    }
    async q(x = 2) {
        return x * 10;
    }
}
class C {
    async m(x = boom()) {
        return x;
    }
}
class Ab {
}
class Co extends Ab {
    async r(x = boom()) {
        return x;
    }
}
async function* gen(x = boom()) {
    yield x;
}
const fe = async function (x = boom()) {
    return x;
};
const arrow = async (x = boom()) => x;
const fv = f;
const bound = f.bind(null);
async function main() {
    await report("f()", f());
    await report("f(undefined)", f(undefined));
    await report("f(4)", f(4));
    await report("g(1)", g(1));
    await report("g(1, 2)", g(1, 2));
    await report("order", order(undefined, undefined));
    await report("order(arg)", order(arg("first")));
    try {
        await report("k(bad())", k(bad()));
    }
    catch (e) {
        console.log("k(bad()) threw", e.message);
    }
    console.log("nl", await nl(null), await nl(3));
    try {
        await nl();
    }
    catch (e) {
        console.log("nl() rejected", e.message);
    }
    const a = new B();
    await report("a.m()", a.m());
    await report("a.q()", a.q());
    await report("new A().q()", new A().q());
    await report("A.s()", A.s());
    const i = new C();
    await report("C.m()", new C().m());
    await report("i.m(5)", i.m(5));
    const ab = new Co();
    await report("Co.r()", new Co().r());
    await report("ab.r(6)", ab.r(6));
    await report("fe()", fe());
    await report("arrow()", arrow());
    await report("fv()", fv());
    await report("bound()", bound());
    await report("call", f.call(null));
    await report("apply", f.apply(null, []));
    try {
        gen();
        console.log("gen created");
    }
    catch (e) {
        console.log("gen threw", e.message);
    }
    try {
        await f();
    }
    catch (e) {
        console.log("await in try", e.message);
    }
    console.log("awaited order", await order(arg("awaited")));
    try {
        await k(arg("k"));
    }
    catch (e) {
        console.log("await k rejected", e.message);
    }
}
main();
