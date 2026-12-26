class Foo {
    a = 1;
}
function show(x) {
    if (x === null || x === undefined) {
        return "none";
    }
    return typeof x;
}
class Lazy {
    foo = null;
}
console.log(show(new Lazy().foo), show(null), show(new Foo()));
function again(x, other, n) {
    if (x === null && n > 0) {
        return "again " + again(other, x, n - 1);
    }
    return typeof x;
}
console.log(again(null, new Foo(), 2));
function noObj(x) {
    if (typeof x !== "object") {
        return "no " + typeof x;
    }
    return "object";
}
function orOne(x, on) {
    if (typeof x === "string" || on) {
        return "or";
    }
    return "else";
}
function vars(x, y) {
    if (typeof x === "string" || typeof y === "string") {
        return "or";
    }
    return "else";
}
function notNull(x) {
    if (x !== null) {
        return "some";
    }
    return "null";
}
function orObj(x) {
    if (typeof x === "string" || typeof x !== "function") {
        return "a";
    }
    return "fn";
}
console.log(noObj(()=>1), noObj([
    1
]), noObj(1), orOne({
    a: 1
}, true), orOne("s", false));
console.log(vars({
    a: 1
}, "s"), vars("s", [
    1
]), notNull({
    a: 1
}), notNull(null));
console.log(orObj({
    a: 1
}), orObj(()=>1));
