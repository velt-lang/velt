class Base {
    static made = 0;
    static list = [];
    static cache = null;
    static inc() {
        this.made++;
        return this.made;
    }
    static both() {
        return this.inc() + 1;
    }
    static add(s) {
        this.list.push(s);
        return this.list.length;
    }
    static count(k) {
        const m = this.cache ?? new Map();
        this.cache = m;
        const n = (m.get(k) ?? 0) + 1;
        m.set(k, n);
        return n;
    }
}
class Sub extends Base {
    static own = 1;
}
class Plain extends Base {
}
class Cached extends Sub {
    static cache = null;
}
const reg = [
    Base,
    Sub
];
console.log(reg.length, Base.inc());
const o = new Plain();
console.log(o.constructor === Plain);
const b = Base;
const s = Sub;
console.log(b.inc(), b.both(), s.add("x"), b.add("y"));
for (const c of [
    b,
    s
]){
    console.log(typeof c.inc, "inc" in c, "made" in c);
}
const all = {
    Base,
    Sub,
    Cached
};
console.log(all.Base.count("a"), all.Base.count("a"), all.Cached.count("a"), Object.keys(all).join());
