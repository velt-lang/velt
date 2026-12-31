class State {
    text;
    constructor(text){
        this.text = text;
    }
    match(arms) {
        return this.text === "none" ? undefined : arms.ready(this.text);
    }
}
const empty = ()=>null;
function show(t) {
    console.log(t);
}
show(new State("x").match({
    ready: (x)=>x === "" ? empty() : x
}));
show(new State("").match({
    ready: (x)=>x === "" ? empty() : x
}));
show(new State("none").match({
    ready: (x)=>x === "" ? empty() : x
}));
show(new State("deep").match({
    ready: (x)=>[
            x,
            [
                x,
                null
            ]
        ]
}));
function listed(x) {
    return x === undefined ? [] : [
        x
    ];
}
function maybe(x) {
    return x;
}
for (const v of [
    "s",
    null,
    undefined
]){
    const a = listed(v);
    const c = maybe(v);
    console.log(a, c, listed(v).length);
}
const n = 4;
console.log(listed(n), listed(null));
function first(xs) {
    return xs[0];
}
function firstOrNull(xs) {
    return xs.length === 0 ? null : xs[0];
}
const f = first([
    "f"
]);
const g = firstOrNull([
    "g"
]);
const none = first([]);
console.log(f, g, none);
