function show(x) {
    console.log(x.b);
}
function pass(w) {
    show(w);
}
const o = {
    a: 5,
    b: 1
};
pass(o);
function through(x) {
    const y = x;
    return y.k;
}
const kept = {
    k: 7,
    only: "x",
    b: 2
};
console.log(through(kept));
function build(p) {
    return {
        v: p.v
    };
}
const whole = {
    w: 3,
    v: 4
};
console.log(build({
    v: whole.v
}).w, build({
    v: whole.v
}).v);
