class K {
    n = 4;
    name = "k";
    status(c) {
        return c;
    }
}
class Sub extends K {
    extra = 1;
}
let made = 0;
function next() {
    made++;
    return made === 1 ? new Sub() : {
        n: 9,
        name: "f" + made,
        status: (x)=>x
    };
}
const l = {
    n: 1,
    status: (x)=>x
};
const p = l;
console.log(p.n);
const c = new K();
console.log(delete c.name, c.name, c.n, c.status(3));
const k = new K();
const kp = k;
console.log(delete kp.name, k.name, kp.name);
kp.name = "again";
console.log(k.name);
const s = new Sub();
delete s.name;
console.log(s.name, s.extra);
const t = {
    n: 2,
    name: "t",
    status (x) {
        return x + this.n;
    }
};
delete t.name;
console.log("name" in t, t.name, t.status(1));
console.log(delete next().name, made, delete next().name, made);
for (const x of [
    new K(),
    {
        n: 3,
        name: "o",
        status: (y)=>y
    },
    new Sub()
]){
    delete x.name;
    console.log(x.name, x.n);
}
