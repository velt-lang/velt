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
