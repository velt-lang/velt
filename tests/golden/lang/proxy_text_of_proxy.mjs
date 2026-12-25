// The text of a proxy of a proxy typed as a base class is the last target's class's (`toString()`,
// `valueOf()`), and a `get` trap is asked for the method once (#6073). Same output as Node.
class A {
    k = 1;
}
class B extends A {
    n = 7;
    toString() {
        return "b" + this.n;
    }
}
class V extends A {
    valueOf() {
        return 5;
    }
}
class C extends A {
    m = 1;
}
const q = new Proxy(new B(), {});
const p = new Proxy(q, {});
const p3 = new Proxy(p, {});
console.log(`${p}`, "" + p, String(p), `${p3}`, "" + p3);
const v = new Proxy(new Proxy(new V(), {}), {});
console.log("" + v);
const c = new Proxy(new Proxy(new C(), {}), {});
console.log(`${c}`);
const log = [];
const g = new Proxy(new B(), {
    get(t, k) {
        if (k === "toString") {
            log.push("toString");
        }
        return t[k];
    },
});
console.log(`${g}`, log.length);
const g2 = new Proxy(g, {});
console.log(`${g2}`);
const plain = new B();
console.log(`${plain}`, "" + plain);
