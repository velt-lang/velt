// Node twin of async_default_rejects_virtual.velt (#4084): prints async_default_rejects_virtual.out.
"use strict";
function boom() {
    throw new Error("boom");
}
let n = 0;
function next() {
    n++;
    return n;
}
function report(what, p) {
    return p.then((v) => console.log(what, "ok", v), (e) => console.log(what, "rejected", e.message));
}
class A {
    async m(x = 1) {
        return x;
    }
}
class B extends A {
    async m(x = boom()) {
        return x * 10;
    }
}
class T extends A {
    async m(x = next()) {
        if (x > 100) {
            throw new Error("big");
        }
        return x * 100;
    }
}
class CJ {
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
async function main() {
    const a = new B();
    await report("a.m()", a.m());
    await report("a.m(3)", a.m(3));
    try {
        console.log(await a.m());
    }
    catch (e) {
        console.log("await a.m()", e.message);
    }
    const t = new T();
    await report("t.m()", t.m());
    await report("t.m(200)", t.m(200));
    await report("new A().m()", new A().m());
    const j = new CJ();
    await report("CJ.m()", new CJ().m());
    await report("j.m(4)", j.m(4));
    try {
        console.log(await new CJ().m());
    }
    catch (e) {
        console.log("await CJ.m()", e.message);
    }
    const ab = new Co();
    await report("Co.r()", new Co().r());
    await report("ab.r(6)", ab.r(6));
    try {
        console.log(await new Co().r());
    }
    catch (e) {
        console.log("await Co.r()", e.message);
    }
}
main();
