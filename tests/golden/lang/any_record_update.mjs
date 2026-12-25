// check: no leaks
// `r[k] op= v`, `r.k++` and `--r.k` on a `Record<string, any>` (#6580), also of a missing key and as a
// value.
const count = {};
for (const w of "a b a c a".split(" ")) {
    count[w] = (count[w] || 0) + 1;
    count[w]++;
}
console.log(count);
const r = { a: 1, s: "x" };
r.a++;
++r.a;
r["a"] += 2;
r.a -= 1;
r.s += "y";
const n = r.a++ + 1;
const z = ++r.a;
const w = (r.s += "!");
console.log(r, n, z, w);
r.miss += 1;
r.miss2++;
r.str += "q";
console.log(r);
r.a *= 2;
r.a **= 2;
r.a %= 7;
r.a <<= 3;
r.a |= 1;
console.log(r.a);
// The record and the key are evaluated once, before the value.
const log = [];
const get = () => {
    log.push("record");
    return r;
};
const key = () => {
    log.push("key");
    return "a";
};
const value = () => {
    log.push("value");
    return 1;
};
get()[key()] += value();
get().a++;
console.log(log.join(" "), r.a);
class Counter {
    m = { n: 0 };
    inc(k) {
        this.m[k]++;
        return (this.m[k] += 10);
    }
}
const c = new Counter();
console.log(c.inc("n"), c.m);
const list = { xs: [1] };
list.xs.push(2);
list.xs += "";
console.log(list);
// A number names a key of a record held as `any`, too.
const byId = {};
const held = byId;
held[7] = "seven";
held[7] += "!";
console.log(held[7], held[8], byId);
// The record is the one the variable held before the key and the value ran.
let now = { a: 1 };
const old = now;
now.a += (now = { a: 100 }, 2);
console.log(old, now);
const swap = () => {
    now = { a: 7 };
    return 2;
};
const before = now;
now.a += swap();
console.log(before, now);
class Holder {
    r = { a: 1 };
}
const holder = new Holder();
const kept = holder.r;
holder.r["a"] += (holder.r = { a: 9 }, 1);
console.log(kept, holder.r);
const first = now;
now[(now = { a: 50 }, "a")]++;
console.log(first, now);
export {};
