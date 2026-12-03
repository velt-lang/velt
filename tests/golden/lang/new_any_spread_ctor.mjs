// The Node twin of tests/golden/lang/new_any_spread_ctor.velt; its .out is what Node 22 prints.
class P {
    x;
    constructor(x) {
        this.x = x;
    }
    next() {
        const me = this;
        return new me.constructor(this.x + 1);
    }
}
class Q extends P {
}
class R {
    xs;
    constructor(...xs) {
        this.xs = xs;
    }
}
class A1 {
    a;
    constructor(a) {
        this.a = a;
    }
}
class S {
    a;
    b;
    c;
    constructor(a, b, c) {
        this.a = a;
        this.b = b;
        this.c = c;
    }
}
class Mix {
    first;
    rest;
    constructor(first, ...rest) {
        this.first = first;
        this.rest = rest;
    }
}
class D {
    a;
    b;
    constructor(a = 10, b = "d") {
        this.a = a;
        this.b = b;
    }
}
class O {
    a;
    b;
    constructor(a, b) {
        this.a = a;
        this.b = b;
    }
}
function shadowMap(Map) {
    return String(new Map([["a", 1]]).size);
}
function shadowSet(Set) {
    return new Set([1, 2, 2]).size;
}
class Sq {
    s;
    constructor(s = 2) {
        this.s = s;
    }
}
const modAny = new Sq(5);
function fromModule() {
    return String(new modAny.constructor(6).s) + String(new modAny.constructor(...[7]).s);
}
function f(Date) {
    return new Date(5).getTime();
}
function mk(Error) {
    return new Error("boom").message;
}
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
    clone() {
        const me = this;
        return new me.constructor(this.v);
    }
}
function g(Map) {
    try {
        return String(new Map().size);
    }
    catch (e) {
        return String(e);
    }
}
function main() {
    const a = new Q(1);
    const b = new a.constructor(5);
    console.log(b.x, b instanceof Q, a.next().x, a.next() instanceof Q);
    const r = R;
    const ak = A1;
    const s = S;
    const mx = Mix;
    const xs = [1, 2];
    console.log(new r(0, ...xs).xs.length, new r(...xs).xs.join(","), new ak(...xs).a);
    const sv = new s(...xs);
    console.log(sv.a + sv.b, sv.c === undefined, new s(...[7, 8, 9]).c);
    const m = new mx(...[1, 2, 3]);
    console.log(m.first, m.rest.join("|"), new mx(...[]).rest.length);
    console.log(f(Date), mk(Error));
    const n = 3;
    try {
        new n(...xs);
    }
    catch (e) {
        console.log(String(e));
    }
    try {
        new a.nope();
    }
    catch (e) {
        console.log(String(e));
    }
    const dk = D;
    const ok = O;
    console.log(new dk(...[3]).a, new dk(...[3]).b, new dk(...[]).a, new dk(...[4, "x"]).b);
    console.log(new ok(...[1]).b, new ok(...[1, "x"]).b);
    console.log("map", shadowMap(Map), shadowSet(Set));
    console.log("module", fromModule());
    const bx = new Box("s").clone();
    console.log(bx.v, bx instanceof Box, g(Map));
}
main();
