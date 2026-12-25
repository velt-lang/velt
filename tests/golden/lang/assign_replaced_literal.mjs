// Node twin of assign_replaced_literal.velt.
let g = {
    v: 1
};
const gr = ()=>{
    g = {
        v: 2
    };
    return 9;
};
g.v = gr();
console.log("module", g.v);
function a() {
    let t = {
        v: 1,
        s: "x"
    };
    const r = ()=>{
        t = {
            v: 2,
            s: "y"
        };
        return 9;
    };
    t.v = r();
    return t.v;
}
console.log("local", a());
function b() {
    let t = {
        v: "1"
    };
    const r = ()=>{
        t = {
            v: "2"
        };
        return "9";
    };
    t.v = r();
    t.v += r();
    return t.v;
}
console.log("string", b());
const xs = [
    {
        z: 1
    }
];
const xr = ()=>{
    xs[0] = {
        z: 2
    };
    return 9;
};
xs[0].z = xr();
console.log("element", xs[0].z);
function c(p, q) {
    let t = {
        gg: p
    };
    const r = ()=>{
        t = {
            gg: p
        };
        return q;
    };
    t.gg = r();
    return t.gg;
}
console.log("generic", c(1, 2), c("a", "b"), c([
    1
], [
    2
]).join());
let it = {
    i: 1
};
const ir = ()=>{
    it = {
        i: 2
    };
    return "o";
};
it.o = ir();
console.log("iface", JSON.stringify(it));
