// Node twin of any_object_wider_write_others.velt.
function clear(row) {
    row.name = null;
    return row.name === null;
}
const kept = {
    name: "a"
};
const other = {
    name: "c"
};
console.log(clear(other), kept.name);
class P {
    tag = "p";
    k = 1;
}
function untag(t) {
    t.tag = null;
    return t.tag === null;
}
const p = new P();
console.log(untag(new P()), p.tag, JSON.stringify(p));
class R {
    n = 1;
    text = "r";
    constructor(n){
        this.n = n;
    }
}
const list = [];
for(let i = 0; i < 3; i++){
    list.push(new R(i));
}
let texts = "";
for (const x of list){
    const o = x;
    texts += o.text;
    if (o.n > 1) {
        o.text = null;
    }
}
const last = new R(7);
console.log(texts, last.text, last);
class I {
    id = 1;
    label = "i";
    constructor(id){
        this.id = id;
    }
}
const items = [
    new I(1),
    new I(2)
];
let labels = "";
for (const i of items){
    labels += i.label;
}
for (const i of items){
    const o = i;
    if (o.id > 1) {
        o.label = null;
    }
}
console.log(labels, items.length);
class In {
    n = 1;
    k = 2;
}
class Out {
    a = new In();
    z = 1;
}
function write(s) {
    s.a = {
        n: 5
    };
    return s.a.n;
}
function given(x) {
    return write(x);
}
const out = new Out();
const z = out;
z.z = 4;
console.log(given(new Out()), out.a.n, out.z);
class K {
    a = "a";
    b = 1;
}
const keyed = new K();
const wideKeyed = keyed;
wideKeyed.a = null;
console.log(Object.keys(keyed).join(), wideKeyed.a);
