function label(x) {
    return "L" + String(x);
}
function two(a, s) {
    return String(a) + "/" + s;
}
function three(a, s, b) {
    return `${a}/${s}/${b}`;
}
function nested(x, y) {
    return three(x, label(y) + three(y, "in", x), y) + two(y, two(x, label(y)));
}
console.log(nested("p", "q"));
function mix(x, o) {
    return String(x) + o.a;
}
const source = {
    get a () {
        console.log(label("getter"));
        return 4;
    }
};
console.log(mix("outer", source));
function dflt(x, y = "none" + 1) {
    return String(x) + y;
}
console.log(dflt("v"), dflt("v", "w"));
const arrow = (x, y = label(x))=>String(x) + y;
console.log(arrow("ar"));
class List {
    items = [];
    add(x) {
        this.items.push(String(x));
        return this;
    }
    text(x) {
        return this.items.join() + String(x);
    }
    ended(x, end = "end" + 1) {
        return this.text(x) + end;
    }
    static of(x, y = "s" + 1) {
        return String(x) + y;
    }
}
const list = new List();
console.log(list.add(1).add(2).text(3), list.ended(4), List.of("st"));
function through(c, x) {
    return c.add(x).text(x);
}
console.log(through(list, "t"));
function pick(c, x, y) {
    const copy = x;
    const never = c ? x : y;
    return label(c ? x : y) + label(x) + label(y) + label(copy) + label(never);
}
console.log(pick(true, 1, 2), pick(false, 1, 2));
class Unexpected extends Error {
    constructor(x){
        super("unexpected " + JSON.stringify(x));
    }
}
function fail(x) {
    throw new Unexpected(x);
}
try {
    fail({
        kind: "tri"
    });
} catch (e) {
    console.log(e.message);
}
function thrower() {
    throw new Error("thrown");
}
function throwing(x) {
    try {
        return two(x, thrower());
    } catch (e) {
        return e.message + " " + String(x);
    }
}
console.log(throwing("kept" + 1));
async function slow(x, s) {
    const before = String(x);
    await null;
    return before + s + String(x);
}
async function pair(x, y) {
    const both = await Promise.all([
        slow(x, label(y)),
        slow(y, label(x))
    ]);
    const p = slow(x, "1");
    const q = slow(y, "2");
    return both.join() + await p + await q + await slow(x, await slow(y, "in"));
}
pair("x", "y").then((s)=>console.log(s));
Promise.resolve(3).then(label).then((v)=>console.log(v));
const tagged = label;
class First {
    tag = tagged("init");
    got;
    constructor(x, y = tagged("default")){
        this.got = String(x) + y;
    }
}
class Second extends First {
    more = tagged("more");
}
class Third extends First {
    own = tagged("own");
    constructor(x){
        super(x);
        this.own += String(x);
    }
}
function made(x) {
    const all = [
        new First(x),
        new Second(x),
        new Third(x)
    ];
    return all.map((f)=>f.tag + f.got).join() + new Second(x).more + new Third(x).own;
}
console.log(made("c"));
