class Dog {
    sound;
    constructor(sound){
        this.sound = sound;
    }
    bark(times = 1) {
        return this.sound.repeat(times);
    }
}
class Puppy extends Dog {
    age = 1;
}
function nameOf(x) {
    return typeof x === "number" ? x + 1 : x?.name;
}
function sizeOf(x) {
    if (typeof x === "string") {
        return x.length;
    }
    return x?.size ?? -1;
}
function barked(x) {
    if (typeof x === "number") {
        return "number";
    }
    return x?.bark(2) ?? "nobody";
}
function either(x) {
    if (x instanceof Dog) {
        return x.bark();
    }
    return x?.name.toUpperCase() ?? "none";
}
function listed(x) {
    if (!Array.isArray(x)) {
        return x?.name.toUpperCase();
    }
    return x[0];
}
function called(x) {
    if (typeof x === "function") {
        return x();
    }
    return x?.name ?? "not there";
}
function pup(x) {
    return typeof x === "string" ? x : x instanceof Puppy ? "puppy " + x.age : x?.bark() ?? "null";
}
function three(x) {
    if (typeof x === "string") {
        return x;
    }
    if (typeof x === "number") {
        return x.toFixed(1);
    }
    return x?.name ?? "undefined";
}
function field(r) {
    return typeof r.inner.a === "number" ? "number" : r.inner.a?.name ?? "nothing";
}
function nextOf(n) {
    const next = n?.next;
    return typeof next === "string" ? next : next?.name ?? "last";
}
function token(t) {
    if (t?.kind === "end") {
        return "end";
    }
    return t?.kind === "num" ? "num " + t.value : t?.text ?? "no token";
}
let current = null;
function set(v) {
    current = v;
    return shown();
}
function shown() {
    return typeof current === "string" ? current : current?.name ?? "unset";
}
const n = {
    name: "n",
    size: 3,
    next: {
        name: "m",
        next: "s"
    }
};
console.log(nameOf(1), nameOf(n), nameOf(undefined), sizeOf("four"), sizeOf(n), sizeOf(null));
console.log(barked(new Dog("wuf")), barked(1), barked(null));
console.log(either(new Dog("wuf")), either(n), either(undefined));
console.log(listed([
    "a",
    "b"
]), listed(n), listed(undefined));
console.log(called(()=>"called"), called(n), called(undefined));
console.log(pup("text"), pup(new Dog("wuf")), pup(new Puppy("yip")), pup(null));
console.log(three("s"), three(1), three(n), three(undefined));
console.log([
    1,
    n,
    null,
    undefined
].map((a)=>field({
        inner: {
            a
        }
    })));
console.log(nextOf(n), nextOf({
    name: "",
    next: "t"
}), nextOf({
    name: ""
}), nextOf(undefined));
const tokens = [
    {
        kind: "num",
        value: 1
    },
    {
        kind: "word",
        text: "w"
    },
    {
        kind: "end"
    }
];
console.log(tokens.map(token), token(undefined));
console.log(shown(), set("text"), set(n), set(null));
