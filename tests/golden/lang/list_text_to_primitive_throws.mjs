class Thr {
    n;
    constructor(n = 0){
        this.n = n;
    }
    [Symbol.toPrimitive](h) {
        if (this.n < 0) {
            return "ok" + this.n;
        }
        throw new RangeError("thrown " + h + this.n);
    }
}
function t(w, f) {
    try {
        console.log(w, f());
    } catch (e) {
        console.log(w, e.name, e.message);
    }
}
const xs = [
    new Thr(-1),
    new Thr(2)
];
const tp = [
    new Thr(3),
    1
];
const nn = [
    null,
    new Thr(-2),
    new Thr(4)
];
const ne = [
    [
        new Thr(-1)
    ],
    [
        new Thr(5)
    ]
];
const un = [
    "s",
    new Thr(6)
];
const u1 = un[1];
const ok = [
    new Thr(-1),
    new Thr(-2)
];
const ol = xs;
const on = null;
t("join", ()=>xs.join("-"));
t("tmpl", ()=>`${xs}`);
t("string", ()=>String(xs));
t("plus", ()=>"" + xs);
t("tuple", ()=>`${tp}`);
t("null", ()=>nn.join());
t("nested", ()=>ne.join(";"));
t("union list", ()=>un.join());
t("union", ()=>`${u1}`);
t("union +", ()=>"" + u1);
t("toString", ()=>xs.toString());
t("ok", ()=>ok.join("|") + `${ok}`);
t("opt", ()=>`${ol}` + `${on}`);
t("opt null", ()=>`${on}`);
t("ro", ()=>xs.join());
function direct() {
    try {
        return xs.join();
    } catch (e) {
        return "caught " + e.message;
    }
}
console.log(direct());
async function as() {
    await Promise.resolve();
    return `${xs}`;
}
try {
    await as();
} catch (e) {
    console.log("async", e.message);
}
const log = [];
function sep() {
    log.push("sep");
    return "+";
}
class L {
    [Symbol.toPrimitive](h) {
        log.push(h);
        return "l";
    }
}
const ls = [
    new L(),
    new L()
];
console.log(ls.join(sep()), log.join());
class G {
    v;
    constructor(v){
        this.v = v;
    }
    [Symbol.toPrimitive](h) {
        return `G${this.v}`;
    }
}
const gs = [
    new G(1),
    new G(2)
];
console.log(gs.join(), `${gs}`);
class H2 extends G {
}
console.log([
    new H2("h")
].join());
function* gen() {
    yield `${ok}`;
    yield ok.join();
}
for (const s of gen()){
    console.log(s);
}
const w = {
    l: ok
};
console.log(w.l.join(), `${w.l}`, w.l.map((q)=>`${q}`).join());
const f2 = ok;
let acc = "";
for(let i = 0; i < 3; i++){
    acc += f2;
}
console.log(acc);
