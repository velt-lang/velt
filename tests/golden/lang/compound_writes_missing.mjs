// check: no leaks
// `++`, `--` and `op=` on a module variable narrowed to a number or a string, and `+=` of a string to a
// variable or field that may be `null` or `undefined`, whose text it then has, as in JavaScript.
let g = null;
let s = null;
function bump() {
    g = null;
}
function f() {
    g = 1;
    g++;
    g += 2;
    g *= 3;
    const a = g++ + --g;
    s = "a";
    s += "b";
    s += 1;
    let out = `${a} ${g} ${s} `;
    for (let i = 0; i < 2; i++) {
        g += i;
        s += i;
    }
    if (g !== null && s !== null) {
        g -= 1;
        s += s.length;
        out += ` ${g} ${s}`;
    }
    bump();
    return out + ` ${g}`;
}
function n(x, y) {
    x += "z";
    y += "w";
    let t = x === "nullz" ? null : "t";
    t += "k";
    const o = { v: null };
    o.v += "m";
    o.w += "n";
    return `${x} ${y} ${t} ${o.v} ${o.w}`;
}
console.log(f());
console.log(n(null, undefined), n("a", "b"));
const box = { s: null, n: {} };
let i = 0;
function k() {
    i++;
    return "k" + i;
}
class T {
    log = null;
    static all = null;
    add(x) {
        this.log += x;
        T.all += x;
        return this;
    }
}
function both(s, r = null) {
    s += "!";
    r += k();
    r += `${s}`;
    return s + "" + r;
}
box.s += k();
box.n.t += k();
box.s += "e";
const append = () => {
    box.s += "clo";
};
append();
let cap = null;
const add = (x) => {
    cap += x;
};
add("1");
add("2");
console.log(box, both(), both("x", "y"), new T().add("q").add("r").log, T.all, cap);
async function a() {
    let s = null;
    s += await Promise.resolve("w");
    return s + "";
}
a().then((v) => console.log(v));
// With a call on the right, after one that cleared the variable.
function clearsS(x) {
    s = null;
    return x;
}
function appended() {
    s = "0";
    clearsS("p");
    s += clearsS("y");
    let c = null;
    const clear = (x) => {
        c = null;
        return x;
    };
    c += "0";
    clear("p");
    c += clear("y");
    return `${s} ${c}`;
}
console.log(appended());
