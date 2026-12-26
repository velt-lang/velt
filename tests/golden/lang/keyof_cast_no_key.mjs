const o = {
    a: 1,
    b: 2
};
function get(s) {
    return o[s];
}
console.log(get("a"), get("b"), get("zz"), get(""));
const mixed = {
    n: 1,
    s: "two",
    l: [
        3
    ]
};
function kind(s) {
    const v = mixed[s];
    if (typeof v === "number") {
        return `number ${v + 1}`;
    }
    if (typeof v === "string") {
        return `string ${v.length}`;
    }
    if (Array.isArray(v)) {
        return `list ${v.length}`;
    }
    return `none ${v}`;
}
console.log(kind("n"), kind("s"), kind("l"), kind("zz"));
class Point {
    x = 1;
    y = 2;
}
const p = new Point();
const byName = (s)=>p[s] ?? -1;
console.log(byName("x"), byName("y"), byName("z"));
const sizes = {
    s: 1,
    m: 2
};
const size = (s)=>sizes[s];
console.log(size("s"), size("m"), size("l"));
const one = {
    only: "x"
};
const single = (s)=>one[s] ?? "none";
console.log(single("only"), single("other"));
const options = {
    host: "h"
};
const option = (s)=>options[s];
console.log(option("host"), option("port"), option("path"));
const nullable = {
    a: null,
    b: 3
};
for (const s of [
    "a",
    "b",
    "c"
]){
    const k = s;
    console.log(s, nullable[k] === null, nullable[k] === undefined, nullable[k] ?? 0);
}
function tests(s) {
    const out = [];
    if (o[s]) {
        out.push("if");
    }
    if (!o[s]) {
        out.push("not");
    }
    if (o[s] === undefined) {
        out.push("undefined");
    }
    if (o[s] != null) {
        out.push("present");
    }
    if (o[s] === 2) {
        out.push("two");
    }
    if (o[s] < 2) {
        out.push("less");
    }
    if (o[s] && s !== "") {
        out.push("and");
    }
    out.push(o[s] ? "yes" : "no", typeof o[s], String(o[s]), `${o[s]}`);
    out.push(String(o[s] || 7));
    return out.join(" ");
}
for (const s of [
    "a",
    "b",
    "zz"
]){
    console.log(tests(s));
}
console.log(o["zz"]);
const nested = {
    a: {
        n: 1,
        tag: "x"
    },
    b: {
        n: 2,
        tag: "y"
    }
};
const deep = (s)=>nested[s]?.n;
console.log(deep("a"), deep("zz"));
function tag(s) {
    const v = nested[s];
    if (!v) {
        return "unknown " + s;
    }
    v.n += 10;
    return v.tag + v.n;
}
console.log(tag("b"), tag("zz"), nested.b.n);
function push(s) {
    const out = [];
    const v = nested[s];
    if (v !== undefined && v.n > 0) {
        out.push(v.tag);
    }
    return out;
}
console.log(push("a"), push("zz"));
const handlers = {
    add: (a, b)=>a + b,
    sub: (a, b)=>a - b
};
function run(op) {
    const h = handlers[op];
    if (h === undefined) {
        throw new Error("unknown " + op);
    }
    return h(5, 3);
}
console.log(run("add"), run("sub"), handlers["mul"]?.(1, 1));
try {
    run("mul");
} catch (e) {
    console.log(e.message);
}
let calls = 0;
function key() {
    calls++;
    return "zz";
}
console.log(o[key()] ?? "none", calls);
const anyKey = (k)=>o[k];
const unknownKey = (k)=>o[k];
const maybeKey = (k)=>o[k];
const widerKey = (k)=>o[k];
console.log(anyKey("a"), anyKey(5), unknownKey("b"), unknownKey(null), maybeKey(undefined), widerKey("a"), widerKey("zz"));
function guarded(s) {
    return s in o ? o[s] : -1;
}
function isKey(s) {
    return s in o;
}
function byGuard(s) {
    if (isKey(s)) {
        return o[s];
    }
    return -1;
}
console.log(guarded("a"), guarded("zz"), byGuard("b"), byGuard("zz"));
let sum = 0;
for (const k of Object.keys(o)){
    sum += o[k];
}
for(const k in o){
    sum += o[k];
}
console.log(sum);
const found = [
    "a",
    "b"
].map((s)=>o[s]).map((n)=>n + 1);
const list = [
    o["a"],
    5
];
const sorted = [
    "b",
    "a"
].sort((x, y)=>o[x] - o[y]);
console.log(found, list, sorted, [
    "a",
    "zz"
].map((s)=>o[s] ?? s));
let made = 0;
function make() {
    made++;
    return o;
}
console.log(make()["b"], make()["z"] ?? "none", made);
const chained = {
    a: {
        b: {
            c: 1
        }
    }
};
const walk = (x, y, z)=>chained[x]?.[y]?.[z];
console.log(walk("a", "b", "c"), walk("x", "b", "c"), walk("a", "y", "c"), walk("a", "b", "z"));
class Counter {
    count = 4;
    get twice() {
        return this.count * 2;
    }
}
const counter = new Counter();
const read = (s)=>counter[s];
console.log(read("count"), read("twice"), read("thrice"));
function field(x, s) {
    return x[s];
}
console.log(field({
    a: 1,
    b: 3
}, "a"), field({
    a: 1
}, "zz"));
function shadowed(String1, k) {
    return o[k];
}
console.log(shadowed(()=>"b", "a"), shadowed(()=>"b", "zz"));
