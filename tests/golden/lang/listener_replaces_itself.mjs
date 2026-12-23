// A stored function that replaces or drops itself through what it is called with: by a helper, by
// an array method, in an object that holds its holder, through a generic, an interface, a subclass,
// a map, a conversion's hook, while it waits or before it throws. Each call runs to its end with
// the function it started with. Where no function value may do so, the call keeps nothing (#5501).
function own(s) {
    return (s + " ").repeat(10);
}
function fill() {
    return "zz".repeat(20);
}
// through a helper that writes what it is given
class A1 {
    ls = [];
}
function clear(a) {
    a.ls = [];
}
function case1() {
    const o = own("helper");
    const a = new A1();
    a.ls.push((x) => {
        clear(x);
        const z = fill();
        return o + z.length;
    });
    console.log(a.ls[0](a), a.ls.length);
}
// by popping the element
class A2 {
    ls = [];
}
function case2() {
    const o = own("pop");
    const a = new A2();
    a.ls.push((x) => {
        x.ls.pop();
        const z = fill();
        return o + z.length;
    });
    console.log(a.ls[0](a), a.ls.length);
}
// by replacing the holder in an outer object
class In3 {
    cb = (o) => "none";
}
class Out3 {
    h = new In3();
}
function case3() {
    const o = own("outer");
    const a = new Out3();
    a.h.cb = (x) => {
        x.h = new In3();
        const z = fill();
        return o + z.length;
    };
    console.log(a.h.cb(a));
    console.log(a.h.cb(a));
}
// through a generic holder
class Box4 {
    v;
    constructor(v) {
        this.v = v;
    }
}
class In4 {
    cb = (b) => "none";
}
function replacer(s, make) {
    return (b) => {
        b.v = make();
        const z = fill();
        return s + z.length;
    };
}
function call4(h, b) {
    return h.cb(b);
}
function case4() {
    const b = new Box4(new In4());
    b.v.cb = replacer(own("generic"), () => new In4());
    console.log(b.v.cb(b));
    console.log(b.v.cb(b));
    b.v.cb = replacer(own("generic2"), () => new In4());
    console.log(call4(b.v, b));
}
// through a function value given beside it
class A5 {
    cb = (f) => "none";
}
function case5() {
    const o = own("given");
    const a = new A5();
    a.cb = (f) => {
        f();
        const z = fill();
        return o + z.length;
    };
    console.log(a.cb(() => {
        a.cb = (g) => "new";
    }));
    console.log(a.cb(() => { }));
}
class A6 {
    cb = (r) => "none";
    reset() {
        this.cb = (r) => "new";
    }
}
function case6() {
    const o = own("iface");
    const a = new A6();
    a.cb = (r) => {
        r.reset();
        const z = fill();
        return o + z.length;
    };
    console.log(a.cb(a));
    console.log(a.cb(a));
}
// through a subclass's field
class Base7 {
    name = "b";
}
class Sub7 extends Base7 {
    cb = (b) => "none";
}
function case7() {
    const o = own("sub");
    const a = new Sub7();
    a.cb = (b) => {
        if (b instanceof Sub7) {
            b.cb = (c) => "new";
        }
        const z = fill();
        return o + z.length;
    };
    console.log(a.cb(a));
    console.log(a.cb(a));
}
function case8() {
    const o = own("map");
    const m = new Map();
    m.set("a", {
        on: (n) => {
            n.delete("a");
            const z = fill();
            return o + z.length;
        },
    });
    console.log(m.get("a").on(m), m.size);
}
// through a conversion's hook
class A9 {
    cb = (a) => "none";
    toString() {
        this.cb = (a) => "new";
        return "text";
    }
}
function case9() {
    const o = own("hook");
    const a = new A9();
    a.cb = (x) => {
        const s = `${x}`;
        const z = fill();
        return o + s + z.length;
    };
    console.log(a.cb(a));
    console.log(a.cb(a));
}
// while it waits
class A10 {
    cb = async (a) => "none";
}
async function case10() {
    const o = own("async");
    const a = new A10();
    a.cb = async (x) => {
        await Promise.resolve(1);
        x.cb = async (y) => "new";
        await Promise.resolve(2);
        const z = fill();
        return o + z.length;
    };
    console.log(await a.cb(a));
    console.log(await a.cb(a));
}
// a listener that throws after it dropped itself
class A11 {
    ls = [];
}
function case11() {
    const o = own("throws");
    const a = new A11();
    a.ls.push((x) => {
        x.ls.length = 0;
        const z = fill();
        throw new Error(o + z.length);
    });
    try {
        a.ls[0](a);
    }
    catch (e) {
        console.log(e.message, a.ls.length);
    }
}
// through a tuple's element
class A12 {
    p = [(a) => "none", 0];
}
function case12() {
    const o = own("tuple");
    const a = new A12();
    a.p = [
        (x) => {
            x.p[0] = (y) => "new";
            const z = fill();
            return o + z.length;
        },
        1,
    ];
    console.log(a.p[0](a));
    console.log(a.p[0](a));
}
// in a generic holder, by a generic helper
class Box13 {
    v;
    constructor(v) {
        this.v = v;
    }
}
class In13 {
    cb = (b) => "none";
}
function set13(b, v) {
    b.v = v;
}
function case13() {
    const o = own("generic set");
    const b = new Box13(new In13());
    b.v.cb = (x) => {
        set13(x, new In13());
        const z = fill();
        return o + z.length;
    };
    console.log(b.v.cb(b));
    console.log(b.v.cb(b));
}
// by a swap with another object's
class A14 {
    cb = (a) => "none";
}
function case14() {
    const o = own("swap");
    const a = new A14();
    a.cb = (x) => {
        const u = new A14();
        [x.cb, u.cb] = [u.cb, x.cb];
        u.cb = (y) => "gone";
        const z = fill();
        return o + z.length;
    };
    console.log(a.cb(a));
    console.log(a.cb(a));
}
// one that only reads what it is called with
class A15 {
    ls = [];
}
function case15() {
    const a = new A15();
    const o = own("reads");
    a.ls.push((x) => x.ls.length + o.length);
    a.ls.push((x) => x.ls.length);
    let sum = 0;
    for (let i = 0; i < a.ls.length; i++) {
        sum += a.ls[i](a);
    }
    console.log(sum);
}
async function main() {
    case1();
    case2();
    case3();
    case4();
    case5();
    case6();
    case7();
    case8();
    case9();
    await case10();
    case11();
    case12();
    case13();
    case14();
    case15();
}
main();
