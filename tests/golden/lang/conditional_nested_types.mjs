class A {
    code = 1;
    name = "s";
    maybe = null;
}
class B {
    n = 2;
}
const a = new A();
function is(x, y) {
    return x === y;
}
function pick(k) {
    const mixed = is(k, 0) ? a.code : is(k, 1) ? a.name : 0;
    const text = mixed;
    console.log(text, typeof mixed);
    console.log(is(k, 0) ? a.code : is(k, 1) ? a.code + 1 : "?");
    console.log(is(k, 0) ? a.name : is(k, 1) ? a.code : "x");
    console.log(is(k, 0) ? a.name : is(k, 1) ? a.code : 0);
    console.log(is(k, 0) ? a.code : is(k, 1) ? 1 : a.name);
    console.log(is(k, 0) ? a.code : is(k, 1) ? true : a.maybe);
    console.log((is(k, 0) ? a.name : is(k, 1) ? 1 : 2) === 2);
    console.log(is(k, 2) ? a.code : is(k, 0) ? is(k, 1) ? "in" : 5 : is(k, 1) ? [
        1,
        2
    ].length : "last");
    console.log(is(k, 0) ? is(k, 1) ? a.name : a.code : a.name);
    console.log(is(k, 0) ? a.code : (is(k, 1) ? 2 : 3) / 2);
    console.log(String(is(k, 0) ? a : is(k, 1) ? null : "none").length);
}
for (const k of [
    0,
    1,
    2
]){
    pick(k);
}
function shown(e) {
    return String(e instanceof A ? e.code : e instanceof B ? e.n : "?");
}
function held(e) {
    return `${e instanceof A ? e.code : e instanceof B ? "b" : 0}`;
}
console.log(shown(a), shown(new B()), shown(1), held(a), held(new B()), held(1));
