"use strict";
// A bigint that may be null or undefined is a key by its value too, and `===` of a type parameter compares it
// so.
function found(name, key) {
    const m = new Map();
    for (let i = 0; i < 1000; i++) {
        m.set(key(i), i);
    }
    let hits = 0;
    for (let i = 0; i < 1000; i++) {
        hits += m.has(key(i)) ? 1 : 0;
    }
    for (let i = 0; i < 1000; i += 2) {
        m.delete(key(i));
    }
    console.log(name, hits, m.size, new Set([key(3), key(3), key(4)]).size);
}
const big = (i) => BigInt(i) * BigInt(2) ** BigInt(64) + BigInt(i);
found("bigint", (i) => big(i));
found("null", (i) => (i % 7 === 0 ? null : big(i)));
found("undefined", (i) => (i % 7 === 0 ? undefined : big(i)));
found("both", (i) => (i % 7 === 0 ? null : i % 5 === 0 ? undefined : big(i)));
found("union", (i) => (i % 3 === 0 ? `s${i}` : i % 5 === 0 ? null : big(i)));
found("unknown", (i) => (i % 3 === 0 ? i : big(i)));
function same(a, b) {
    return a === b;
}
console.log(same(big(3), big(3)), same(big(3), null));
console.log(same(null, null), same(big(3), big(4)));
console.log(same(null, undefined));
console.log([big(1), null].includes(big(1)), [null, big(1)].indexOf(big(1)), [big(1), null].indexOf(null));
