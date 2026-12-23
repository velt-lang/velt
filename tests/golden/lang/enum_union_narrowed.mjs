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
const useK = (k)=>"K" + k;
const useL = (l)=>"L" + l;
const strings = (x)=>{
    if (x === "text" || "num" === x) {
        return useK(x) + x.length;
    }
    return x + "?";
};
console.log(strings("text"), strings("num"), strings("z"));
const maybe = (x)=>x === "text" ? useK(x) : x ?? "none";
console.log(maybe(), maybe("text"), maybe("z"));
const cases = (x)=>{
    switch(x){
        case "text":
        case "num":
            return useK(x);
        default:
            return "d" + x;
    }
};
console.log(cases("num"), cases("q"));
const levels = (l)=>{
    switch(l){
        case 1:
            {
                const k = l;
                return useL(k);
            }
        case 2:
            return useL(l);
        default:
            return "n" + (l + 1);
    }
};
console.log(levels(1), levels(2), levels(9));
function isKind(x) {
    return x === "text" || x === "num";
}
const guarded = (x)=>isKind(x) ? useK(x) : "no " + x;
console.log(guarded("num"), guarded("z"));
const o = {
    k: "num"
};
if (o.k === "num") {
    console.log(useK(o.k));
}
let y = "text";
if (y === "text") {
    y = "other";
    console.log(y);
}
let v = "num";
v = "text";
if (v === "text") {
    console.log(useK(v));
}
const w = (t)=>t;
class Box {
    v;
    constructor(v){
        this.v = v;
    }
}
console.log(w("text"), w("q"), useK(new Box("num").v));
