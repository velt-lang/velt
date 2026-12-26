async function bad(n) {
    throw new Error("e" + n);
}
async function slow(n) {
    for(let i = 0; i < n; i++){
        await null;
    }
    throw new RangeError("s" + n);
}
async function text() {
    throw "t";
}
async function nothing() {
    throw null;
}
async function late(steps, ok) {
    for(let i = 0; i < steps; i++){
        await null;
    }
    if (ok) {
        return steps;
    }
    throw new Error("l" + steps);
}
await Promise.any([
    bad(1),
    bad(2)
]).catch((e)=>{
    console.log(e.errors.length, e.message, e.name, e instanceof AggregateError, e instanceof Error);
    console.log(e.errors[0].message, e.errors[1].message);
});
await Promise.any([
    slow(5),
    bad(2),
    slow(1)
]).catch((e)=>{
    const a = e;
    console.log(a.errors.map((x)=>x.message).join(), a.errors[0] instanceof RangeError);
});
await Promise.any([
    late(30, false),
    late(10, false),
    late(20, false)
]).catch((e)=>{
    for (const x of e.errors){
        console.log(x.message);
    }
});
await Promise.any([
    bad(1),
    text(),
    nothing()
]).catch((e)=>console.log(e.errors.length, e.errors[1], e.errors[2]));
try {
    await Promise.any([]);
} catch (e) {
    if (e instanceof AggregateError) {
        console.log(e.errors, e.message);
    }
}
console.log(await Promise.any([
    late(5, false),
    late(15, true),
    late(40, true)
]));
await Promise.any([
    Promise.any([
        bad(5)
    ]),
    bad(6)
]).catch((e)=>{
    console.log(e.errors[0] instanceof AggregateError, e.errors[0].errors[0].message, e.errors[1].message);
});
const inputs = [
    bad(7),
    bad(8)
];
await Promise.any(inputs).catch((e)=>console.log(e.errors.length));
await inputs[0].catch((e)=>console.log("again", e.message));
const list = [
    bad(9),
    bad(10)
];
const waiting = Promise.any(list);
list.push(late(1, true));
list[0] = late(2, true);
await waiting.catch((e)=>console.log(e.errors.map((x)=>x.message).join()));
const failures = [
    new Error("1"),
    new TypeError("2")
];
const all = new AggregateError(failures, "both");
failures.push(new Error("3"));
console.log(String(all), all.errors.length, all.errors[0] === failures[0], all.errors.map((x)=>x.name));
const empty = new AggregateError([]);
console.log(empty.errors, empty.message === "", String(empty), empty.cause);
const caused = new AggregateError(new Set([
    1,
    2
]), "set", {
    cause: "why"
});
console.log(caused.errors, caused.cause);
function* gen() {
    yield 3;
    yield 4;
}
console.log(new AggregateError(gen()).errors, new AggregateError(new Map([
    [
        "k",
        1
    ]
])).errors, new AggregateError("ab").errors);
class Several extends AggregateError {
    where;
    constructor(where, errors){
        super(errors, "several"), this.where = where;
        this.name = "Several";
    }
}
const several = new Several("here", [
    "x",
    "y"
]);
console.log(String(several), several.where, several.errors, several instanceof AggregateError);
all.errors.push(5);
console.log(all.errors.length);
all.errors = [
    9
];
const { errors, message } = all;
console.log(errors, message, all.errors === errors);
const held = caused;
console.log(held.errors, held["errors"].length, "errors" in held, "errors" in new Error("x"), Object.keys(empty).includes("errors"));
held.errors = [
    "new"
];
console.log(caused.errors);
