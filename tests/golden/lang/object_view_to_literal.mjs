const o = {
    m: 2,
    n: 2
};
const w = o;
w.m = 1;
console.log(o.m, w.m);
function flip(u) {
    const v = u;
    v.k = "y";
    v.m = false;
    console.log(v.k, v.m);
}
const p = {
    m: true,
    k: "x"
};
flip(p);
console.log(p.k, p.m);
function change(u) {
    const v = u;
    console.log(v.t);
    v.t = "b";
    console.log(v.t, JSON.stringify(v));
}
const s = {
    t: "a",
    q: 1
};
change(s);
console.log(s.t);
class Lamp {
    mode = "off";
    watts = 1;
}
const lamp = new Lamp();
const seen = lamp;
seen.mode = "on";
console.log(lamp.mode);
lamp.mode = "off";
console.log(seen.mode);
function size(u) {
    const v = u;
    return v.size === 2 ? 20 : 10;
}
console.log(size({
    size: 2,
    z: 1,
    e: 3
}), size({
    size: 1,
    z: 1,
    e: 3
}));
const list = {
    xs: [
        1,
        2
    ],
    n: 1
};
const narrow = list;
narrow.xs[0] = 2;
narrow.n = 5;
console.log(list.xs[0], list.n);
