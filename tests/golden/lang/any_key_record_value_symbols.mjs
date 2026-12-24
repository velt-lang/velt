let n = 0;
const sy = Symbol("sy");
const ps = {};
const sk = sy;
const sv = ps[sk] = 12;
ps["str"] = 1;
const strk = "str";
ps[strk] += 2;
ps[sk] += 1;
console.log(sv, ps[sk], ps[strk], Object.keys(ps).join(), sk in ps);
delete ps[strk];
delete ps[sk];
console.log(ps[strk], ps[sk]);
class K {
    toString() {
        n++;
        return "k" + n;
    }
}
const k = new K();
const r = {
    a: 1
};
const y = r[k] = 5;
console.log(y, n, r);
function v(x) {
    return x;
}
console.log(r[k] = v(22), n);
let z = 0;
z = r[k] = 7;
console.log(z, n);
function f() {
    return r[k] = 3;
}
console.log(f(), n);
console.log(r[k] += 1, n);
if (r[k] = 0) {
    console.log("no");
} else {
    console.log("zero", n);
}
console.log(r[k] ??= 4, n);
console.log(r[k] ||= 8, r[k] &&= 9, n);
const s = {};
const t = s[k] = "x" + n;
console.log(t, s[k] += "!", s);
const o = {};
const p = o[k] = {
    v: [
        1
    ]
};
p.v.push(2);
console.log(o, p, n);
const an = {};
const q = an[k] = [
    n
];
q.push("w");
console.log(an, n);
const u = {};
const w = u[k] = null;
console.log(w, u);
const arrow = (x)=>r[x] = 6;
console.log(arrow("arrow"), arrow(3), r.arrow, r["3"]);
async function g() {
    const h = r[k] = await Promise.resolve(41);
    return h + 1;
}
console.log(await g(), n);
const chain = {};
const one = 1;
const two = "two";
const c = chain[one] = chain[two] = v(9);
console.log(c, chain);
let j = "j1";
const mv = chain[j] = (j = "j2", 5);
console.log(mv, chain, j);
let rr = chain;
const other = {};
const mr = rr[j] = (rr = other, 6);
console.log(mr, chain.j2, Object.keys(other).length);
for(let i = 0; i < 3; i++){
    const d = i % 2 === 0 ? i : "s";
    chain[d] = (chain[d] ?? 0) + 1;
}
console.log(chain);
