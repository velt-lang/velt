class Counter {
    n = 0;
    put(v) {
        if (v < 0) {
            throw new RangeError("below 0");
        }
        this.n = v;
    }
}
class Node1 {
    name;
    next = null;
    constructor(name){
        this.name = name;
    }
}
const log = [];
function add(a, b, i) {
    a[i] = a[i] + b[i];
}
function join(a, b) {
    return a + b;
}
function turned(p) {
    return {
        x: p.y,
        y: p.x
    };
}
function named(n, k) {
    const made = new Node1(n.name + k);
    made.next = n;
    return made;
}
function pick(a) {
    return a === null ? "none" : a;
}
function maybe(a) {
    return a === undefined ? undefined : a + 1;
}
function each(xs, f) {
    return xs.map((x)=>f(x));
}
function none() {
    log.push("none");
}
function halved(n) {
    if (n % 2 !== 0) {
        throw new TypeError(`${n} is odd`);
    }
    return n / 2;
}
function doubled(n) {
    return n * 2;
}
function fixed(n) {
    return n;
}
function out(f) {
    return f;
}
function tried(f) {
    try {
        return f();
    } catch (e) {
        return `${e}`;
    }
}
const counter = new Counter();
counter.put(3);
console.log(tried(()=>{
    counter.put(-1);
    return "put";
}));
const a = [
    1,
    2,
    3
];
const addAny = add;
const adds = addAny;
for(let i = 0; i < 3; i++){
    adds(a, a, i);
}
console.log(a);
const joinAny = join;
console.log(joinAny("a", `b${a.length}`));
const turnedAny = turned;
const turn = turnedAny;
const p = {
    x: 1,
    y: 2
};
console.log(turn(turn(turn(p))), p);
const namedAny = named;
const first = new Node1("a");
const second = namedAny(first, "b");
console.log(second.name, second.next === first, first.next);
const pickAny = pick;
const picks = pickAny;
console.log(picks(1), picks("x"), picks(null));
const maybeAny = maybe;
const may = maybeAny;
console.log(may(), may(1), may(undefined));
const eachAny = each;
let calls = 0;
console.log(eachAny([
    1,
    2
], (x)=>{
    calls++;
    return x * 10;
}), calls);
const noneAny = none;
noneAny();
console.log(log);
let total = 0;
const sums = (n)=>{
    total += n;
    return total;
};
const all = [
    doubled,
    halved,
    fixed,
    sums,
    sums
];
for (const f of all){
    const g = f;
    console.log(tried(()=>`${g(3)} ${g(4)}`));
}
console.log(total);
const one = (n)=>`one ${n}`;
console.log(one(1, 2));
const two = (n, m)=>`two ${n} ${m}`;
console.log(two(1));
const loose = (n)=>n;
console.log(loose(7));
console.log(out(doubled)(21), out(join)("c", "d"));
const box = {
    f: doubled
};
const again = box.f;
box.f = null;
console.log(again(5), box.f);
const back = again;
console.log(back(6), back === again);
class Red {
    r;
    constructor(r){
        this.r = r;
    }
}
class Blue {
    b;
    constructor(b){
        this.b = b;
    }
}
function applied(f, x) {
    const g = f;
    return g(g(x));
}
function listed(f, xs) {
    return f(xs);
}
console.log(applied((r)=>new Red(r.r + 1), new Red(1)).r);
console.log(applied((b)=>new Blue(b.b + "!"), new Blue("b")).b);
console.log(applied(turned, p), applied(doubled, 4), applied((s)=>s + s, "z"));
console.log(listed((xs)=>[
        ...xs,
        new Red(9)
    ], [
    new Red(8)
]).map((r)=>r.r), listed((xs)=>xs.slice(1), [
    new Blue("x"),
    new Blue("y")
]).map((b)=>b.b));
console.log(tried(()=>`${applied(halved, 6)}`));
