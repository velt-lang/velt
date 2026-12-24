var Kind = /*#__PURE__*/ function(Kind) {
    Kind["Text"] = "text";
    Kind["Num"] = "num";
    return Kind;
}(Kind || {});
var Lv = /*#__PURE__*/ function(Lv) {
    Lv[Lv["Lo"] = 1] = "Lo";
    Lv[Lv["Hi"] = 2] = "Hi";
    return Lv;
}(Lv || {});
const sw = (s)=>{
    switch(s){
        case "text":
            return "T";
        case "num":
            return "N";
        default:
            return "?" + s;
    }
};
const nw = (n)=>{
    switch(n){
        case 1:
            return "L";
        case 2:
            return "H";
        default:
            return "?" + n;
    }
};
console.log(sw("text"), sw("num"), sw("zzz"), nw(1), nw(2), nw(7), nw(1.5), nw(NaN));
const get = ()=>"zzz";
const gn = ()=>9;
console.log(get() === "text", "num" !== get(), gn() === 2, 1 != gn());
const ks = [
    "text",
    "num"
];
console.log(ks.includes(get()), ks.includes("num"), ks.indexOf(get()));
const m = new Map([
    [
        "text",
        1
    ]
]);
const s = "text";
console.log(m.get(s), m.has("q"), new Set(ks).has(s));
const k = s;
const l = 1 + 1;
console.log(k, l, k === "text", l === 2);
const lv = 2;
console.log(lv > 1, lv + 1, lv * 2 - 1, 1 | 2, lv / 4, lv < 5, 3 > lv);
const f = async (x)=>{
    await null;
    return x === "text";
};
console.log(await f("text"), await f("num"));
class Tok {
    kind = "num";
    n;
    is(k) {
        return this.kind === k;
    }
    set(k) {
        this.kind = k;
        return this;
    }
}
const t = new Tok();
console.log(t.is("num"), t.set("text").is("text"), t.kind.length, t.n === 1);
t.n = 1;
console.log(t.n === 1, t.n + 2);
const g = function*() {
    yield "text";
    yield "num";
};
for (const x of g()){
    console.log(x === "text", x.toUpperCase(), typeof x);
}
const o = {
    text: 1
};
o["num"] = 2;
console.log(o["text"], o["num"], Object.keys(o).join());
const p = [
    "text",
    "a"
];
const [h, ...rest] = p;
console.log(h === "text", rest[0] === "text", p.sort().join(), [
    ...p,
    "num"
].join("|"));
const pick = (b)=>b ? "text" : "other";
console.log(pick(true) === "text", pick(false).length);
const nl = (b)=>b ? "num" : undefined;
console.log(nl(true) === "num", nl(false) === "num", nl(true) ?? "x");
