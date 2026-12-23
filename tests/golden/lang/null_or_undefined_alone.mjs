class H {
    n = null;
    o;
}
const w = (x) => String(x);
function pick(k) {
    if (k === 0) {
        return null;
    }
    if (k === 1) {
        return undefined;
    }
    return;
}
function name(x, y) {
    switch (x) {
        case null:
            return "null " + w(y);
        case undefined:
            return "undefined " + w(y);
    }
}
function same(x) {
    return x;
}
async function later(k) {
    return pick(k);
}
async function main() {
    const h = new H();
    console.log(h, h.n === null, h.n == undefined);
    h.n = undefined;
    console.log(h, h.n === null, h.n === undefined, h.o);
    const xs = [pick(0), pick(1), pick(2)];
    console.log(xs, xs.map((x) => typeof x), JSON.stringify(xs));
    console.log(xs.indexOf(null), xs.indexOf(undefined), xs.includes(undefined));
    console.log(name(pick(0)), name(pick(1)), name(null, null), name(undefined, undefined));
    const m = new Map([
        ["a", null],
        ["b", undefined],
    ]);
    console.log(m, m.get("a"), m.get("b"));
    const o = { a: null };
    console.log(o, JSON.stringify(o));
    o.b = null;
    o.a = undefined;
    console.log(o, JSON.stringify(o));
    const wide = pick(0);
    const narrow = pick(1);
    console.log(wide, narrow, same(pick(0)), same(pick(1)), same(null));
    let u = null;
    const set = () => {
        u = undefined;
    };
    set();
    console.log(u);
    const fn = (x) => x;
    console.log(fn(null), fn(undefined), pick(0) == pick(1), pick(0) === pick(1), pick(0) === pick(0));
    const a = pick(0);
    const b = pick(1);
    console.log(a, b, a === null, b === undefined, a, b);
    console.log(`${pick(0)}`, "" + pick(1), !pick(0), pick(0) ? 1 : 2, Object.is(pick(0), null));
    console.log(pick(0) ?? 4, pick(1) || 5, pick(0) && 6, pick(1) && 6, {
        ...{ q: pick(0), r: pick(1) },
    });
    console.log(await later(0), await later(1));
}
main();
