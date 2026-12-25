const slots = [null, null];
function slot(i) {
    return (slots[i] ??= { kn: i });
}
console.log(slot(1) === slot(1));
slot(1).kn = 7;
console.log(slot(1).kn);
let a = null;
let b = null;
const n = (a ??= b ??= 3);
console.log(n, a, b);
function lit(s) {
    let x = s;
    x ||= "c";
    switch (x) {
        case "a":
            return "A";
        case "b":
            return "B";
        case "c":
            return "C";
        default:
            return "?";
    }
}
console.log(lit(""), lit("a"), lit("b"));
function shape(x) {
    x ??= { kind: "c", r: 2 };
    return x.kind === "c" ? x.r : x.w;
}
console.log(shape(null), shape({ kind: "s", w: 9 }));
function loop() {
    let cur;
    const out = [];
    for (let i = 0; i < 4; i++) {
        cur ??= "v" + i;
        out.push(cur);
        if (i === 1) {
            cur = undefined;
        }
    }
    return out.join();
}
console.log(loop());
function thrower() {
    throw new Error("bad");
}
function tries() {
    let s = null;
    try {
        s ??= thrower();
    }
    catch {
        console.log("caught", s);
    }
    s ??= "end";
    return s;
}
console.log(tries());
class N {
    next = null;
    v;
    constructor(v) {
        this.v = v;
    }
}
function chain(x) {
    x.next ??= new N(5);
    x.next.next ??= new N(6);
    x.next.next.v ||= 9;
    x.next.next.v &&= x.next.next.v + 1;
    return x.next.next.v;
}
const root = new N(1);
console.log(chain(root), chain(root));
function narrowed(x) {
    if (x !== null) {
        x &&= x + "!";
        return x.toUpperCase();
    }
    x ||= "none";
    return x;
}
console.log(narrowed("a"), narrowed(null), narrowed(""));
let q = ["p"];
const old = q;
q &&= [...q, "r"];
console.log(q.length, old.length, old === q);
const objs = [{}, { name: "x", tags: ["t"] }];
for (const o of objs) {
    o.name ??= "anon";
    o.tags ??= [];
    o.tags.push(o.name);
    console.log(o.name, o.tags.join("+"));
}
const t = [null, ""];
t[0] ??= 4;
t[1] ||= "w";
console.log(t[0], t[1]);
let flag = false;
flag ||= true;
flag &&= !flag;
console.log(flag);
let nan = NaN;
nan ||= 1;
nan ??= 2;
console.log(nan);
const m = new Map();
function add(k, v) {
    let l = m.get(k);
    l ??= [];
    l.push(v);
    m.set(k, l);
}
add("a", 1);
add("a", 2);
console.log(m.get("a").length);
let und = undefined;
und ??= null;
console.log(und);
und ??= "s";
console.log(und.length);
let arr = [1, 2, 3];
function swap() {
    arr = [9, 9, 9];
    return 50;
}
const first = arr;
arr[0] &&= swap();
console.log(first[0], arr[0]);
let idx = 0;
const nums = [0, 0, 0];
function bump() {
    idx = 2;
    return 8;
}
nums[idx] ||= bump();
console.log(nums.join(), idx);
let fnv = null;
fnv ??= () => 3;
console.log(fnv());
fnv &&= null;
console.log(fnv === null);
function voidy(p) {
    p.x &&= null;
}
const px = { x: 3 };
voidy(px);
console.log(px.x);
const nested = { a: { b: null } };
(nested.a.b ??= []).push({ kn: 1 });
nested.a.b?.push({ kn: 2 });
console.log(nested.a.b.length);
nested.a.b &&= null;
console.log(nested.a.b);
const dt = null;
let d2 = dt;
d2 &&= null;
console.log(d2);
let mp = new Map();
mp &&= null;
console.log(mp);
let tp = [1, 2];
tp &&= null;
console.log(tp);
