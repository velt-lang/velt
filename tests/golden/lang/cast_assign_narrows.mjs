class A {
    v = 1;
}
class B extends A {
    w = 2;
}
const any = (x) => x;
function collect(names) {
    let named = null;
    for (const n of names) {
        if (named === null) {
            named = Object.create(null);
        }
        (named[n] ?? (named[n] = [])).push(1);
    }
    return named === null ? 0 : Object.keys(named).length;
}
function a() {
    let n = null;
    n = Object.create(null);
    n["a"] = [1];
    return n["a"].length;
}
function b() {
    let x = null;
    x = any(new A());
    return x.v;
}
function c() {
    let x;
    x = any(new A());
    return x.v;
}
function e() {
    let x = null;
    x = any("s");
    return x.toUpperCase();
}
function f() {
    let x = null;
    if (x === null) {
        x = any(new B());
    }
    return x.v;
}
class H {
    p = null;
    q;
    go() {
        this.p = any(new A());
        this.q = any([1]);
        return this.p.v + this.q.length;
    }
}
function g() {
    let x = null;
    const s = () => {
        x = any(new A());
        return x.v;
    };
    return s();
}
function h() {
    let x;
    x = any(new A());
    return x.v;
}
function i() {
    let x = new A();
    x = any(null);
    return x === null ? "null" : "there";
}
function j(o) {
    if (!o.p) {
        o.p = Object.create(null);
    }
    o.p["z"] = [1, 2];
    return o.p["z"].length;
}
async function k() {
    let x = null;
    x = (await Promise.resolve(any(new A())));
    return x.v;
}
function l() {
    let x = null;
    x ??= any([1, 2]);
    return x.length;
}
console.log(collect(["a", "b", "a"]), a(), b(), c(), e(), f(), new H().go(), g(), h(), i(), j({ p: null }), l());
k().then((v) => console.log(v));
function union(k) {
    let u = null;
    u = any(k ? "s" : 2);
    const n = u;
    let three;
    three = any(k ? "t" : null);
    const m = three;
    let whole = 5;
    whole = "7";
    return `${n} ${m} ${typeof whole === "number" ? "number" : whole.length}`;
}
console.log(union(0), union(1));
// A method or a closure clears what the cast set: a read that takes a `null` gives it, as in
// JavaScript.
class Cleared {
    v = null;
    reset() {
        this.v = null;
    }
    go(x) {
        this.v = x;
        const before = this.v.length;
        this.reset();
        const copy = this.v;
        return `${before} ${this.v} ${String(this.v)} ${JSON.stringify({ v: this.v })} ${copy} ${typeof this.v}`;
    }
    // The same after a join.
    fill(x) {
        if (!this.v) {
            this.v = x;
        }
        const before = this.v.length;
        this.reset();
        return `${before} ${[this.v].length} ` + this.v + (this.v ?? " none");
    }
}
function same(v) {
    return v;
}
function closure(x) {
    let v;
    const clear = () => {
        v = undefined;
    };
    v = x;
    const before = v.length;
    clear();
    return `${before} ${v} ` + String(v) + ` ${same(v)} ` + (v === undefined);
}
async function later(x) {
    let c = null;
    const clear = async () => {
        await null;
        c = null;
    };
    const p = clear();
    c = x;
    await p;
    return "c is " + c;
}
function byCase(x) {
    let v = null;
    v = x;
    switch (v) {
        case null:
            return "null";
        case "a":
            return "is a";
        default:
            return `other ${v.length}`;
    }
}
console.log(new Cleared().go("abc"), new Cleared().fill("abcd"));
console.log(closure("abc"), byCase("a"), byCase("bcd"));
later("abc").then((s) => console.log(s));
// A loop that assigns such a field keeps it so.
class Looped {
    v = null;
    reset() {
        this.v = null;
    }
    run(x) {
        let out = "";
        this.v = x;
        for (let i = 0; i < 3; i++) {
            out += `${this.v.length} `;
            if (i === 1) {
                this.reset();
            }
            out += String(this.v) + " ";
            this.v = x;
        }
        this.reset();
        return out + String(this.v) + JSON.stringify({ v: this.v });
    }
}
console.log(new Looped().run("abc"));
