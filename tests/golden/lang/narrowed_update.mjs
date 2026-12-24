// check: no leaks
// `x++`, `--x` and `x op= v` on a variable or field narrowed to a type the operator takes, whose
// declared type is a union or may be `null` or `undefined` (#5398).
function a() {
    let t = "a";
    t += 1;
    t += "b";
    return t;
}
function b() {
    let t = 1;
    t += 2;
    t *= 3;
    t -= 1;
    return t;
}
function c() {
    let t = 1;
    t++;
    ++t;
    const x = t++;
    const y = --t;
    return t + x * 10 + y * 100;
}
function d(x) {
    if (typeof x === "number") {
        x++;
        x += 2;
        return x;
    }
    x += "!";
    return x;
}
function f(x) {
    if (x == null) {
        return -1;
    }
    x++;
    x **= 2;
    return x;
}
function g(o) {
    if (o.n === undefined || o.m === null) {
        return -1;
    }
    o.n++;
    o.n += 2;
    o.m--;
    return o.n * 10 + o.m;
}
function h(x) {
    if (typeof x === "string") {
        x = x.length;
    }
    x <<= 2;
    x++;
    return x;
}
function i(x) {
    if (typeof x === "number") {
        x++;
        return x;
    }
    return -1;
}
console.log(a(), b(), c(), d(1), d("q"), f(null), f(3), g({ m: 1 }), g({ n: 1, m: 2 }), h("abc"), h(1), i(4));
