function read(props) {
    return props.extra;
}
function wide(props) {
    return props.extra;
}
function nul(props) {
    return props.extra;
}
class C {
    extra = "cls";
    n = 1;
}
class D {
    extra;
    n = 1;
}
class E1 {
    extra = 6;
    m() {
        return 1;
    }
}
console.log(read({ extra: "same" }), read({}), read({ extra: "o" }));
console.log(read({ extra: "iface", n: 1 }), read(new C()), read(new D()), read(new C()));
console.log(read({ extra: "y" }), read({}), read({ extra: "x" }));
console.log(wide({ extra: "w" }), wide({ extra: 3 }), wide({}));
console.log(nul({ extra: "nn" }), nul({ extra: null }), nul({ extra: null }));
console.log(read({ kind: "a", a: 1, extra: "ua" }), read({ kind: "b", extra: "bb" }), read({ kind: "a", a: 1 }));
function either(props) {
    return props.extra;
}
console.log(read({
    extra: "m",
    area() {
        return 1;
    },
}), read({
    size: 1,
    extra: "n",
    area() {
        return 1;
    },
}), read({
    size: 1,
    area() {
        return 1;
    },
}));
console.log(either({
    extra: "m2",
    area() {
        return 1;
    },
}));
const loose = { extra: "any" };
console.log(read(loose), read({ size: 1 }));
function set(props, v) {
    props.extra = v;
}
const o = { extra: "a", n: 1 };
set(o, "b");
console.log(o.extra);
const s = { n: 1 };
set(s, "b");
console.log(s.extra);
class F {
    extra = "c";
}
const f = new F();
set(f, "q");
console.log(f.extra);
