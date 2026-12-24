// check: no leaks
// A variable or a field that a call set to `null` after a value was assigned to it, or after a test
// of it, gives that `null` where it is printed, converted, compared or tested, as in JavaScript
// (#5814); a read that needs the value stops.
function f(n) {
    const o = { v: null };
    const clear = () => {
        o.v = null;
    };
    o.v = n + 1;
    clear();
    return typeof o.v;
}
function g(n) {
    let c = null;
    const clear = () => {
        c = null;
    };
    c = [n, 2];
    if (c !== null) {
        clear();
    }
    return `${c}`;
}
class S {
    v = null;
    u = null;
    reset() {
        this.v = null;
        this.u = null;
    }
    plain() {
        this.v = "abc";
        const n = this.v.length;
        this.reset();
        return `${n} ${this.v} ` +
            this.v +
            String(this.v) +
            typeof this.v +
            JSON.stringify({ v: this.v, a: [this.v] });
    }
    tested(s) {
        this.v = s;
        if (this.v !== null) {
            const n = this.v.length;
            this.reset();
            return [this.v, n].join("/") +
                Boolean(this.v) +
                Number(this.v) +
                typeof this.v +
                (this.v === s);
        }
        return "none";
    }
    member() {
        this.u = 5;
        this.reset();
        return typeof this.u + String(this.u);
    }
}
let m = null;
function resetM() {
    m = null;
}
function module() {
    m = "abc";
    const n = m.length;
    resetM();
    return `${n} ${m} ${typeof m} ` + String(m);
}
function captured() {
    let w;
    const clear = () => {
        w = undefined;
    };
    const go = () => {
        w = "abc";
        const n = w.length;
        clear();
        const shown = w;
        return `${n} ${w} ${typeof w} ${shown} ` + JSON.stringify({ w }) + JSON.stringify([w]);
    };
    return go();
}
console.log(f(1), g(1));
console.log(new S().plain(), new S().tested("xy"), new S().tested(null), new S().member());
console.log(module(), captured());
// A test of the tag, and a comparison with a value.
function tags() {
    let v = null;
    const clear = () => {
        v = null;
    };
    v = "abc";
    const before = v === "abc" && typeof v === "string" && typeof v !== "undefined";
    clear();
    return `${before} ${v === "abc"} ${typeof v === "string"} ${typeof v === "object" ? "object" : "other"}`;
}
console.log(tags());
// `+` with the string a call gives takes what the call before it left.
let text = "i";
function clears(x) {
    text = undefined;
    return x;
}
class Text {
    v = null;
    clears(x) {
        this.v = null;
        return x;
    }
    go() {
        this.v = "0";
        this.clears("p");
        this.v = this.v + this.clears("y");
        return this.v;
    }
}
async function joined() {
    text = "0";
    clears("p");
    text = text + clears("y");
    const first = text;
    clears("p");
    return `${first} ` + (clears("x") + text) + (text + (await Promise.resolve("w")));
}
console.log(new Text().go());
joined().then((s) => console.log(s));
