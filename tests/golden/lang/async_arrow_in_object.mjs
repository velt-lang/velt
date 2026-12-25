// The Node twin of tests/golden/lang/async_arrow_in_object.velt; its .out is what Node 22 prints.
"use strict";
class Refused extends Error {
    constructor(what) {
        super(what);
        this.name = "Refused";
    }
}
function work(what, bad) {
    if (bad)
        throw new Refused(what);
    return what.length;
}
async function plain(o) {
    return await o.body();
}
async function inline(o) {
    return await o.body();
}
async function named(o) {
    return await o.body();
}
async function job(o) {
    return await o.body();
}
async function two(o) {
    return [await o.a(), await o.b()];
}
async function nested(o) {
    return await o.inner.body();
}
async function all(tasks) {
    const out = [];
    for (const t of tasks)
        out.push(await t.body());
    return out;
}
async function maybe(t) {
    return t ? await t.body() : null;
}
function show(name, e) {
    console.log(name, "caught", e instanceof Refused, e.message);
}
async function main() {
    for (const bad of [false, true]) {
        const o = { body: async () => work("local", bad) };
        try {
            console.log("local", await o.body());
        }
        catch (e) {
            show("local", e);
        }
        try {
            console.log("plain", await plain({ body: async () => work("plain", bad) }));
        }
        catch (e) {
            show("plain", e);
        }
        try {
            const r = await inline({ body: async () => work("inline", bad) });
            console.log("inline", r + 1);
        }
        catch (e) {
            show("inline", e);
        }
        try {
            const r = await named({ name: "n", body: async () => work("named", bad) });
            console.log("named", r + 1);
        }
        catch (e) {
            show("named", e);
        }
        try {
            const r = await job({ body: async () => work("job", bad) });
            console.log("job", r + 1);
        }
        catch (e) {
            show("job", e);
        }
        try {
            const r = await two({ b: async () => work("two", bad), a: () => 7 });
            console.log("two", r.join());
        }
        catch (e) {
            show("two", e);
        }
        try {
            const r = await nested({ inner: { body: async () => work("nested", bad) } });
            console.log("nested", r + 1);
        }
        catch (e) {
            show("nested", e);
        }
        try {
            const r = await all([
                { name: "a", body: () => 1 },
                { name: "b", body: async () => work("all", bad) },
            ]);
            console.log("all", r.join());
        }
        catch (e) {
            show("all", e);
        }
        try {
            const r = await maybe({ name: "m", body: async () => work("maybe", bad) });
            console.log("maybe", r);
        }
        catch (e) {
            show("maybe", e);
        }
    }
}
main();
