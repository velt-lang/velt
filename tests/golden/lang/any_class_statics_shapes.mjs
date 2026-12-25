class A {
    static all = [];
    static n = 1;
    static other() {
        return B;
    }
    static self() {
        return A;
    }
}
class B {
    static other() {
        return A;
    }
    static make() {
        const c = C;
        return new c.Kind();
    }
}
class C {
    static Kind = A;
    static up() {
        const x = A;
        x.n = x.n + 1;
        return x.other();
    }
}
class Sub extends A {
    static own = 5;
}
const a = A;
const b = B;
const c = C;
const s = Sub;
console.log(a.other() === b, b.other() === a, a.self() === a, a.other().other() === A);
console.log(c.up() === B, a.n, A.n, b.make().constructor === A);
console.log(s.n, s.other() === b, Object.keys(s).join(), "n" in s, "x" in s, s.own);
a.all.push(1);
console.log(s.all.length, Object.keys(b).length, b.missing, b);
class Plain {
    x = 1;
}
class Under extends B {
    y = 2;
}
const kinds = [
    Plain,
    Under
];
for (const k of kinds){
    console.log(k, k === Under, new k().x, typeof k.make, Object.keys(k).length);
}
class Store {
    static items = new Map();
    static add(k, v) {
        this.items.set(k, v);
        return this.items.size;
    }
}
class Disk extends Store {
    static label = null;
    static scale = (n)=>n * 2;
    static each(f, ...more) {
        return f(more.length);
    }
    open() {}
}
const d = Disk;
console.log(d.add("a", 1), d.add("b", 2), Store.items.size, d.label, d.scale(4));
d.label = "disk";
d.scale = (n)=>n * 3;
console.log(Disk.label, Disk.scale(4), d.each((n)=>n + 1, 7, 8));
function call(x, m, ...args) {
    return x[m](...args);
}
console.log(call(Disk, "each", (n)=>n), call(Disk, "add", "c", 3), d.missing?.());
class Named {
    static label = "named";
    static hi(n) {
        return this.label + n;
    }
    static via() {
        return this.hi(2);
    }
    static who() {
        return "who";
    }
}
class Relabelled extends Named {
    static label = "relabelled";
}
class Overriding extends Named {
    static hi(n) {
        return "over" + n;
    }
}
const re = Relabelled;
const ov = Overriding;
const na = Named;
console.log(re.hi(1), re.via(), ov.via(), na.via(), re.label, ov.label, ov.who());
console.log(new Relabelled().constructor.hi(3), re.who === na.who);
