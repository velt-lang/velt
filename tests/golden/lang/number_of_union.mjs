let calls = 0;
function next(x) {
    calls++;
    return x;
}
function both(x) {
    return Number(x);
}
function text(x) {
    return Number(x);
}
function all(x) {
    return Number(x);
}
function maybe(x) {
    return Number(x);
}
function none(x) {
    return Number(x) + 1;
}
function key(x) {
    return Number(x);
}
const held = {
    v: "12"
};
console.log(both(3), both(2.5), both(-0.0), both(9007199254740993));
console.log(text("7"), text(" 0x10 "), text(""), text("seven"), text(8.5), text(NaN));
console.log(all("1e3"), all(4), all(true), all(false), all(null), all(undefined));
console.log(maybe(5), maybe(undefined), none(null), none(1), key("7"), key(8), key(true));
console.log(Number(held.v), Number(held.w), held.v, Number(next("5")), calls);
held.v = 13;
held.w = 1;
console.log(Number(held.v) + Number(held.w), Object.is(both(-0.0), -0));
const list = [
    "1",
    2,
    "x"
];
console.log(list.map((x)=>Number(x)), list.map(Number), list);
let sum = 0;
for (const x of list.slice(0, 2)){
    sum += Number(x);
}
console.log(sum);
class Box {
    n;
    constructor(n){
        this.n = n;
    }
    valueOf() {
        return this.n * 10;
    }
}
function shown(c) {
    if (typeof c === "number") {
        const n = Number(c);
        return Number.isInteger(n) ? `int ${n}` : `part ${n}`;
    }
    return `other ${Number(c)}`;
}
const kids = [
    new Box(4),
    7,
    7.5,
    "8",
    true,
    null,
    undefined,
    [
        9
    ],
    [],
    [
        1,
        2
    ]
];
console.log(kids.map(shown).join(", "));
const field = {
    c: 3
};
console.log(Number(field.c), Number(kids[0]), Number(kids[6]));
field.c = new Box(2);
console.log(Number(field.c));
let reads = 0;
function nextPlace() {
    reads += 1;
    return reads - 1;
}
const places = [
    new Box(1),
    "5",
    new Box(3),
    4
];
const fields = [
    {
        c: new Box(5)
    },
    {
        c: 6
    },
    {
        c: [
            7
        ]
    }
];
console.log(places.map(()=>Number(places[nextPlace()])).join(", "), reads);
reads = 0;
console.log(fields.map(()=>Number(fields[nextPlace()].c)).join(", "), reads);
class Writer {
    valueOf() {
        written[0] = "gone";
        return 11;
    }
}
const written = [
    new Writer()
];
console.log(Number(written[0]), written[0]);
