// A write by a key only known at run time into a parameter of a generic type that is a `Record`
// (#5654): the key's type is the record's `keyof`, a `string | number`, and names the property its
// text does. A number key too.
function put(raw, k, v) {
    raw[k] = v;
}
function get(raw, k) {
    return raw[k];
}
function has(raw, k) {
    return k in raw;
}
function case1() {
    const r = { a: "x".repeat(30) };
    put(r, "b", "y".repeat(30));
    put(r, "a", "z".repeat(30));
    console.log(JSON.stringify(r), get(r, "a"), get(r, "zz"), has(r, "b"));
}
function case2() {
    const r = {};
    const o = { n: 1 };
    put(r, "a", o);
    put(r, "b", { n: 2 });
    o.n = 5;
    console.log(JSON.stringify(r), get(r, "b").n);
}
function case3() {
    const r = { q: 1 };
    put(r, "a", [1, 2]);
    put(r, "u", undefined);
    put(r, "q", null);
    console.log(JSON.stringify(r), Object.keys(r).join(), get(r, "q"));
}
function case4() {
    const r = { 1: "one" };
    put(r, "2", "two");
    console.log(JSON.stringify(r), get(r, "1"), get(r, "2"));
}
function putn5(raw, k, v) {
    raw[k] = v;
}
function case5() {
    const r = { a: 1 };
    putn5(r, 7, 3);
    putn5(r, 7.5, 4);
    console.log(JSON.stringify(r), r["7"], r["7.5"]);
}
function case6() {
    const r = { a: true };
    put(r, "b", false);
    console.log(JSON.stringify(r), get(r, "a"));
}
function case7() {
    const o = { r: { a: 1 }, s: {} };
    put(o.r, "b", 2);
    put(o, "s", { z: 1 });
    console.log(JSON.stringify(o));
}
class Store8 {
    raw;
    constructor(raw) {
        this.raw = raw;
    }
    set(k, v) {
        this.raw[k] = v;
    }
    get(k) {
        return this.raw[k];
    }
    setAll(ks, v) {
        ks.forEach((k) => {
            this.raw[k] = v;
        });
    }
}
function case8() {
    const r = { a: 1 };
    const s = new Store8(r);
    s.set("b", 2);
    s.setAll(["c", "d"], 3);
    console.log(JSON.stringify(r), s.get("c"));
}
function putx9(raw, k, v) {
    raw[k] = v;
}
function case9() {
    const r = { a: 1 };
    putx9(r, "b", 2);
    console.log(JSON.stringify(r));
    const t = { a: 1, b: 2 };
    putx9(t, "b", 3);
    console.log(JSON.stringify(t));
}
function case10() {
    const t = { a: "x", b: null };
    put(t, "a", null);
    put(t, "b", "w".repeat(30));
    console.log(JSON.stringify(t));
    const r = { a: "x" };
    put(r, "a", null);
    put(r, "b", "w".repeat(30));
    console.log(JSON.stringify(r));
}
function case11() {
    const r = { a: 1 };
    put(r, "a", undefined);
    put(r, "b", 2);
    console.log(Object.keys(r).join(), r.a, r.b, get(r, "a"), get(r, "none"));
}
function case12() {
    const r = {};
    put(r, "__proto__x", "1");
    put(r, "", "e");
    put(r, "10", "ten");
    put(r, "2", "two");
    console.log(JSON.stringify(r), Object.keys(r).join("|"));
}
function inc13(raw, k, by) {
    raw[k] = (raw[k] + by);
}
function case13() {
    const r = { a: 1 };
    inc13(r, "a", 4);
    console.log(JSON.stringify(r));
    const t = { a: 1, b: 2 };
    inc13(t, "b", 4);
    console.log(JSON.stringify(t));
}
function copy14(from, to) {
    for (const k in from) {
        to[k] = from[k];
    }
}
function case14() {
    const a = { x: "1".repeat(20), y: "2".repeat(20) };
    const b = {};
    copy14(a, b);
    const c = { x: "", y: "" };
    copy14({ x: "3".repeat(20), y: "4".repeat(20) }, c);
    console.log(JSON.stringify(b), JSON.stringify(c));
}
class Holder15 {
    data;
    constructor(d) {
        this.data = d;
    }
}
function case15() {
    const r = new Holder15({ a: 1 });
    put(r.data, "b", 2);
    console.log(JSON.stringify(r.data), Object.keys(r.data).length);
}
case1();
case2();
case3();
case4();
case5();
case6();
case7();
case8();
case9();
case10();
case11();
case12();
case13();
case14();
case15();
