// A cast in a field's default, beside a write to the record.
const shared = { scale: 1 };
class Holder {
    o = shared;
}
const holder = new Holder();
shared["scale"] = 5;
console.log(holder.o.scale, holder.o.shift, new Holder().o.scale);
// A function of std's that is given the record keeps it.
let frozen = [];
function keep() {
    const r = { scale: 1 };
    frozen = Object.freeze([r]);
    r["shift"] = 2;
    return r;
}
const held = keep();
frozen[0]["scale"] = 8;
console.log(held.scale, held.shift);
const own = { scale: 1 };
const later = Promise.resolve(own);
const awaited = (await later);
own["scale"] = 5;
console.log(awaited.scale);
// A property defined on a record: reading it writes another entry.
let reads = 0;
const defined = { scale: 1 };
const all = [defined];
Object.defineProperty(defined, "shift", {
    get() {
        reads++;
        all[0]["scale"] = 9;
        return reads;
    },
    configurable: true,
});
function both(r) {
    const o = r;
    const s = o.shift ?? 0;
    return o.scale + s;
}
console.log(both(defined), reads);
export {};
