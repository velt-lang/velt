// check: no leaks
// `hasOwnProperty`, `propertyIsEnumerable` and `toString` called on an `any` (#6581): a member of the
// object's own, or its class's, comes first, however it got there, and `toString` has a
// `[Symbol.toStringTag]`.
const name = ["property", "Is", "Enumerable"].join("");
const written = {};
written[name] = (k) => "own " + k;
const held = written;
console.log(held.propertyIsEnumerable("b"), held.hasOwnProperty("b"));
const entries = new Map([["hasOwnProperty", (k) => "own " + k]]);
const made = Object.fromEntries(entries);
console.log(made.hasOwnProperty("b"));
const parsed = JSON.parse('{"hasOwnProperty":1}');
try {
    console.log(parsed.hasOwnProperty("x"));
}
catch (e) {
    console.log(e instanceof TypeError);
}
class Own {
    hasOwnProperty(k) {
        return "class " + k;
    }
}
const own = new Own();
console.log(own.hasOwnProperty("q"));
const o = { a: 1 };
console.log(o.hasOwnProperty("a"), o.hasOwnProperty(), o.hasOwnProperty("a", 2));
class Tagged {
    get [Symbol.toStringTag]() {
        return "Tag";
    }
}
class More extends Tagged {
    x = 1;
}
const tagged = new Tagged();
const more = new More();
console.log(String(tagged), tagged.toString(), more.toString(), o.toString());
// A proxy: its target's own, the `getOwnPropertyDescriptor` trap, or the target's keys.
const target = { a: 1, hasOwnProperty: (k) => "target " + k };
const read = new Proxy(target, {
    get(t, k, r) {
        console.log("get", String(k));
        return Reflect.get(t, k, r);
    },
});
console.log(read.hasOwnProperty("a"));
const asked = new Proxy({ a: 1 }, {
    getOwnPropertyDescriptor(t, k) {
        console.log("descriptor", String(k));
        return Reflect.getOwnPropertyDescriptor(t, k);
    },
});
console.log(asked.hasOwnProperty("a"), asked.hasOwnProperty("b"));
const plain = new Proxy({ a: 1 }, {});
console.log(plain.hasOwnProperty("a"), plain.propertyIsEnumerable("a"), plain.toString());
// A key that is an object, as the string it converts to.
class Name {
    name;
    constructor(name) {
        this.name = name;
    }
    toString() {
        return this.name;
    }
}
const listed = { b: 1, "1,2": 2, "[object Object]": 3 };
console.log(listed.hasOwnProperty(new Name("b")), listed.hasOwnProperty(new Name("c")));
console.log(listed.hasOwnProperty([1, 2]), listed.hasOwnProperty({}));
console.log(listed.propertyIsEnumerable(new Name("b")), listed.propertyIsEnumerable(["c"]));
export {};
