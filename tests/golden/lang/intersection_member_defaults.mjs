// Defaults in patterns of `P & { extra?: string }`, in parameters and declarations: they apply
// where the member is `undefined` or absent, not where it is `null`. Expected output: Node's.
function f({ extra = "def" }) {
    return extra;
}
function g(p) {
    const { n = 3 } = p;
    return n * 2;
}
function h(p) {
    const { extra: e = "d" } = p;
    return e;
}
const k = ({ extra = "arrow", n }) => extra + n;
console.log(f({ extra: "a" + 1 }), f({ s: 1 }), g({ s: 1 }), g({ s: 1, n: 5 }), h({ s: 1 }), k({ s: 1 }));
function nul({ a = 5, s = "d" }) {
    return `${a} ${s}`;
}
console.log(nul({ k: 1 }), nul({ k: 1, a: null, s: "x" }), nul({ k: 1, a: 2 }));
function deep(p) {
    const { d: { a = "da" } = {} } = p;
    return a;
}
console.log(deep({ k: 1 }), deep({ k: 1, d: { a: "x" } }));
