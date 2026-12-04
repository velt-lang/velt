// The Node twin of tests/golden/lang/any_call_defaults_more.velt (with its module
// _any_call_defaults_more/lib.velt written here); its .out is what Node 22 prints.
function dflt(x = 3) {
    return x + "y";
}
const libVal = dflt;

function two(s, tag = "t") {
    return s.length + tag;
}
function id(x, tag = "t") {
    return `${x}${tag}`;
}
function restd(a = "A", ...more) {
    return a + more.join("");
}
const ia = two;
const ib = id;
const ic = restd;
console.log(ia(["a"], "x"), two(["b"]), ia(["c"]), ib(1), ib(2, "u"), ic(), ic("b", "c"));

function add(a, b = 1) {
    return a + b;
}
const t2 = add;
const u2 = add;
const a2 = add;
console.log(t2 === u2, t2 === a2, u2 === a2, t2(1), t2(1, 5));
const set = new Set();
set.add(add);
set.add(t2);
set.add(u2);
set.add(a2);
const fs = [u2, t2];
console.log(set.size, fs.indexOf(t2), fs.indexOf(a2));

const v = dflt;
const a = dflt;
console.log(v(), libVal(), libVal(4), a === dflt, a === libVal, libVal === dflt, v === a);

class C {
    static s(x = 6) {
        return x + 100;
    }
}
const sm = C.s;
const st = C.s;
console.log(sm(), sm(1), st(), st(2), sm === st);

async function af(x = 5) {
    return x * 2;
}
async function main() {
    const aa = af;
    const at = af;
    console.log(await aa(1), await aa(), await at(), aa === at);
}
main();

function dfltAt(name, x = 5) {
    console.log(name, x);
}
const dm = dfltAt;
dm("a", 1);
dm("b");

const sa = C.s;
const sTyped = C.s;
function callSF(f) {
    return f();
}
function sameS(f) {
    return f === sa;
}
const sset = new Set();
sset.add(C.s);
sset.add(sTyped);
sset.add(sa);
console.log(sTyped === sa, callSF(C.s), sameS(C.s), sameS(sTyped), sset.size, [C.s].indexOf(sTyped));
const nsAny = dflt;
const nsTyped = dflt;
const reTyped = dflt;
console.log(nsAny(), nsTyped(), reTyped(1), nsTyped === nsAny, reTyped === nsAny);
