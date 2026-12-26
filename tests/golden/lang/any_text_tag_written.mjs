// Node twin of any_text_tag_written.velt: prints any_text_tag_written.out.
const r = {};
const z = r;
z[Symbol.toStringTag] = "Late";
console.log(String(z), `${z}`, z + "", [
    z
].join(), z.toString());
console.log(Object.prototype.toString.call(z), Object.prototype.toString.call(r));
delete z[Symbol.toStringTag];
console.log(String(z));
class C {
    get [Symbol.toStringTag]() {
        return "Cls";
    }
}
const c = new C();
console.log(String(c), `${c}`);
const u = r;
z[Symbol.toStringTag] = "Again";
console.log(String(u), `${r}`, String(r));
const m = new Map();
console.log(String(m));
const w = {};
w[Symbol.toStringTag] = "Own";
w.k = 1;
console.log(String(w), [
    1,
    w
].join("-"), String([
    w,
    z
]));
w[Symbol.toStringTag] = 5;
console.log(`${w}`, w + "!");
const zed = {
    a: 1
};
zed[Symbol.toStringTag] = "Zed";
const plain = {
    a: 1
};
console.log([
    zed
].join("|"), [
    zed,
    plain
].join(), String([
    zed
]), `${[
    [
        zed
    ]
]}`, String(zed), String(plain));
const named = {
    a: 1
};
const seen = named;
seen[Symbol.toStringTag] = "Named";
console.log(String(seen), String(named), `${named}`, [
    named
].join(), Object.prototype.toString.call(named));
class Cls2 {
    get [Symbol.toStringTag]() {
        return "Cls2";
    }
}
console.log([
    new Cls2()
].join(), String([
    new Cls2()
]));
