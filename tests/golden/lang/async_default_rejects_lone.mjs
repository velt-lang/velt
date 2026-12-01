// Node twin of async_default_rejects_lone.velt (#4084): prints async_default_rejects_lone.out.
"use strict";
function boom() {
    throw new Error("boom");
}
class A {
    async m(x = 1) {
        return x;
    }
}
class C extends A {
    async m(x = boom()) {
        return x + 1;
    }
}
async function main() {
    const c = new C();
    c.m().then((v) => console.log("then c", v), (e) => console.log("then c rejected", e.message));
    try {
        console.log("await c.m()", await c.m());
    }
    catch (e) {
        console.log("await rejected", e.message);
    }
}
main();
