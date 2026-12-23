const next = (n) => (n < 3 ? "s" + n : null);
class N {
    v = 1;
    next = null;
    constructor(v = 1, next = null) {
        this.v = v;
        this.next = next;
    }
}
const list = new N(1, new N(2, new N(3)));
function listDo(h) {
    let s = 0;
    let p = h;
    do {
        s += p.v;
        p = p.next;
    } while (p);
    return s;
}
function listWhile(h) {
    let s = h.v;
    let p = h;
    while ((p = p.next)) {
        s += p.v;
    }
    return s;
}
function slices(t) {
    if (t === null) {
        return -1;
    }
    let n = 0;
    while (t.length > 2) {
        t = t.slice(1);
        n++;
    }
    return n;
}
function appends(t) {
    if (!t) {
        return "none";
    }
    for (const x of [1, 2]) {
        t += x;
        t = t.trim();
    }
    return t.toUpperCase();
}
function unionFor(x) {
    if (typeof x === "number") {
        return "n";
    }
    for (let i = 0; i < 2; i++) {
        x = x + "!";
        if (x.length > 100) {
            x = "r";
        }
    }
    return x.toUpperCase();
}
function loses(t) {
    let n = 0;
    if (t == null) {
        return -1;
    }
    for (let i = 0; i < 3; i++) {
        if (t === null) {
            n += 100;
            continue;
        }
        n += t.length;
        if (i === 1) {
            t = null;
        }
    }
    return n;
}
function counts(n) {
    let s = 0;
    for (let i = 0; i < n; i++) {
        s += i;
    }
    return s;
}
function countsUnion() {
    let s = 0;
    for (let t = 1; t < 5; t++) {
        s += t;
    }
    return s;
}
function down() {
    let x = 3;
    let s = 0;
    while (x > 0) {
        s += x;
        x--;
    }
    return s;
}
function continues(h) {
    let s = 0;
    let p = h;
    outer: do {
        for (const q of [1, 2]) {
            s += p.v * q;
            if (q === 2) {
                p = p.next;
                continue outer;
            }
        }
    } while (p);
    return s;
}
function last(xs) {
    let last = xs[0];
    let s = 0;
    for (const x of xs) {
        s += last.v;
        if (x) {
            last = x;
        }
    }
    return s;
}
let log = [];
function breaks(t) {
    if (!t) {
        return "-";
    }
    while (true) {
        t = t + "x";
        if (t.length > 4) {
            break;
        }
    }
    return t.toUpperCase();
}
function breakNull(t) {
    if (!t) {
        return "-";
    }
    for (let i = 0; i < 9; i++) {
        t = t + "x";
        if (i === 2) {
            t = null;
            break;
        }
    }
    return t === null ? "null" : t;
}
function contNull(t) {
    if (!t) {
        return "-";
    }
    let out = "";
    for (let i = 0; i < 4; i++) {
        if (t === null) {
            out += "n";
            t = "again";
            continue;
        }
        out += t.length;
        if (i === 1) {
            t = null;
            continue;
        }
        t += "!";
    }
    return out + t;
}
function labels(t) {
    if (t === null) {
        return "-";
    }
    outer: for (let i = 0; i < 3; i++) {
        for (let j = 0; j < 3; j++) {
            if (j === 1) {
                t = t + i;
                continue outer;
            }
            if (i === 2) {
                t = "end";
                break outer;
            }
        }
    }
    return t.toUpperCase();
}
function nested(t, u) {
    if (t === null || u === null) {
        return "-";
    }
    for (let i = 0; i < 2; i++) {
        t += u.length;
        for (const c of ["a", "b"]) {
            u = u + c;
            t = t + u.charAt(0);
        }
    }
    return t + u.toUpperCase();
}
function nestedNull(t) {
    if (t === null) {
        return "-";
    }
    let r = "";
    for (let i = 0; i < 2; i++) {
        r += t === null ? "N" : t.length;
        for (const c of ["a", "b"]) {
            t = c === "b" ? null : c;
        }
    }
    return r + String(t);
}
function tryIn(t) {
    if (t === null) {
        return "-";
    }
    let r = "";
    for (let i = 0; i < 3; i++) {
        try {
            t = t + i;
            if (i === 1) {
                throw new Error("e");
            }
        }
        catch (e) {
            r += "c";
        }
    }
    return r + t.toUpperCase();
}
function fin(t) {
    if (t === null) {
        return "-";
    }
    let r = "";
    for (let i = 0; i < 2; i++) {
        try {
            r += t === null ? "N" : t;
            if (i === 0) {
                continue;
            }
        }
        finally {
            t = null;
        }
    }
    return r + String(t);
}
function sw(t) {
    if (t === null) {
        return "-";
    }
    let k = 0;
    while (k < 3) {
        switch (k) {
            case 0:
                t = "z" + t;
                break;
            case 1:
                k++;
                t = t + "one";
                continue;
            default:
                t = "d" + t;
        }
        k++;
    }
    return t.toUpperCase();
}
function untilNull() {
    let t = next(0);
    let r = "";
    let i = 0;
    while (t !== null) {
        r += t.length;
        t = next(++i);
    }
    return r + String(t);
}
function doUntil() {
    let t;
    let i = 0;
    do {
        t = next(i++);
    } while (t !== null);
    return i + (t === null ? 100 : 0);
}
function whileNull() {
    let t = null;
    let i = 0;
    while (t === null) {
        t = i++ > 1 ? "found" : null;
    }
    return t.toUpperCase();
}
function clos(t) {
    if (t === null) {
        return "-";
    }
    const fs = [];
    for (let i = 0; i < 2; i++) {
        const cur = t;
        fs.push(() => cur + i);
        t = t + "k";
    }
    return fs.map((f) => f()).join() + t.length;
}
async function aw(t) {
    if (t === null) {
        return "-";
    }
    for await (const x of [Promise.resolve("p"), Promise.resolve("q")]) {
        t = t + x;
        await null;
    }
    return t.toUpperCase();
}
function* gen(t) {
    if (t === null) {
        return;
    }
    for (let i = 0; i < 2; i++) {
        yield t;
        t = t + i;
    }
    yield t.toUpperCase();
}
class K {
    t = "k";
    go() {
        if (this.t === null) {
            return "-";
        }
        for (let i = 0; i < 2; i++) {
            this.t = this.t + i;
        }
        return this.t;
    }
}
function mapIt(t, m) {
    if (!t) {
        return "-";
    }
    for (const [k, v] of m) {
        t = t + k + v;
    }
    for (const v of m.values()) {
        t += v;
    }
    for (const k in { a: 1, b: 2 }) {
        t += k;
    }
    return t.toUpperCase();
}
function union(x) {
    x = 1;
    for (const k of [1, 2]) {
        x = x + k;
    }
    let y = "a";
    for (const k of [1, 2]) {
        if (k === 2) {
            y = y.length;
        }
        else {
            y = "bb";
        }
        if (typeof y === "number") {
            break;
        }
    }
    return x.toFixed(1) + y;
}
console.log(breaks("a"), breakNull("a"), contNull("a"), labels("a"), nested("a", "b"), nestedNull("abc"), tryIn("a"), fin("a"), sw("a"), untilNull(), doUntil(), whileNull(), clos("a"));
console.log([...gen("g")], new K().go(), mapIt("m", new Map([
    ["x", 1],
    ["y", 2],
])), union(""));
aw("w").then((v) => console.log(v));
console.log(listDo(list), listWhile(list), slices("abcdef"), appends("a"), unionFor("q"), loses("ab"));
console.log(counts(5), countsUnion(), down(), continues(list), last([new N(4), null, new N(5)]));
// A call in the loop that clears the variable: `+` with a string takes what it left.
let text = "i";
function clears(x) {
    text = undefined;
    return x;
}
function cleared() {
    let out = "";
    text = "0";
    for (let i = 0; i < 2; i++) {
        clears("p");
        text = text + clears("y");
        out += text + " ";
    }
    return out;
}
console.log(cleared());
