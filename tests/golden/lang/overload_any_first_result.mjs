// Node twin of overload_any_first_result.velt: prints its .out.

function arr(t) {
    return [
        t,
        t
    ];
}
const s = "str";
const n = 4;
const xs = [];
xs.push(...arr(s));
console.log(xs.length, new Set(arr(s)).size);
const [a, ...rest] = arr(s);
console.log(a, rest);
console.log([
    ...arr(s).entries()
].length);
for (const x of arr(s)){
    console.log(x.length);
}
for (const x of arr(n)){
    console.log(x);
}
console.log(arr(s).map((x)=>x.toUpperCase()), arr(n).length, arr(s)[0].length);
const [p, q] = arr(n);
console.log(p, q);
console.log([
    ...arr(s),
    "z"
], Math.max(...arr(n)));
function one(t) {
    return t;
}
let t = null;
t = one(s);
console.log(t.length);
const u = one(n);
console.log(u, typeof u, `${u}`, one(s).length, one(s) + one(n));
let v = one(s);
console.log(v.length);
v = "other";
console.log(v.length);
const m = new Map();
m.set(one(s), 1);
console.log(m.get("str"), {
    a: one(s),
    b: [
        one(n),
        one(s)
    ]
});
const loose = {
    a: one(n),
    ...{
        b: one(n)
    }
};
console.log(loose, {
    a: one(n)
});
async function later(t) {
    return t;
}
Promise.all([
    later(s),
    later("b")
]).then((v)=>console.log(v.join()));
Promise.race([
    later(s),
    later("b")
]).then((v)=>console.log(v));
later(n).then((v)=>console.log("n", v));
console.log(await later(n), await later(s));
const both = await Promise.all([
    later(s),
    later("b")
]);
console.log(both);
let d = one(s);
console.log(d.length);
let e = one(s);
console.log(e.length);
class H {
    f = null;
    g() {
        this.f = one(s);
        return this.f.length;
    }
}
console.log(new H().g());
const g = await later(s);
console.log(g.length);
const two = 2;
console.log([
    1,
    two
].map((x)=>one(x)));
class Held {
    v;
    constructor(v){
        this.v = v;
    }
}
function mk(x) {
    return Array.isArray(x) ? x : new Held(x);
}
const held = mk(s);
console.log(held.v, held, mk(s) instanceof Held);
function w(t) {
    return t;
}
console.log(w(w(w(w(w(w(w(w(w(w(w(w(s)))))))))))), w(w(w(w(n)))));
Promise.race([
    later(s),
    later("b")
]).then((v)=>console.log("race", v));
later("b").then((v)=>console.log("typed", v));
later(s).then((v)=>console.log("held", v));
