var Lv = /*#__PURE__*/ function(Lv) {
    Lv[Lv["Lo"] = 1] = "Lo";
    Lv[Lv["Hi"] = 2] = "Hi";
    return Lv;
}(Lv || {});
var K = /*#__PURE__*/ function(K) {
    K["A"] = "a";
    K["B"] = "b";
    return K;
}(K || {});
const f = (n, v)=>{
    console.log(n === v, v === n, n === 1, n < v, v == n, v !== n);
    switch(v){
        case 1:
            console.log("Lo");
            break;
        case 2:
            console.log("Hi");
    }
    switch(n){
        case 1:
            console.log("one");
    }
};
f(1, 1);
f(2, 3);
f(2, 2);
const g = (k, s)=>{
    console.log(k === s, s === k, k != s);
    switch(s){
        case "a":
            console.log("A");
            break;
        case "b":
            console.log("B");
            break;
        default:
            console.log("d");
    }
};
g("a", "a");
g("b", "a");
g("a", "q");
const n = 1;
const twice = (x)=>x * 2;
const l = 2;
const ns = [
    1,
    5
];
console.log(n, twice(2), 2 + 1, l * 2, l > 1, l, ns.join(), 1 | 2, `${l}`);
const ks = [
    "a",
    "b"
];
const ls = [
    1
];
console.log(ks.includes("b"), ks.indexOf("b"), ls.includes(2), ls.includes(1));
const e = [
    2
][0];
console.log(e === n, e === 2);
