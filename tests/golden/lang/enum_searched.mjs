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
var N = /*#__PURE__*/ function(N) {
    N[N["M"] = -1] = "M";
    N[N["Z"] = 0] = "Z";
    return N;
}(N || {});
const n = 77;
const two = 2;
const s = "none";
const ls = [
    1,
    2
];
const ks = [
    "text"
];
console.log(ls.includes(n), ls.indexOf(n), ls.lastIndexOf(two), new Set(ls).has(n), new Map([
    [
        2,
        "h"
    ]
]).get(two), new Map().get(n), new Map([
    [
        2,
        "h"
    ]
]).has(n), [
    1,
    77
].includes(n));
const m = -1;
console.log([
    -1
].includes(m), [
    0
].includes(m), m === -1, 0 === n);
console.log(ks.includes(s), ks.indexOf("text"), new Set(ks).has(s));
const t = "text";
const one = 1;
console.log(Object.is(t, "text"), Object.is("text", "text"), Object.is("num", t), Object.is(1, 1), Object.is(one, 2));
const q = (x)=>typeof x === "string" ? x.toUpperCase() : typeof x;
const r = (x)=>{
    switch(typeof x){
        case "number":
            return "n" + x;
        case "string":
            return "s" + x;
    }
    return "-";
};
console.log(typeof "text", typeof 1, typeof ks[0], typeof ls[0] === "number", q("text"), q(true), q(null), r(2), r("a"));
const either = (x)=>typeof x === "number" ? x.toFixed(1) : x.slice(1);
console.log(either(1), either("num"));
