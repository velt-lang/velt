const o = {
    a: "one",
    b: "two"
};
const n = {
    a: 1,
    b: 2
};
const p = {
    x: {
        q: "s"
    },
    y: {
        q: "t"
    }
};
const upper = (s)=>o[s]?.toUpperCase();
const orElse = (s)=>o[s]?.toUpperCase() ?? "d";
const fixed = (s)=>n[s]?.toFixed(1);
const rest = (s)=>p[s]?.q.toUpperCase();
console.log(upper("a"), upper("zz"), orElse("b"), orElse("zz"), fixed("a"), fixed("zz"), rest("x"), rest("zz"));
function typed(s) {
    const v = o[s];
    if (typeof v !== "string") {
        return "none";
    }
    return v;
}
function returned(s) {
    const v = o[s];
    return v;
}
const show = (x)=>`<${x}>`;
function passed(s) {
    const v = o[s];
    return show(v);
}
function chosen(s) {
    const v = o[s];
    return v === undefined ? v : v + "!";
}
function defaulted(s) {
    let v = o[s];
    if (!v) {
        v = "z";
    }
    return v;
}
for (const s of [
    "a",
    "zz"
]){
    console.log(typed(s), returned(s), passed(s), chosen(s), defaulted(s));
}
function direct(s) {
    switch(o[s]){
        case "one":
            return 1;
        default:
            return 3;
    }
}
function held(s) {
    const v = o[s];
    switch(v){
        case "one":
            return 1;
        default:
            return 3;
    }
}
console.log(direct("a"), direct("zz"), held("a"), held("zz"));
const names = [
    "a",
    "zz",
    "b"
];
const known = names.map((x)=>o[x]).filter((x)=>x !== undefined);
console.log(known, names.map((x)=>n[x]).filter((x)=>x != null).map((x)=>x + 1));
function joined(s) {
    const k = s;
    return "D" + o[k] + " for " + k;
}
console.log(joined("a"), joined("zz"), "D" + o["zz"]);
const plus = (s)=>n[s] + 1;
function twice(s) {
    const v = n[s];
    return v * 2;
}
console.log(plus("a"), plus("zz"), twice("b"), twice("zz"), -n["zz"]);
function either(s, t) {
    const v = n[s] ?? n[t];
    return v + 1;
}
console.log(either("a", "b"), either("z", "b"), either("z", "y"));
