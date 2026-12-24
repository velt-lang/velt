// Node twin of widen_fresh_detached.velt: prints its .out.

class C {
    name;
    constructor(name){
        this.name = name;
    }
    hi() {
        return "hi " + this.name;
    }
}
let made = 0;
function mk() {
    made++;
    return [
        new C("a"),
        new C("b")
    ];
}
function items() {
    made++;
    return [
        "p",
        "q"
    ];
}
function counts() {
    return {
        k: "v"
    };
}
function points() {
    return [
        {
            x: 1,
            y: 2
        }
    ];
}
function show(xs) {
    return xs.map((x)=>x.hi()).join(",");
}
class H {
    ps;
    qs;
    xs = mk();
    ys = items();
    rec = counts();
    xy = points();
    static zs = mk();
    static ws = items();
    constructor(ps = mk(), qs = items()){
        this.ps = ps;
        this.qs = qs;
    }
    method(a = items()) {
        a.push(null);
        return a.length;
    }
}
class G {
    v;
    qs;
    xs = items();
    constructor(v, qs = items()){
        this.v = v;
        this.qs = qs;
    }
}
const named = mk();
const list = items();
let again = items();
const nested = {
    a: mk(),
    b: items()
};
const pair = [
    items(),
    1
];
const rows = [
    mk(),
    mk()
];
const record = counts();
function dflt(a = mk(), b = items()) {
    b.push(1);
    return show(a) + b.join(";");
}
const arrow = (a = mk(), b = items())=>show(a) + b.join(";");
const viaFn = (()=>{
    const q = items();
    return q.length;
})();
const closure = ()=>items().map((x)=>x + "!");
async function later(a = mk()) {
    await null;
    return show(a);
}
function* gen(a = items()) {
    yield a.length;
}
function call(make) {
    return make()();
}
const names = [
    "x",
    "y"
];
const mapped = call(()=>()=>names.map((n)=>n));
const h = new H();
h.ys.push(3);
h.rec.none = null;
H.ws.push(null);
list.push(4);
again.push(null);
again = items();
console.log(show(h.xs), h.ys, h.rec, h.xy.length, show(H.zs), H.ws, show(h.ps), h.qs);
console.log(h.method(), h.method(), new H().ys);
const g = new G(1);
g.qs.push(7);
console.log(g.xs, g.qs, new G("s").xs);
console.log(show(named), list, again, show(nested.a), nested.b, pair, rows.map(show), record);
console.log(dflt(), dflt(), arrow(), viaFn, closure(), [
    ...gen()
]);
console.log(Array.isArray(mapped), made);
later().then((s)=>console.log(s));
