const e = new Error("x");
if (e.stack !== undefined) {
    console.log(e.stack.length > 0);
}
if (e.stack) {
    console.log(e.stack.length > 0);
}
class G {
    get v() {
        return "s";
    }
    get w() {
        return "abc";
    }
    get u() {
        return 1;
    }
}
const acc = new G();
if (acc.w !== null) {
    console.log(acc.w.length);
}
if (typeof acc.u === "number") {
    console.log(acc.u + 1);
}
if (typeof acc.v === "string") {
    console.log(acc.v.length);
}
class A {
    x = 1;
    hi() {
        return "A" + this.x;
    }
}
class A2 extends A {
    hi() {
        return "A2";
    }
}
class H {
    v = new A2();
    r = new A();
    o = new A();
    in;
    get g() {
        return this.v;
    }
    get u() {
        return this.v instanceof A ? this.v : "str";
    }
}
const h = new H();
if (h.v instanceof A) {
    console.log(h.v.hi(), h.v.x);
}
if (h.r instanceof A) {
    console.log(h.r.hi());
}
if (h.o instanceof A) {
    h.o.x = 5;
    console.log(h.o.hi());
}
if (!(h.g instanceof A)) {
    console.log("no");
} else {
    console.log(h.g.hi());
}
h.in = new H();
if (h.in.v instanceof A && h.in.v.x === 1) {
    console.log("in", h.in.v.x++, h.in.v.x);
}
if (h.u instanceof A) {
    console.log(h.u.hi());
}
if (typeof h.u === "string") {
    console.log(h.u.length);
}
if (h.u !== null && typeof h.u !== "string") {
    console.log(h.u.x);
}
class M {
    v = new Map([
        [
            "a",
            1
        ]
    ]);
}
const m = new M();
if (m.v instanceof Map) {
    console.log(m.v.size, m.v.get("a"));
}
if (m.v instanceof Date) {
    console.log("date");
} else if (m.v instanceof Map) {
    console.log("map");
}
function msg(e) {
    return e.error instanceof Error ? e.error.message : String(e.error);
}
console.log(msg({
    error: new RangeError("rr")
}), msg({
    error: 5
}));
