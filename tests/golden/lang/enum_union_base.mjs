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
const a1 = "text";
const a2 = "text";
const a3 = "zz";
const b1 = 1;
const b2 = 1;
const b3 = 7;
const as = [
    a1,
    a2,
    a3
];
const bs = [
    b1,
    b2,
    b3
];
const row = (n, xs)=>{
    console.log(n, xs.join(" "));
};
row("a==E", as.map((x)=>x === "text"));
row("E==a", as.map((x)=>"text" === x));
row("a!=E", as.map((x)=>x !== "text"));
row("a==lit", as.map((x)=>x === "text"));
row("a== loose", as.map((x)=>x == "text"));
row("b==E", bs.map((x)=>x === 1));
row("E==b", bs.map((x)=>1 === x));
row("b!=E", bs.map((x)=>x !== 1));
row("b==lit", bs.map((x)=>x === 1));
row("b loose", bs.map((x)=>x == 1));
row("aa", as.map((x)=>as.map((y)=>x === y).join(",")));
row("bb", bs.map((x)=>bs.map((y)=>x === y).join(",")));
const sw = (x)=>{
    switch(x){
        case "text":
            return "T";
        case "num":
            return "N";
        default:
            return "?";
    }
};
row("sw", [
    ...as,
    "num",
    "num"
].map(sw));
const swn = (x)=>{
    switch(x){
        case 1:
            return "L";
        case 2:
            return "H";
        default:
            return "?";
    }
};
row("swn", [
    ...bs,
    2,
    2
].map(swn));
row("inc", [
    as.includes("text"),
    as.includes("text"),
    as.indexOf("text"),
    as.indexOf("text"),
    as.lastIndexOf("text"),
    as.lastIndexOf("text"),
    [
        a1
    ].includes("text"),
    [
        a2
    ].includes("text"),
    [
        a2
    ].indexOf("text"),
    [
        a1
    ].indexOf("text")
]);
row("incn", [
    [
        b1
    ].includes(1),
    [
        b2
    ].includes(1),
    [
        b1
    ].indexOf(1),
    [
        b2
    ].indexOf(1),
    [
        b1
    ].indexOf(b2)
]);
const m = new Map();
m.set("text", 1);
m.set("text", 2);
m.set("q", 3);
row("map", [
    m.size,
    m.get("text"),
    m.get("text"),
    m.has("num")
]);
const st = new Set(as);
row("set", [
    st.size,
    st.has("text"),
    st.has("text")
]);
const sn = new Set(bs);
row("setn", [
    sn.size,
    sn.has(1),
    sn.has(1)
]);
const mn = new Map([
    [
        1,
        "x"
    ]
]);
row("mapn", [
    mn.get(1),
    mn.size
]);
mn.set(1, "y");
row("mapn", [
    mn.get(1),
    mn.size
]);
const c = [
    "text",
    "text",
    1,
    1,
    2
];
row("c", c.map((x)=>[
        x === "text",
        x === 1,
        x === 1,
        x === "text"
    ].join(",")));
const eq = (x, y)=>x === y;
row("gen", [
    eq("text", "text"),
    eq(1, 1),
    eq(a1, a2)
]);
const an = [
    a1,
    a2,
    "text",
    "text"
];
row("any", an.map((x)=>an.map((y)=>x === y).join(",")));
row("anyE", an.map((x)=>x === "text"));
row("any1", an.map((x)=>a1 === x));
const f = {
    k: "text",
    n: 1
};
row("field", [
    f.k === "text",
    f.n === 1,
    f.o === "text"
]);
f.o = "text";
row("field", [
    f.o === "text",
    f.o === f.k
]);
row("typeof", as.map((x)=>typeof x));
row("str", as.map((x)=>`${x}`));
const ms = [
    "text",
    1
];
row("m", ms.map((x)=>x === "text"));
const es = "text";
const e2 = "text";
row("e-u", [
    es === e2,
    e2 === es,
    e2 !== es
]);
let nl = "text";
row("null", [
    nl === "text"
]);
if (a1 === "text") {
    console.log("narrow", a1);
}
const s = "text";
row("s", [
    a2 === s,
    s === a2
]);
const bn = 1;
row("n", [
    b2 === bn,
    bn === b2
]);
