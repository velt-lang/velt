class Sevens extends Set {
    [Symbol.iterator]() {
        return new Set([
            7,
            8
        ]).values();
    }
}
class More extends Sevens {
}
class Values extends Set {
    values() {
        return new Set([
            7
        ]).values();
    }
}
class Doubled extends Set {
    add(v) {
        return super.add(v * 2);
    }
}
const own = new Sevens([
    5
]);
for (const v of own){
    console.log(v);
}
console.log([
    ...own
], Math.max(...own), own.size);
const more = new More([
    5
]);
for (const v of more){
    console.log(v);
}
const values = new Values([
    5
]);
for (const v of values){
    console.log(v);
}
console.log([
    ...values
]);
const doubled = new Doubled([
    1,
    2
]);
for (const v of doubled){
    if (v < 10) {
        doubled.add(v + 10);
    }
    console.log(v);
}
class Failing extends Set {
    [Symbol.iterator]() {
        throw new RangeError("own");
    }
}
const failing = new Failing([
    1
]);
try {
    for (const v of failing){
        console.log(v);
    }
} catch (e) {
    console.log("caught", e.message, e instanceof RangeError);
}
function sum(x) {
    let n = 0;
    try {
        for (const v of x){
            if (v === 2) {
                throw new Error("body");
            }
            n += v;
        }
        return "sum " + n;
    } catch (e) {
        return e.message;
    } finally{
        console.log("finally");
    }
}
console.log(sum([
    1,
    2
]), sum(new Set([
    1
])), sum(failing));
