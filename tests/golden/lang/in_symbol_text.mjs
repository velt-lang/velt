// Node twin of in_symbol_text.velt.
class Items {
    x = 1;
    *[Symbol.iterator]() {
        yield this.x;
    }
}
const iter = "[Symbol.iterator]";
const items = new Items();
const w = items;
const xs = [
    1
];
const map = new Map([
    [
        "x",
        1
    ]
]);
const date = new Date(0);
const p = Promise.resolve(1);
console.log("[Symbol.iterator]" in w, "[Symbol.iterator]" in xs, "[Symbol.iterator]" in map);
console.log("[Symbol.toPrimitive]" in date, "[Symbol.toStringTag]" in p);
console.log(iter in w, iter in xs, iter in map, "x" in w, "nope" in w);
console.log(Symbol.iterator in w, Symbol.iterator in xs, Symbol.toPrimitive in date);
console.log("[Symbol.iterator]" in items, iter in items, Symbol.iterator in items, "x" in items);
for (const k of [
    iter,
    "x",
    "0"
]){
    console.log(k in w, k in xs);
}
function has(t, k) {
    return k in t;
}
console.log(has(items, iter), has(items, "x"), has([
    1
], iter), has([
    1
], "length"));
const rec = {};
rec[iter] = 1;
const held = rec;
console.log(iter in rec, "[Symbol.iterator]" in held, iter in held, Symbol.iterator in held);
let order = "";
function key() {
    order += "k";
    return iter;
}
function target() {
    order += "o";
    return xs;
}
console.log(key() in target(), order);
const seen = [];
let at = "a";
const box = {
    a: 1,
    b: 2
};
function keyOf(s) {
    seen.push("key " + s);
    return s;
}
function objOf(next) {
    seen.push("object");
    at = next;
    return box;
}
console.log(keyOf("a") in objOf("a"), keyOf("[Symbol.iterator]") in objOf("a"), seen.join());
console.log(at in objOf("zz"), at, at in box);
const names = [
    "a",
    "zz",
    "[Symbol.iterator]",
    "b"
];
let found = 0;
for(let i = 0; i < 8; i++){
    if (names[i % 4] in box) {
        found++;
    }
}
class Named {
    reads = 0;
    held = [
        1,
        2
    ];
    get name() {
        this.reads++;
        return "length";
    }
}
const named = new Named();
console.log(found, named.name in named.held, named.reads);
function inMade(mk) {
    let k = "a";
    const made = ()=>{
        k = "b";
        return mk();
    };
    return k in made();
}
function inCalled(get, k) {
    const fixed = k;
    return k in get() && fixed in get();
}
const spot = {
    key: "a"
};
const moved = ()=>{
    spot.key = "b";
    return box;
};
let part = "a";
console.log(inMade(()=>({
        a: 1
    })), inMade(()=>({
        b: 1
    })), inCalled(()=>box, "b"));
console.log(spot.key in moved(), spot.key, part in (part = "zz", box), part);
function captured(third) {
    let k = "a";
    const set = ()=>{
        k = "b";
    };
    const made = ()=>{
        if (third) {
            set();
        } else {
            k = "zz";
        }
        return {
            a: 1
        };
    };
    const test = ()=>k in made();
    const nested = ()=>(()=>k in made())();
    return test() && !nested();
}
console.log(captured(true), captured(false));
const parsed = JSON.parse('{"[Symbol.iterator]": 1, "b": 2}');
console.log("[Symbol.iterator]" in parsed, iter in parsed, Symbol.iterator in parsed);
