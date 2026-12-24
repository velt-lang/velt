const s = Symbol("s");
const t = Symbol("t");
const r = {
    a: 1,
    "3": 2
};
const keys = [
    s,
    "a",
    3,
    true,
    null,
    t
];
r[keys[0]] = 5;
for (const k of keys){
    console.log(r[k], k in r, Object.hasOwn(r, k));
}
for (const k of keys){
    r[k] = 9;
}
for (const k of keys){
    r[k] += 1;
}
console.log(Object.keys(r).join(), r[s], r[t]);
delete r[keys[0]];
delete r[keys[2]];
console.log(Object.keys(r).join(), r[s], r[t]);
class P {
    [Symbol.toPrimitive](h) {
        return h === "string" ? s : 1;
    }
}
const p = new P();
r[p] = 44;
console.log(r[s], r[p], p in r);
delete r[p];
console.log(r[s]);
