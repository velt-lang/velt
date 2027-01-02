const a = {
    t: "a",
    x: 1
}, b = {
    t: "b",
    y: "s"
}, c = {
    t: "c"
};
const name = (s)=>s.t === "a" ? "a" + s.x : s.t === "b" ? "b" + s.y : "c";
console.log([
    name(a),
    name(b),
    name(c)
].join());
const all = [
    a,
    b,
    c
];
console.log(all.map(name).join());
const mk = (i)=>({
        t: "b",
        y: "m" + i
    });
console.log(name(mk(3)));
const yes = {
    ok: true,
    v: 3
}, no = {
    ok: false,
    e: "bad"
};
const res = (r)=>r.ok ? "v" + r.v : r.e;
console.log(res(yes), res(no));
const two = {
    k: 2,
    q: 8
};
const n2 = two;
console.log(n2.k === 2 ? n2.q : -1);
const px = new Proxy(all[1], {
    get: (o, k)=>k === "y" ? "proxied" : o[k]
});
console.log(name(px));
const plain = {
    t: "zz",
    x: 4
};
const v = new Proxy(plain, {});
console.log(v.t, v.x);
