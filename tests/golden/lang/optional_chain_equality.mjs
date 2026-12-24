var Level = /*#__PURE__*/ function(Level) {
    Level[Level["Low"] = 0] = "Low";
    Level[Level["High"] = 1] = "High";
    return Level;
}(Level || {});
class Dog {
    sound;
    constructor(sound){
        this.sound = sound;
    }
}
class Cat {
    lives;
    constructor(lives){
        this.lives = lives;
    }
}
class Owner {
    pet;
    level;
    constructor(pet, level = 0){
        this.pet = pet;
        this.level = level;
    }
}
function op(p) {
    if (p?.t === "op") {
        return p.v.toUpperCase();
    }
    if (p) {
        return p.t === "num" ? p.v.toFixed(1) : p.v;
    }
    return "nothing";
}
function notOp(p) {
    if (p?.t !== "op") {
        return p === null ? "null" : `${p.t}:${p.v}`;
    }
    return p.v.toUpperCase();
}
function either(p) {
    if (p?.t === "op" || p?.t === "name") {
        return p.v.toUpperCase();
    }
    return p?.t ?? "none";
}
function both(a, b) {
    return a?.t === "name" && b?.t === "op" && b.v === "=" ? a.v + b.v : "-";
}
function present(n) {
    if (n?.size !== undefined) {
        return n.size === null ? `${n.name} null` : n.name + n.size.toFixed(0);
    }
    return n === null ? "no node" : n.name + " without";
}
function loose(n) {
    if (n?.size != null) {
        return n.name + n.size.toFixed(1);
    }
    return n ? n.name : "none";
}
function isNull(n) {
    if (n?.next === null) {
        return n.name + " is last";
    }
    return n === undefined ? "none" : n.next.name;
}
function deep(n) {
    if (n?.next?.next?.name === "c") {
        return n.name + n.next.name + n.next.next.name;
    }
    return "short";
}
function same(n, name, maybe) {
    const out = [];
    if (name === n?.name) {
        out.push("name" + n.name.length);
    }
    if (n?.name === maybe) {
        out.push(n === null ? "both missing" : "maybe" + n.name);
    }
    if (n?.tag === 5) {
        out.push(n.tag.toFixed(2));
    }
    if (n?.name.length === 1) {
        out.push(n.name);
    }
    return out;
}
function chosen(p) {
    switch(p?.t){
        case "op":
        case "name":
            return p.v.toUpperCase();
        case "num":
            return p.v.toFixed(2);
        default:
            return p === undefined ? "none" : "other";
    }
}
function named(n) {
    switch(n?.name){
        case "a":
            return n.name.length;
        case undefined:
            return n === undefined ? -1 : -2;
        default:
            return 0;
    }
}
function pet(o) {
    if (o?.pet instanceof Dog) {
        return o.pet.sound + o.level;
    }
    if (o?.level === 1) {
        return "high" + (o.pet === null ? "" : o.pet.lives);
    }
    return o?.pet ? "cat" + o.pet.lives : "no pet";
}
function first(list) {
    const out = [];
    let p = list[0];
    let i = 0;
    while(p?.t === "op"){
        out.push(p.v);
        p = list[++i];
    }
    out.push(p === undefined ? "end" : p.t);
    return out;
}
const tokens = [
    {
        t: "op",
        v: "+a"
    },
    {
        t: "name",
        v: "x"
    },
    {
        t: "num",
        v: 2
    },
    undefined
];
for (const p of tokens){
    console.log(op(p), notOp(p ?? null), either(p), chosen(p));
}
console.log(both({
    t: "name",
    v: "y"
}, {
    t: "op",
    v: "="
}), both(undefined, {
    t: "op",
    v: "="
}));
console.log(first(tokens), first([]), first([
    {
        t: "op",
        v: "-"
    }
]));
const c = {
    name: "c",
    next: null,
    tag: 5,
    size: 3
};
const b = {
    name: "b",
    next: c,
    tag: "t",
    size: null
};
const a = {
    name: "a",
    next: b,
    tag: "s"
};
for (const n of [
    a,
    b,
    c,
    null
]){
    console.log(present(n), "|", loose(n ?? undefined), "|", isNull(n ?? undefined), "|", deep(n));
    console.log(same(n, "c", undefined), same(n, "zz", "b"), named(n ?? undefined));
}
const owners = [
    new Owner(new Dog("wuf")),
    new Owner(new Cat(9), 1),
    new Owner(null),
    null
];
console.log(owners.map(pet));
