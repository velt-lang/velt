// The Node twin of tests/golden/lang/any_call_defaults_shapes.velt; its .out is what Node 22 prints.
function boom() {
    throw new Error("boom");
}
class T1 {
    b(x = boom()) {
        return x;
    }
    async a(x = boom()) {
        return x + 1;
    }
}
class K {
    nul(x = 5) {
        return String(x);
    }
    ns(s = "d") {
        return `${s}`;
    }
}
class W {
    b(x = 2, f = () => 7) {
        return x + f();
    }
    async c(x = 2, f = () => x * 3) {
        return x + f();
    }
}
class A {
    v = 1;
    set1(x = 3) {
        this.v = x;
        return this;
    }
    named(s = "n") {
        return this;
    }
}
class T2 {
    async a2(x = 1) {
        if (x > 5) {
            throw new Error("big");
        }
        return x + 1;
    }
}
async function main() {
    const t = new T1();
    console.log(t.b(2), await t.a(3));
    try {
        t.b();
    } catch (e) {
        console.log("caught", e.message);
    }
    const w = new W();
    console.log(w.b(3, () => 1), w.b(3), w.b(), await w.c(), await w.c(1, () => 5));
    const k = new K();
    console.log(k.nul(), k.nul(undefined), k.nul(null), k.nul(2));
    console.log(k.ns(), k.ns(undefined), k.ns(null), k.ns("e"));
    const kt = new K();
    console.log(kt.nul(), kt.nul(undefined), kt.nul(null), kt.ns());
    const a = new A();
    console.log(a.set1().v, a.set1(9).v, a.set1().set1(8).v, a.named() === a);
    const at = new A();
    console.log(at.set1().v, at.set1(4).set1().v, at.named() === at);
    const t2 = new T2();
    console.log(await t2.a2(), await t2.a2(3));
    try {
        await t2.a2(9);
    } catch (e) {
        console.log("caught", e.message);
    }
}
main();
