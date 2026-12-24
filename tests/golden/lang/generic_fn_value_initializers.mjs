const log = [];
function record(e, key) {
    log.push(key);
    return `${key}=${JSON.stringify(e)}`;
}
function prefixed(prefix) {
    const parts = [prefix];
    return (e, key) => `${parts.join()}:${key}=${JSON.stringify(e)}`;
}
class Holder {
    last;
    plain = record;
    made = prefixed("made");
    maybe = prefixed("maybe");
    static shared = prefixed("static");
    constructor(last) {
        this.last = last;
    }
    run(key, f = this.plain) {
        return f(this.last, key);
    }
}
class Below extends Holder {
    own = (a, e, key) => `${key}:${JSON.stringify([a, e])}`;
    made = prefixed("below");
}
class Plain {
    f = prefixed("plain");
}
function call(e, f = prefixed("default")) {
    return f(e, "call");
}
const arrow = (n, f = prefixed("arrow")) => f(n, "k");
const literal = {
    method(n, f = prefixed("literal")) {
        return f(n, "m");
    },
};
const h = new Holder([1, 2]);
console.log(h.plain([3], "a"), h.made([4], "b"), h.run("c"), h.run("d", h.made));
console.log(h.maybe !== null ? h.maybe([5], "e") : "none", Holder.shared(6, "f"));
const b = new Below([true]);
console.log(b.plain([false], "g"), b.made([], "h"), b.own("s", true, "i"), b.run("j"));
const { f } = new Plain();
console.log(f("x", "l"), call({ z: 1 }), call("y", record), arrow(7), literal.method(8));
const many = [1, 2, 3].map((n) => new Holder(n));
console.log(many.map((m) => m.made(m.last, "n")).join(" "));
console.log(log.join());
