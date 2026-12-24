// The Node twin of tests/golden/lang/tuple_result_infer.velt; its .out is what Node 22 prints.
"use strict";
class Refused extends Error {
}
function text(f) {
    return JSON.stringify(f());
}
function swapped(f) {
    const [t, u] = f(1);
    return [u, t];
}
function three(f) {
    const [a, b, c] = f(2);
    return [c, b, a];
}
function optional(f) {
    const r = f();
    return r ? String(r[0]) + r[1] : "none";
}
function entries(f, n) {
    const m = new Map();
    for (let i = 0; i < n; i++) {
        const [k, v] = f(i);
        m.set(k, v);
    }
    return m;
}
function list(f) {
    return f().map(([a, b]) => String(a) + b).join();
}
function field(f) {
    return String(f().p[0]);
}
function rest(...fs) {
    return fs.map((f) => String(f()[0]) + f()[1]).join();
}
function state(f) {
    const [s, set] = f();
    set(s);
    return s;
}
async function later(f) {
    const [t, s] = await f();
    return String(t) + s;
}
function own(bad) {
    if (bad)
        throw new Refused("refused");
    return 1;
}
async function main() {
    console.log(text(() => [1, "a"]), text(() => [[1, 2], "b"]), text(() => [{ k: 1 }, "c"]));
    const [s, n] = swapped((x) => [x + 1, "n" + x]);
    console.log(s.length, n + 1);
    const early = swapped((x) => {
        if (x > 5)
            return [0, "zero"];
        return [x, "x"];
    });
    console.log(early[0].toUpperCase(), early[1] * 2);
    const [c, b, a] = three((n) => [n, "s", { k: n }]);
    console.log(c.k, b.length, a + 1);
    console.log(optional(() => [1, "a"]), optional(() => (n > 0 ? [n, "p"] : null)));
    console.log([...entries((i) => ["k" + i, i * 2], 3)].map(([k, v]) => k + v).join());
    console.log(list(() => [[1, "a"], [2, "b"]]), field(() => ({ p: [1, "a"], n: 2 })));
    console.log(rest(() => [1, "a"], () => {
        return [2, "b"];
    }));
    let kept = 0;
    console.log(state(() => [
        kept + 1,
        (v) => {
            kept = v;
        },
    ]), kept);
    console.log(await later(async () => [1, "a"]));
    for (const bad of [false, true]) {
        try {
            console.log(text(() => [own(bad), "a"]));
        }
        catch (e) {
            console.log("caught", e instanceof Refused);
        }
    }
}
main();
