// The Node twin of recursive_alias_call_elements.velt (#6084); its .out is what Node 22 prints.
let calls = 0;
function g() {
    calls++;
    return calls;
}
function s() {
    return "s" + calls;
}
class P {
    n;
    constructor(n){
        this.n = n;
    }
    twice() {
        return this.n * 2;
    }
}
const p = new P(4);
const yes = true;
const a = [
    g(),
    "x",
    [
        g() + 1
    ]
];
const b = [
    s(),
    [
        p.twice(),
        [
            `t${p.n}`,
            -p.n
        ]
    ],
    p.n > 3 ? "big" : "small"
];
const c = [
    g() > 0,
    !yes
];
console.log(a, b, c, calls);
function nested(x) {
    if (typeof x === "string") {
        return 1;
    }
    let n = 0;
    for (const e of x){
        n += typeof e === "number" || typeof e === "boolean" ? 1 : nested(e);
    }
    return n;
}
console.log(nested([
    g(),
    [
        s(),
        [
            g() * 2,
            s()
        ]
    ]
]), nested(a), nested(b), nested(c), calls);
