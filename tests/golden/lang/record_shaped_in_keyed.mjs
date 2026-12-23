const s = Symbol("s");
function make() {
    return {
        a: "own",
        b: {
            deep: [
                1,
                2
            ]
        },
        c: 3
    };
}
function inn(r, k) {
    return k in r;
}
function own(r, k) {
    return Object.hasOwn(r, k);
}
for (const k of [
    "a",
    "b",
    "c",
    "d",
    "toString",
    s
]){
    console.log(String(k), inn(make(), k), own(make(), k), Reflect.has(make(), k));
}
const r = make();
console.log(inn(r, "toString"), inn(r, "a"), Reflect.ownKeys(r).length);
r[s] = 1;
console.log(inn(r, s), inn(r, "a"), own(r, s), Object.keys(r).join());
delete r.a;
r.e = 5;
console.log(inn(r, "a"), inn(r, "e"), own(r, "b"));
