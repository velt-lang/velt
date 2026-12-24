// The Node twin of tests/golden/lang/defaults_infer_constants.velt; its .out is what Node 22 prints.
const LIMIT = 4;
const NAME = "x";
const ON = true;
const OPTIONS = { a: 1, b: "s" };
const TABLE = new Map();
var Level;
(function (Level) {
    Level[Level["Low"] = 0] = "Low";
    Level[Level["High"] = 1] = "High";
})(Level || (Level = {}));
class Limits {
    static max = 9;
}
function all(n = LIMIT, s = NAME, o = ON, p = OPTIONS, l = Level.High, m = Limits.max) {
    return [n, s, String(o), p.b, l, m].join();
}
function sum(n, k = n - LIMIT, z = LIMIT * 2, t = TABLE, i = Infinity) {
    return [k, z, t.size, i].join();
}
function pattern({ digits = LIMIT, tag = NAME } = {}) {
    return digits + tag;
}
function pair([a = 1, b = 2] = []) {
    return a + b;
}
function given([a = 1, b = 2] = [7]) {
    return a + b;
}
function chosen(a, b = a ? a + 1 : 2) {
    return b * 2;
}
const texts = ([s = "x", t = "y"] = []) => s + t;
class Page {
    size;
    constructor(size = LIMIT) {
        this.size = size;
    }
    show(n = LIMIT, s = NAME) {
        return n + s + this.size;
    }
}
const tools = {
    tag(x, s = "z") {
        return x + s;
    },
    flag(x, { up = false } = {}) {
        return x + String(up);
    },
    add: (a, b = a * 2, c = LIMIT) => a + b + c,
    none(a = 1, b = "q") {
        return b + a;
    },
};
const typed = {
    tag(x, s = "z") {
        return x + s;
    },
};
const narrow = {
    pick(k = "a") {
        return k;
    },
};
console.log(all(), all(5, "other", false, { a: 2, b: "t" }, Level.Low, 1));
console.log(sum(1), sum(1, 2, 3, new Map([["a", 1]]), 0));
console.log(pattern(), pattern({ digits: 1 }), new Page().show(), new Page(2).show(1, "w"));
console.log(pair(), pair([5]), pair([5, 6]), given(), given([1, 1]), texts(), texts(["q"]));
console.log(chosen(null), chosen(1), chosen(1, 7));
console.log(tools.tag(1), tools.tag(1, "q"), tools.flag(1), tools.flag(1, { up: true }));
console.log(tools.add(1), tools.add(1, 1), tools.add(1, 1, 1), tools.none(), tools.none(4, "e"));
console.log(typed.tag(1), typed.tag(1, "q"), narrow.pick("b"));
function bracketed(s = (NAME), n = ((LIMIT)), l = (Level.High), m = (Limits.max)) {
    return [s, n, l, m].join();
}
const bracketedArrow = (s = (NAME), n = (LIMIT)) => s + n;
console.log(bracketed(), bracketed("other", 5, Level.Low, 1), bracketedArrow(), bracketedArrow("p", 6));
