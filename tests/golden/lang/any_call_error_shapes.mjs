// The Node twin of tests/golden/lang/any_call_error_shapes.velt; its .out is what Node 22 prints.
"use strict";
const lib = {
    num(x) {
        if (x === "bad")
            throw new RangeError("bad num");
        return 1;
    },
};
async function aliased(body) {
    return await body();
}
async function orNull(body) {
    return await body();
}
async function orUndefined(body) {
    return await body();
}
async function orString(body) {
    return await body();
}
async function given(a, body) {
    return await body(a);
}
function boxed(body) {
    return body();
}
async function boxedLater(body) {
    return await body();
}
async function inOptions(o) {
    return await o.body();
}
function show(name, e) {
    console.log(name, "caught", e instanceof RangeError, e.message);
}
async function main() {
    for (const k of ["ok", "bad"]) {
        try {
            console.log("aliased async", await aliased(async () => lib.num(k)));
        }
        catch (e) {
            show("aliased async", e);
        }
        try {
            console.log("aliased sync", await aliased(() => lib.num(k)));
        }
        catch (e) {
            show("aliased sync", e);
        }
        try {
            console.log("aliased, written", await aliased(() => lib.num(k)));
        }
        catch (e) {
            show("aliased, written", e);
        }
        try {
            console.log("or null", await orNull(async () => lib.num(k)));
        }
        catch (e) {
            show("or null", e);
        }
        try {
            console.log("or undefined", await orUndefined(async () => lib.num(k)));
        }
        catch (e) {
            show("or undefined", e);
        }
        try {
            console.log("or string", await orString(async () => lib.num(k)));
        }
        catch (e) {
            show("or string", e);
        }
        try {
            console.log("given", await given(k, async (x) => lib.num(x)));
        }
        catch (e) {
            show("given", e);
        }
        try {
            console.log("boxed", boxed(() => ({ v: lib.num(k) })).v);
        }
        catch (e) {
            show("boxed", e);
        }
        try {
            const b = await boxedLater(async () => ({ v: lib.num(k) }));
            console.log("boxed later", b.v);
        }
        catch (e) {
            show("boxed later", e);
        }
        try {
            const r = await inOptions({ name: "o", body: async () => lib.num(k) });
            console.log("in options", r);
        }
        catch (e) {
            show("in options", e);
        }
        const xs = [3, 1, 2];
        try {
            xs.sort((a, b) => lib.num(k) * (a - b));
            console.log("sort", xs.join());
        }
        catch (e) {
            show("sort", e);
        }
        try {
            console.log("toSorted", xs.toSorted((a, b) => lib.num(k) * (b - a)).join());
        }
        catch (e) {
            show("toSorted", e);
        }
    }
}
main();
