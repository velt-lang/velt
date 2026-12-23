function assertNever(x) {
    throw new Error("unexpected " + JSON.stringify(x));
}
function label(x) {
    return "reached " + String(x);
}
const f = label;
console.log(f(1));
const g = label;
console.log(g("s"), g(null), g(), g([
    1,
    2
]));
try {
    assertNever({
        kind: "tri"
    });
} catch (e) {
    console.log(e.message);
}
function two(a, n, b) {
    return `${a}-${n}-${b}`;
}
console.log(two("a", 2, "b"), two(undefined, 1));
const arrow = (x)=>typeof x + `${x}`;
console.log(arrow(true), arrow(undefined));
class K {
    p = "p";
    m(x) {
        return this.p + String(x);
    }
    static s(x, y) {
        return relay(x, y) + relay(y, x);
    }
}
function relay(a, b) {
    return [
        a,
        b
    ].join("+");
}
const k = new K();
console.log(k.m(5), k.m({
    a: 1
}));
console.log(relay(1, 2));
function pass(x) {
    return label(x) + "|" + relay(x, x);
}
console.log(pass(7), K.s(1, 2));
function later(x) {
    return ()=>label(x) + String(x);
}
const l = later("z");
console.log(l(), l());
async function slow(x) {
    await null;
    return "slow " + String(x);
}
function area(s) {
    switch(s.kind){
        case "sq":
            return s.s * s.s;
        case "ci":
            return 3 * s.r * s.r;
        default:
            return assertNever(s);
    }
}
console.log(area({
    kind: "sq",
    s: 2
}));
async function main() {
    const both = [
        slow("a"),
        slow("b")
    ];
    console.log(await both[0], await both[1]);
    await Promise.resolve(3).then(label).then((v)=>console.log(v));
}
main();
