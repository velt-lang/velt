// check: no leaks
// `r[k] += v`, `r.k++` and `--r.k` on a `Record<string, any>`, also of a missing key and as a value.
// They were compile errors. Node twin: any_record_update.mjs.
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
let calls = 0;
function get() { calls++; return r; }
function key() { calls++; return "a"; }
get()[key()] += 1;
get().a++;
get()[key()]--;
console.log(calls, r.a);
class C {
    m = { n: 0 };
    inc(k) { this.m[k]++; return this.m[k] += 10; }
}
const c = new C();
console.log(c.inc("n"), c.m);
export {};
