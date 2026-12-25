// check: no leaks
// A parameter whose type includes `null` takes a default that the function applies itself: one that
// uses an earlier parameter, `this` or a closure, or that follows such a one. A passed `null` stays,
// a passed `undefined` takes the default. A constructor applies it after the field initializers
// (#6634).
const log = [];
function t(tag) {
    log.push(tag);
    return log.length;
}
function after(a, b = a + t("b"), c = t("c")) {
    return `${b} ${c}`;
}
function earlier(a, b = a) {
    return `${b}`;
}
function texts(a, b = a + "!", c = [a]) {
    return [b, b?.length, c === null ? "none" : c.join()].join(" ");
}
function either(a, b = a > 1 ? "big" : null) {
    return typeof b + b;
}
const arrow = (a, b = a * 2) => b;
console.log(after(1), after(1, 2), after(1, 2, null), after(1, 2, 3), log.join());
console.log(earlier(1), earlier(null), earlier(1, null), earlier(1, 2), earlier(1, undefined));
console.log(texts("a"), texts("a", null), texts("a", null, null), texts("a", "b", ["c", "d"]));
console.log(either(1), either(2), either(2, null), either(2, 5), arrow(2), arrow(2, null));
let n = 0;
const next = () => ++n;
class A {
    tag;
    name;
    id = next();
    constructor(tag = next(), name = "n" + next()) {
        this.tag = tag;
        this.name = name;
    }
}
for (const a of [new A(), new A(null), new A(7, null), new A(undefined, "x")]) {
    console.log(a.id, a.tag, a.name);
}
class Cell {
    id = next();
    v;
    constructor(a, b = pick(a)) {
        this.v = b;
    }
}
function pick(x) {
    next();
    return x;
}
const cells = [new Cell(1), new Cell(1, null)];
console.log(cells.map((c) => [c.id, c.v].join(":")).join(" "), n);
class Base {
    size = 2;
    scaled(by = this.size) {
        return by;
    }
}
console.log(new Base().scaled(), new Base().scaled(null), new Base().scaled(5));
// A method that overrides another applies its own default, whatever type it is called through.
class Low extends Base {
    scaled(by = this.size + 1) {
        return by;
    }
}
const low = new Low();
console.log(low.scaled(), low.scaled(null));
class Calls {
    run(cb = () => 1) {
        return cb ? cb() : 0;
    }
}
class More extends Calls {
    run(cb = () => 2) {
        return cb ? cb() + 10 : -1;
    }
}
const calls = new More();
console.log(calls.run(), calls.run(null), new Calls().run());
