const a = [
    1,
    2
];
for(const k in a){
    a[k] = a[k] * 2;
}
console.log(a);
function copy(src, to) {
    for (const k of Object.keys(src)){
        to[k] = src[k];
    }
    return to;
}
console.log(copy([
    "x",
    "y"
], []), copy([
    1,
    2,
    3
], [
    0,
    0,
    0,
    9
]), copy([
    {
        q: 1
    },
    null
], []));
const typed = [
    1,
    2,
    3
];
const t = typed;
t["1"] = 20;
t["3"] = 4;
console.log(typed, typed.length, t["1"], t["01"]);
const objects = [
    {
        v: 1
    },
    {
        v: 2
    }
];
const held = objects;
const next = {
    v: 9
};
held["0"] = next;
console.log(objects[0] === next, objects.map((o)=>o.v).join());
const mixed = [
    1,
    "a",
    null
];
const m = mixed;
m["0"] = "s";
m["1"] = 2;
m["3"] = null;
console.log(mixed);
const nested = [
    [
        1
    ],
    [
        2
    ]
];
nested["0"]["0"] = 5;
nested["1"]["1"] = 6;
console.log(JSON.stringify(nested));
const parts = [
    "a",
    1
];
const loose = parts;
const key = "2";
loose[key] = "any key";
loose[String(loose.length)] = "end";
console.log(loose, parts.length);
loose["length"] = 1;
console.log(loose);
const pair = [
    1,
    "x"
];
const p = pair;
const again = p;
p["0"] = 5;
p["1"] = "y";
console.log(pair[0], again[1]);
const big = [];
for(let i = 0; i < 1000; i++){
    big[String(i)] = i;
}
let sum = 0;
for(const k in big){
    sum += big[k];
}
console.log(big.length, sum);
