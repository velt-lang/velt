class Holder {
    app = null;
}
function make(n) {
    return {
        name: n,
        hello () {
            return "hi " + this.name;
        },
        id () {
            return n.length;
        }
    };
}
function show(a) {
    return a === null ? "null" : a.hello();
}
function same(x, y) {
    return x === y;
}
function text(e) {
    return e.name + ": " + e.message;
}
function tests(ctx) {
    console.log(ctx.app === null, ctx.app == null, !ctx.app, show(ctx.app), typeof ctx.app);
    console.log(ctx.app ?? "none", (ctx.app || ctx.list[1]).hello(), ctx.app?.hello(), ctx.app?.name);
    console.log(ctx.app, String(ctx.app), JSON.stringify({
        a: ctx.app
    }));
    console.log(ctx.list.length, ctx.list[0] === null, show(ctx.list[1]));
    const b = ctx.app;
    const n = ctx.app;
    const u = ctx.app;
    console.log(b === null, b?.id(), n === null, n, u === null, u);
    console.log({
        ...ctx
    }.app === null);
}
function errors(ctx) {
    try {
        ctx.app.hello();
    } catch (e) {
        console.log(text(e));
    }
    try {
        console.log(ctx.app.name);
    } catch (e) {
        console.log(text(e));
    }
    try {
        ctx.app.name = "x";
    } catch (e) {
        console.log(text(e));
    }
}
function identity() {
    const a = null;
    const b = null;
    const c = undefined;
    const d = make("d");
    console.log(a === b, a === c, a === d, d === d, a !== b, same(a, b), same(a, c), same(a, d));
    console.log([
        a,
        d
    ].indexOf(b), [
        d,
        a
    ].includes(b), new Set([
        a,
        b,
        d
    ]).size);
    const m = new Map([
        [
            a,
            1
        ],
        [
            d,
            2
        ]
    ]);
    console.log(m.get(b), m.get(d), m.has(c));
}
function filled(ctx) {
    const before = ctx.app;
    ctx.app = make("z");
    console.log(show(ctx.app), ctx.app.name, ctx.app.id(), ctx.app === before);
    ctx.app.name = "y";
    console.log(ctx.app.hello(), before === null);
    ctx.app = null;
    console.log(ctx.app === null);
    ctx.app = null;
    console.log(ctx.app === null);
    ctx.app = undefined;
    console.log(ctx.app === undefined, ctx.app == null);
    const h = new Holder();
    console.log(h.app === null);
    h.app = make("h");
    console.log(show(h.app));
}
async function later(h) {
    const a = h.app;
    h.app = null;
    await Promise.resolve(0);
    return a.hello() + " " + (h.app === null);
}
async function main() {
    const ctx = {
        app: null,
        list: [
            null,
            make("l")
        ]
    };
    tests(ctx);
    errors(ctx);
    identity();
    filled(ctx);
    const h = new Holder();
    h.app = make("later");
    console.log(await later(h));
}
await main();
