// A method that throws, its own error or one of a trap it runs, called through a typed proxy whose
// handler has a `get` trap (#5474): called as one that throws nothing is, its error caught.
class Counter {
    n = 0;
    bump(by) {
        this.n = this.n + by;
        return this.n;
    }
    bad() {
        throw new RangeError("own");
    }
}
function logged(t) {
    return new Proxy(t, {
        get(o, key, r) {
            return Reflect.get(o, key, r);
        },
        set(o, key, v, r) {
            if (v === 7) {
                throw new Error("seven");
            }
            return Reflect.set(o, key, v, r);
        },
    });
}
const c = logged(new Counter());
console.log(c.bump(2));
try {
    c.bump(5);
}
catch (e) {
    console.log(e.message);
}
try {
    c.bad();
}
catch (e) {
    console.log(e.message);
}
class Sub extends Counter {
    bump(by) {
        if (by > 50) {
            throw new RangeError("much");
        }
        return super.bump(by) * 10;
    }
}
const s = logged(new Sub());
console.log(s.bump(1));
try {
    s.bump(60);
}
catch (e) {
    console.log(e.name, e.message);
}
const locked = new Proxy(new Counter(), {
    get(o, key, r) {
        return Reflect.get(o, key, r);
    },
    set() {
        return false;
    },
});
try {
    locked.bump(1);
}
catch (e) {
    console.log(e.name, e.message);
}
console.log(locked.n);
