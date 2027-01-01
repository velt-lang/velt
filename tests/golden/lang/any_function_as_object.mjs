function tag() {
    return 1;
}
const f = tag;
f.k = 1;
f.label = "a";
const i = f;
f.k = 7;
console.log(i.k, i.label);
i.k = 9;
i.label = "b";
console.log(f.k, f.label, f());
const h = (n)=>n * 2;
const a = h;
a.k = 3;
a.name2 = "z";
const t = a;
t.k++;
console.log(a.k, t.name2, a(4));
function use(o) {
    o.k += 10;
}
use(f);
use(a);
console.log(f.k, a.k);
const list = [
    f,
    {
        k: 1
    },
    a
];
for (const o of list)o.k = 0;
console.log(f.k, list[1].k, a.k);
const back = i;
console.log(back === f, typeof back, back());
class Holder {
    it = null;
}
const hd = new Holder();
const w = hd;
w.it = f;
hd.it.k = 77;
console.log(f.k);
const plain = {
    k: 5
};
const pi = plain;
pi.k = 6;
console.log(plain.k);
const n = null;
try {
    const x = n;
    console.log(x.k);
} catch (e) {
    console.log("null refused");
}
