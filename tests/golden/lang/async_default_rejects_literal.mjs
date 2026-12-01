// Node twin of async_default_rejects_literal.velt (#4084): prints async_default_rejects_literal.out.
"use strict";
class A {
    async m(x = 1) {
        return x;
    }
}
class T extends A {
    async m(x = 2) {
        if (x > 100) {
            throw new Error("big");
        }
        return x * 100;
    }
}
async function main() {
    const t = new T();
    try {
        console.log(await t.m(200));
    }
    catch (e) {
        console.log("rejected", e.message);
    }
}
main();
