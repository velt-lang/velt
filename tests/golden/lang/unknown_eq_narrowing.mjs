const K = "k";
function f(u, s, n) {
    if (u === "q") {
        const a = u;
        const b = u;
        return a.toUpperCase() + b.length;
    }
    if (u === "x" || u === "y") {
        const c = u;
        return "xy" + c;
    }
    if (u === 1) {
        return "one" + (u + 1).toFixed(1);
    }
    if (u === true) {
        const b = u;
        return "t" + b;
    }
    if (K === u) {
        return "K" + u.length;
    }
    if (u === s) {
        return "s" + u.length;
    }
    if (n === u) {
        const m = u;
        return "n" + m * 2;
    }
    if (!(u !== "neg")) {
        return u.slice(1);
    }
    return "-";
}
console.log(f("q", "", 9), f("x", "", 9), f("y", "", 9), f(1, "", 9), f(true, "", 9), f("k", "", 9), f("same", "same", 9), f(9, "", 9), f("neg", "", 9), f(null, "", 9), f({}, "", 9));
function g(u) {
    switch(u){
        case "a":
            {
                const x = u;
                return x + u.length;
            }
        case "b":
        case "c":
            {
                const y = u;
                return y.toUpperCase();
            }
        case 3:
            return (u * 2).toString();
        case true:
            {
                const b = u;
                return String(b);
            }
        case K:
            return u.repeat(2);
        case 4:
        case 5:
            {
                const m = u;
                return "m" + m;
            }
    }
    return "?";
}
console.log(g("a"), g("b"), g("c"), g(3), g(true), g("k"), g(4), g(5), g(6), g(undefined));
function h(u) {
    const t = u === "ab" ? u.length : 0;
    return u === "abc" && u.length > 2 ? 3 : t;
}
console.log(h("ab"), h("abc"), h(1));
function kind(u) {
    switch(typeof u){
        case "string":
            return "s" + u.length;
        case "number":
            return "n" + u.toFixed(0);
    }
    switch(u){
        case "go":
            console.log(u.length);
        case "on":
            return "fell";
        case null:
            return "null";
        default:
            return typeof u;
    }
}
console.log(kind("go"), kind(3), kind(null), kind(true));
function assign(u) {
    if (u === "a") {
        console.log(u.length);
        u = 5;
        console.log(typeof u);
    }
    while(u === 5){
        u = "x";
    }
    console.log(u);
}
assign("a");
assign("b");
function cl(u) {
    if (u === "z") {
        const v = u;
        return ()=>v + "!";
    }
    return ()=>"none";
}
console.log(cl("z")(), cl(1)());
function loose(u) {
    if (u == "5") {
        return "loose " + typeof u;
    }
    return "no";
}
console.log(loose(5), loose("5"), loose("6"));
async function as(u) {
    if (u === "w") {
        await null;
        return u + u.length;
    }
    return "?";
}
as("w").then((s)=>console.log(s));
const list = [
    "a",
    1,
    true,
    null
];
for (const u of list){
    if (u === true || u === 1) {
        console.log("v", u);
    } else if (u === "a") {
        console.log("A", u.toUpperCase());
    }
}
function ty(u) {
    switch(typeof u){
        case "string":
        case "number":
            {
                const v = u;
                return "sn" + v;
            }
        case "boolean":
            return u ? "T" : "F";
        case "object":
            return u === null ? "null" : "obj" + Object.keys(u).length;
        case "function":
            return "fn";
        case "undefined":
            return "undef";
        default:
            return "other";
    }
}
console.log(ty("a"), ty(4), ty(true), ty({
    a: 1
}), ty(null), ty(()=>1), ty(undefined), ty(Symbol("s")));
