// The Node twin of tests/golden/lang/rest_function_types.velt; its .out is what Node 22 prints.
"use strict";
class Refused extends Error {
}
function results(...bs) {
    return bs.map((b) => String(b())).join();
}
function listed(bs) {
    return bs.map((b) => String(b())).join();
}
function named(...bs) {
    return bs.map((b) => String(b())).join();
}
function tagged(t, ...bs) {
    return String(t) + ":" + bs.map((b) => String(b())).join();
}
function some(...bs) {
    return bs.map((b) => String(b())).join(";");
}
function first(...bs) {
    return bs[0]();
}
function given(...bs) {
    return bs.map((b) => String(b(1))).join();
}
async function all(...bs) {
    const rs = await Promise.all(bs.map((b) => b()));
    return rs.map((r) => String(r)).join();
}
async function either(...bs) {
    const out = [];
    for (const b of bs)
        out.push(await b());
    return out.map((x) => String(x)).join();
}
const four = () => 4;
function five() {
    return 5;
}
async function main() {
    console.log(results(() => 1, () => 2), results(() => null, () => "a"), results(four, five));
    console.log(results(() => 1), listed([() => 1, () => undefined, () => 3]));
    console.log(results(() => null), named(() => "a", () => "b"), named(() => "a", () => 1));
    console.log(tagged(1, () => null), tagged(1, () => null, () => 3), tagged("a"));
    console.log(some(() => 1, () => [2, 3]), some(() => ["a"], () => "b"));
    console.log(first(() => first(() => first(() => 1, () => 2), () => 3), () => 4));
    console.log(given((x) => x + 1, (x) => (x > 5 ? x : undefined)));
    console.log(await either(async () => 1, () => 2));
    for (const bad of [false, true]) {
        try {
            const r = await all(async () => {
                if (bad)
                    throw new Refused("refused");
                return 1;
            }, async () => null);
            console.log(r);
        }
        catch (e) {
            console.log("caught", e instanceof Refused);
        }
    }
}
main();
