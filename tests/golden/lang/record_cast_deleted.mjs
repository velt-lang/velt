// The Node twin of tests/golden/lang/record_cast_deleted.velt; its .out is what Node 22 prints.
// A `delete` through the record an object is cast to: an optional property of the object goes, as
// in JavaScript (#6427); one the object always has stays, with Node's `TypeError` for an object
// that keeps its properties (record_cast_deleted.mjs seals that one).
const made = new Proxy({}, {});
const base = { href: "h", target: "t" };
function drop(a, k) {
    delete a[k];
}
const r = base;
drop(r, "href");
console.log(base.href, "href" in base, Object.keys(base).join(), base);
console.log(r["href"], "href" in r, Object.keys(r).join(), r);
drop(r, "href");
drop(r, "other");
console.log(Object.keys(r).length);
base.href = "again";
console.log(r["href"], Object.keys(r).join(), JSON.stringify(base));
r["target"] = undefined;
console.log("target" in base, Object.keys(base).join());
delete r["target"];
console.log("target" in base, Object.keys(base).join());
// Through `any` values, and in a loop over the keys.
const wide = { a: 1, b: { n: 2 }, c: "s" };
const w = wide;
for (const k of Object.keys(w)) {
    if (k !== "c")
        delete w[k];
}
console.log(wide, wide.b, w);
// A property the object always has.
const fixed = { a: "x", b: "y" };
const f = fixed;
delete f["b"];
Object.seal(fixed);
try {
    delete f["a"];
}
catch (e) {
    console.log(e.name, e.message);
}
console.log(fixed);
