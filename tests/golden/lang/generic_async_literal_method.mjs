"use strict";
// check: no leaks
// A generic `async` method of an object literal, or arrow in a list, with its result type written
// (`Promise<T>`): its result, and what it rejects with. It was refused where it throws, and gave a
// wrong result in a program that holds a throwing function as `any`.
// Node twin: generic_async_literal_method.mjs.
const lib = {
    boom: (n) => {
        if (n > 1)
            throw new RangeError("boom " + n);
        return n;
    },
};
class Left extends Error {
    code = 1;
}
class Right extends Error {
    text = "right";
}
const plain = {
    async run(work) {
        return work();
    },
    async pair(a, b) {
        return [a, b];
    },
    async size(v) {
        return v.length;
    },
};
console.log(await plain.run(() => 5), await plain.run(() => "text"), await plain.pair(1, "b"));
console.log(await plain.size({ length: 3 }), await plain.size({ length: 4, k: 1 }));
// Two of one type that reject with errors of their own.
const left = {
    async go(v, n) {
        if (n > 0)
            throw new Left("left " + n);
        return v;
    },
};
const right = {
    async go(v, n) {
        if (n > 0)
            throw new Right("right " + n);
        return v;
    },
};
for (const n of [0, 1]) {
    try {
        console.log(await left.go("l", n));
    }
    catch (e) {
        console.log(e instanceof Left, e.message);
    }
    try {
        console.log(await right.go(7, n));
    }
    catch (e) {
        console.log(e instanceof Right, e.message);
    }
}
// In a list, nested, from a function with a type parameter of its own, and rejecting through a call.
const list = [async (v) => [v, v]];
console.log(await list[0](true), await list[0]("s"));
async function rejects() {
    throw new Error("inner");
}
function outer(u) {
    return {
        async both(v) {
            const inner = {
                async id(x) {
                    return x;
                },
            };
            return [await inner.id(v), u];
        },
        async fails(v) {
            await rejects();
            return v;
        },
    };
}
console.log(await outer("u").both(5), await outer(1).both({ k: 2 }));
try {
    await outer(1).fails(2);
}
catch (e) {
    console.log("caught", e.message);
}
try {
    lib.boom(9);
}
catch (e) {
    console.log("caught", e.message);
}

