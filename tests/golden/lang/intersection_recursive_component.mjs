// A value made by a generic function whose result takes `P & { c?: string }`, called in its own
// initializer's closure. Expected output: Node's.
function component(f) {
    return (p) => f(false) + (p.c ?? "");
}
const R = component((again) => again ? R({ n: 0 }) : "one");
console.log(R({ n: 2 }));
function counted(f) {
    let k = 0;
    return (p) => f(k++ < 2) + (p.c ?? "-");
}
const Twice = counted((again) => again ? "<" + Twice({ n: 0, c: "in" }) + ">" : "one");
console.log(Twice({ n: 2 }), Twice({ n: 1, c: "x" }));
