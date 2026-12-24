// Deep equality compares the keys an object converted from `any` has that its type lacks, as
// Node compares the objects themselves (#5360), and an optional field a value held as `any` has no
// key for counts for nothing.

import { isDeepStrictEqual as deepEqual } from "node:util";

const make = ()=>{
    const s = {};
    s.d = 1;
    s.head = "h";
    s.more = {
        z: [
            1,
            2
        ]
    };
    return s;
};
const slots = make();
const other = make();
other.more.z.push(3);
const changed = other;
const plain = {
    d: 1
};
console.log(deepEqual(slots, make()), deepEqual(slots, changed));
console.log(deepEqual(slots, plain), deepEqual(plain, slots), deepEqual(plain, {
    d: 1
}));
console.log(deepEqual(slots, make()), deepEqual(make(), slots));
const a = {
    slots,
    list: [
        slots
    ]
};
const b = {
    slots: make(),
    list: [
        make()
    ]
};
const c = {
    slots: make(),
    list: [
        plain
    ]
};
console.log(deepEqual(a, b), deepEqual(a, c));
console.log(deepEqual(new Map([
    [
        "k",
        slots
    ]
]), new Map([
    [
        "k",
        make()
    ]
])));
const turned = {};
turned.more = {
    z: [
        1,
        2
    ]
};
turned.head = "h";
turned.d = 1;
console.log(deepEqual(slots, turned));
const w = slots;
w.added = 1;
console.log(deepEqual(slots, make()));
delete w.added;
console.log(deepEqual(slots, make()));
const none = {};
const empty = {};
const unset = {};
unset.d = undefined;
console.log(deepEqual(none, empty), deepEqual(empty, none));
console.log(deepEqual(unset, none), deepEqual(none, unset));
