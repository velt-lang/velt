const words = [
    "the",
    "fox",
    7,
    "the",
    7,
    true,
    null,
    "fox",
    1.5,
    "the",
    undefined
];
const n = {};
for (const w of words){
    n[w] = (n[w] ?? 0) + 1;
}
console.log(JSON.stringify(n));
let asked = 0;
class Key {
    name;
    constructor(name){
        this.name = name;
    }
    toString() {
        asked++;
        return this.name + asked;
    }
}
const key = new Key("k");
n[key] = (n[key] ?? 0) + 1;
n[key] = 2 * ((n[key] ?? 1) - 0.5);
console.log(asked, n.k1, n.k2, n.k3, n.k4);
const ks = [
    "a" + words.length,
    "b",
    "a" + words.length,
    3
];
const step = 2.5;
for(let i = 0; i < ks.length; i++){
    n[ks[i]] = (n[ks[i]] ?? step) * step - 1;
}
const held = {
    k: "in" + 1,
    r: {}
};
held.r[held.k] = (held.r[held.k] ?? 10) / 4;
held.r[held.k] = (held.r[held.k] ?? 10) / 4;
console.log(n.a11, n.b, n[3], held.r.in1, held.k);
const text = "text" + words.length;
const again = text;
const counts = {};
const f = (k)=>{
    counts[k] = (counts[k] ?? 0) + 1;
    return counts[k];
};
console.log(f(again), f(text), f(again), text, Object.keys(counts).join());
delete counts[again];
console.log(f(again), again, text.length);
const other = {
    x: 5
};
const x = "x";
const y = "y";
other[y] = (other[x] ?? 0) + 1;
n[x] = (other[x] ?? 0) + 1;
const next = ()=>++asked;
other[x] = (other[x] ?? 0) + next();
console.log(other.x, other.y, n.x, asked);
const s = Symbol("s");
class Named {
    [Symbol.toPrimitive]() {
        return s;
    }
}
const named = new Named();
n[s] = (n[s] ?? 0) + 1;
n[named] = (n[named] ?? 0) + 1;
n[named] = 4;
const label = "label" + words.length;
const texts = {};
texts[label] = label;
texts[named] = label;
texts[7] = text;
console.log(n[s], Object.getOwnPropertySymbols(n).length, texts.label11, texts[s], texts["7"], label);
