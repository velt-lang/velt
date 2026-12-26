// The methods every object has, called on an `any` (#6581): `hasOwnProperty`,
// `propertyIsEnumerable`, `toString` and `valueOf`.
const z = { b: 1, n: { q: 2 } };
console.log(z.hasOwnProperty("b"), z.hasOwnProperty("c"), z.propertyIsEnumerable("b"), z.n.hasOwnProperty("q"));
console.log(z.toString(), z.valueOf() === z, z.b.toString(), z.b.valueOf() + 1);
class A {
    x = 1;
    toString() {
        return "A!";
    }
}
class Money {
    cents;
    constructor(cents) {
        this.cents = cents;
    }
    valueOf() {
        return this.cents;
    }
}
const a = new A();
const m = new Money(5);
const list = [1, 2];
const text = "s";
const map = new Map([[1, 2]]);
const date = new Date(5);
console.log(a.toString(), m.toString(), list.toString(), text.toString(), map.toString());
console.log(a.hasOwnProperty("x"), a.hasOwnProperty("toString"), list.hasOwnProperty("length"), list.hasOwnProperty(5), text.hasOwnProperty("length"));
console.log(list.propertyIsEnumerable("length"), list.propertyIsEnumerable(1));
console.log(m.valueOf(), list.valueOf() === list, text.valueOf(), date.valueOf(), map.valueOf() === map);
// An object with its own.
const own = {
    hasOwnProperty: (k) => "mine " + k,
    toString: () => "own",
    valueOf: () => 7,
};
console.log(own.hasOwnProperty("a"), own.toString(), own.valueOf());
// The object and the key are evaluated once, and the key not at all where there is no object.
let n = 0;
const next = () => ({ k: ++n });
const key = () => {
    n++;
    return "b";
};
console.log(next().hasOwnProperty("k"), next().valueOf().k, z.hasOwnProperty(key()), n);
const none = null;
try {
    none.hasOwnProperty(key());
}
catch (e) {
    console.log(e.message, n);
}
try {
    none.valueOf();
}
catch (e) {
    console.log(e.message);
}
function copy(src) {
    const out = {};
    for (const k in src) {
        if (src.hasOwnProperty(k)) {
            out[k] = src[k];
        }
    }
    return out;
}
console.log(copy(JSON.parse('{"a":1,"b":[2]}')));
// A proxy gives itself, a record its own `toString`, and one without a prototype has none.
const target = { a: 1 };
const proxy = new Proxy(target, {});
console.log(proxy.valueOf() === proxy, proxy.valueOf() === target);
const named = { toString: () => "mine" };
const held = named;
console.log(held.toString());
const bare = Object.create(null);
bare.a = 1;
try {
    console.log(bare.toString());
}
catch (e) {
    console.log(e.message);
}
export {};
