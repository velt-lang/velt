// The Node twin of tests/golden/lang/defaults_infer_types.velt; its .out is what Node 22 prints.
"use strict";
class Base {
    base = 3;
    get doubled() {
        return this.base * 2;
    }
}
class Server extends Base {
    size;
    next;
    tag = "t";
    conf = { host: "h" };
    items = [];
    constructor(size = 4, next = size + 1) {
        super();
        this.size = size;
        this.next = next;
    }
    length(k, n = k.length, b = this.base) {
        return n + b;
    }
    add(x, xs = this.items, tag = this.tag, d = this.doubled) {
        xs.push(x);
        return tag + xs.length + d;
    }
    address(c = this.conf) {
        return c.host + (c.port ?? "");
    }
    static clamp(a, big = a > 1, c = a > 1 ? a : 0) {
        return String(big) + c;
    }
}
function all(k, n = k.length, s = k + n, xs = [n], not = !n) {
    return s + xs.join() + not;
}
function slice(xs, from = 0, to = xs.length) {
    return xs.slice(from, to).join();
}
function pair(a, p = { a, b: a + 1 }) {
    return p.a + p.b;
}
function format(n, { digits = 2, unit = "" } = {}) {
    return n.toFixed(digits) + unit;
}
function given({ a, b = 1 } = { a: 4 }) {
    return a + b;
}
function padded(t, { sep = t, pad: width = t.length } = {}) {
    return t + sep + width;
}
async function later({ ms = 0, nested: { deep = "d" } = {} } = {}) {
    return deep + ms;
}
const sum = (a, b = a * 2, c = a + b) => a + b + c;
const joined = ({ a = 1, b = "x" } = {}) => a + b;
async function main() {
    const s = new Server();
    console.log(s.size, s.next, new Server(1).next, new Server(1, 9).next);
    console.log(s.length("four"), s.length("x", 10), s.length("x", 10, 20));
    console.log(s.add("a"), s.add("b"), s.add("c", ["z"], "u", 1), s.address());
    console.log(Server.clamp(1), Server.clamp(2), Server.clamp(1, true, 5));
    console.log(all("ab"), all("ab", 5), all("ab", 5, "z", [1, 2], true));
    console.log(slice([1, 2, 3]), slice([1, 2, 3], 1), slice([1, 2, 3], 0, 1), pair(1));
    console.log(format(1.234), format(1.234, { digits: 1 }), format(1, { digits: 0, unit: "m" }));
    console.log(format(2, undefined), given(), given({ a: 1 }), given({ a: 1, b: 9 }));
    console.log(padded("ab"), padded("ab", { pad: 9 }), await later(), await later({ nested: {} }));
    console.log(sum(1), sum(1, 5), sum(1, 5, 6), joined(), joined({ a: 5 }));
    const pairs = [["a", 1], ["b", 2]];
    const upper = new Map(pairs.map(([k, v]) => [k.toUpperCase(), v]));
    console.log([...upper.keys()].join(), upper.get("B") + 1);
    const byName = Object.fromEntries(["a", "b"].map((k, i) => [k, i]));
    console.log(JSON.stringify(byName), byName["b"] + 1);
}
main();
