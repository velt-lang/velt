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
const zs = [
    "text",
    "text",
    "c",
    "num",
    true
];
const ws = [
    1,
    1,
    3,
    2
];
for (const z of zs){
    const s = z === "text" ? "t" : z === "c" ? "c" : typeof z === "boolean" ? "b" : "other";
    console.log(z, s, z === "text", z === "num");
    switch(z){
        case "text":
            console.log("case text");
            break;
        case "num":
            console.log("case num");
            break;
        default:
            console.log("case d");
    }
}
for (const w of ws){
    console.log(w, w === 1, w === 3, w === 2, w === 2);
    switch(w){
        case 1:
            console.log("one");
            break;
        case 2:
            console.log("hi");
            break;
        default:
            console.log("d");
    }
}
console.log(new Set(zs).size, new Set(ws).size, zs.indexOf("text"), zs.includes("text"), ws.lastIndexOf(1), new Map([
    [
        "text",
        1
    ],
    [
        "text",
        2
    ]
]).get("text"));
const both = (a, b)=>a === b;
const nums = (a, b)=>a === b;
const uniq = (xs)=>new Set(xs).size;
const at = (xs, x)=>xs.indexOf(x);
console.log(both("text", "text"), both("num", "text"), nums(1, 1), nums(3, 1), uniq([
    "text",
    "text",
    "z"
]), at([
    "q",
    "text"
], "text"), both(true, "true"));
const t = [
    1,
    "1",
    null
];
console.log(t.map((x)=>x === 1).join(), t.map((x)=>x === 1).join(), t.map((x)=>x === "1").join());
const q = [
    "num",
    5
];
console.log(q.map((x)=>x === "num").join(), q.map((x)=>x === 5).join());
