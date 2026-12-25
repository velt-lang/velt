// Node twin of record_view_number_fields.velt.
function made() {
    return {
        i8: 1,
        u8: 1,
        i32: 1,
        u32: 1,
        i64: 1,
        u64: 1,
        f32: 1.5,
        f64: 1.5,
        s: "a",
        b: false,
        lit: "x",
        orNull: null,
        either: "e",
        xs: [
            1
        ],
        any: null
    };
}
const t = made();
const r = t;
r["i8"] = -8;
r["u8"] = 255;
r["i32"] = -7;
r["u32"] = 4000000000;
r["i64"] = 2;
r["u64"] = 9007199254740991;
r["f32"] = 2.5;
r["f64"] = 0.1;
r["s"] = "b" + t.i32;
r["b"] = true;
r["lit"] = "y";
r["opt"] = 4;
r["optInt"] = 5;
r["orNull"] = 6;
r["either"] = 7;
r["xs"] = [
    1,
    2
];
r["any"] = "any";
console.log(t.i8, t.u8, t.i32, t.u32, t.i64, t.u64, t.f32, t.f64);
console.log(t.s, t.b, t.lit, t.opt, t.optInt, t.orNull, t.either, t.xs, t.any);
for (const k of [
    "i8",
    "i32",
    "i64",
    "f32",
    "f64"
]){
    r[k] = r[k] + 1;
}
r["u8"] = r["u8"] - 5;
r["i32"] = r["i32"] + 1;
t.i64 = 40;
r["i64"] = r["i64"] + 2;
Object.assign(r, {
    u32: 3,
    s: "assigned"
});
console.log(t.i8, t.u8, t.i32, t.u32, t.i64, t.f32, t.f64, t.s, r["i64"], r["i32"]);
r["orNull"] = null;
r["optInt"] = undefined;
r["either"] = "text";
console.log(t.orNull, t.optInt, t.either);
class C {
    n = 1;
    f = 1;
    set twice(v) {
        this.n = v * 2;
    }
}
const c = new C();
const held = c;
const rc = held;
rc["n"] = 3;
rc["f"] = 0.5;
console.log(c.n, c.f);
rc["twice"] = 4;
console.log(c.n, rc.n);
const counts = {
    a: 1
};
const rr = counts;
rr["a"] = 5;
rr["b"] = 6;
console.log(counts.a, counts.b, Object.keys(counts).join());
