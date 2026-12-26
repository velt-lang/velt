// Node twin of tests/golden/lang/as_const_tags_in_tuples.velt.
const r = (k)=>k ? {
        ok: "y",
        v: 1
    } : {
        ok: "n",
        e: "no"
    };
const mixed = [
    "a",
    {
        id: 7
    }
];
const x = r(mixed[1].id > 3);
console.log(x.ok === "y" ? x.v + mixed[1].id : x.e + mixed[0]);
const a = [
    r(true),
    "z"
];
const h = a[0];
if (h.ok === "y") {
    console.log(h.v, a[1].length);
}
