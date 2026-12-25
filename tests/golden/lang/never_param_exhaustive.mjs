function store(e) {
    const x = e;
    return x.message;
}
function strict(x) {
    const y = x;
    const z = y;
    return "kept " + typeof y + String(z);
}
console.log(store(new Error("m")));
try {
    console.log(strict(1));
} catch (e) {
    console.log("caught", e.message);
}
function mustThrow(x) {
    const _exhaustive = x;
    throw new RangeError("no case for " + JSON.stringify(_exhaustive));
}
function apply(op, a, b) {
    if (op === "add") {
        return a + b;
    }
    if (op === "sub") {
        return a - b;
    }
    return mustThrow(op);
}
const loose = apply;
console.log(loose("sub", 5, 2));
for (const bad of [
    {
        k: 1
    },
    [
        1
    ],
    "x",
    null
]){
    try {
        mustThrow(bad);
    } catch (e) {
        console.log(e.name, e.message);
    }
}
