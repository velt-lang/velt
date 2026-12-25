class D {
    v = undefined;
    get() {
        return this.v;
    }
}
const a = new D();
console.log(a.get());
a.v = "q";
console.log(a.get());
a.v = [
    "z",
    undefined
];
console.log(a.get());
const b = new D();
b.v = null;
console.log(b.get());
b.v = 0;
console.log(b.get());
b.v = [
    null,
    2
];
console.log(b.get());
class P {
    v = undefined;
    get() {
        return this.v;
    }
}
class K {
    n;
    constructor(n){
        this.n = n;
    }
}
const c = new P();
console.log(c.get());
const k = new K(2);
c.v = k;
console.log(c.get() === k, c.get());
c.v = Promise.resolve(k);
console.log(await c.get() === k);
const d = new P();
console.log(d.get());
d.v = Promise.resolve();
console.log(await d.get() === undefined);
const e = new P();
e.v = null;
console.log(e.get());
e.v = {
    x: 1
};
console.log(e.get());
const f = new P();
console.log(f.get());
f.v = false;
console.log(f.get());
