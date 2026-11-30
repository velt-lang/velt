// Node twin of async_default_rejects.velt (#4084): prints async_default_rejects.out.
"use strict";
// A default of an async function or method that throws rejects the promise the call returns,
// as in Node, instead of throwing at the call (#4084): the function applies such a default
// itself. Left out and passed as `undefined`; a plain function, a method, an override called
// through its base, an async arrow and a call through `any`; with `.then(_, onRejected)`, and
// with `await` in a `try`. A default that can't throw, and a passed argument, are as before.
function boom() {
    throw new Error("boom");
}
let n = 0;
function next() {
    n++;
    return n;
}
async function f(x = boom()) {
    return x;
}
async function g(a, b = a + next()) {
    return a + b;
}
class B {
    async m(x = next()) {
        return x;
    }
}
class D extends B {
    async m(x = boom()) {
        return x * 10;
    }
}
const arrow = async (x = boom()) => x;
const report = (what) => (e) => console.log(what, "rejected", e.message);
f().then((v) => console.log("f", v), report("f()"));
f(undefined).then((v) => console.log("f", v), report("f(undefined)"));
f(4).then((v) => console.log("f(4)", v), report("f(4)"));
new D().m().then((v) => console.log("m", v), report("D.m()"));
const b = new D();
b.m().then((v) => console.log("m", v), report("base m()"));
arrow().then((v) => console.log("arrow", v), report("arrow()"));
const t = new D();
t.m().then((v) => console.log("any m", v), report("any m()"));
console.log("after calls", n);
async function main2() {
    try {
        await f();
    }
    catch (e) {
        console.log("await caught", e.message);
    }
    console.log(await g(1), await g(1, 2), await b.m(3), await new B().m(), n);
}
main2();
