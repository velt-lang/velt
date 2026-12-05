// The Node twin of tests/golden/lang/object_assign_args_first.velt; its .out is what Node 22 prints.
"use strict";
const order = [];
function log(s) {
    order.push(s);
}
function boom() {
    log("boom");
    throw new Error("boom");
}
function src(name, v) {
    log(name);
    return { a: v };
}
function rec(name, v) {
    log(name);
    const r = {};
    r["b"] = v;
    return r;
}
function maybeRec(name, v) {
    log(name);
    if (v < 0)
        return undefined;
    const r = {};
    r["c"] = v;
    return r;
}
function done(w) {
    console.log(w, "[" + order.join(",") + "]");
    order.length = 0;
}
function literals() {
    const t = { a: 0, b: 0 };
    Object.assign(t, { a: 1 }, { b: t.a });
    console.log("literals", t.a, t.b);
}
function calls() {
    const t = { a: 0 };
    const r = Object.assign(t, src("s1", 1), src("s2", t.a + 10));
    console.log("calls", t.a, r.a, r === t);
    done("calls");
}
function recordTarget() {
    const t = { a: 0 };
    Object.assign(t, { a: 1 }, { b: t["a"] });
    console.log("record", t["a"], t["b"]);
    const u = { a: 0 };
    Object.assign(u, { a: 2 }, rec("r1", u["a"] + 5));
    console.log("record source", u["a"], u["b"]);
    const w = { a: 0 };
    Object.assign(w, { a: 3 }, maybeRec("m1", w["a"] + 7), maybeRec("m2", -1));
    console.log("record maybe", w["a"], w["c"]);
    done("record");
}
class K2 {
    a = 0;
    b = 0;
}
function classTarget() {
    const k = new K2();
    Object.assign(k, { a: 1 }, { b: k.a });
    console.log("class", k.a, k.b);
}
function spreads() {
    const t = { a: 0, b: 0 };
    const extra = { b: 5 };
    Object.assign(t, { ...extra, a: 1 }, { ...extra, b: t.a + 20 });
    console.log("spreads", t.a, t.b);
}
function readsInCall() {
    const t = { a: 0, b: 0 };
    const mk = () => {
        log("mk " + t.a);
        return { b: t.a + 100 };
    };
    Object.assign(t, src("s1", 4), mk());
    console.log("closure", t.a, t.b);
    done("closure");
}
function neverSource() {
    const t = { a: 0 };
    try {
        Object.assign(t, src("s1", 1), src("s2", 2), boom(), src("s3", 3));
    }
    catch (e) {
        console.log("caught", e.message, t.a);
    }
    done("never");
}
function asExpression() {
    const t = { a: 0, b: 0 };
    console.log("value", Object.assign(t, { a: 1 }, { b: t.a + 30 }).b, t.a);
    const arr = [
        { a: 0, b: 0 },
        { a: 0, b: 0 },
    ];
    let i = 0;
    const idx = () => {
        log("idx");
        return i++;
    };
    const r = Object.assign(arr[idx()], { a: 9 }, { b: arr[0].a + 40 });
    console.log("element", r.a, r.b, arr[0].a, arr[0].b, arr[1].a, i);
    done("expr");
}
function selfSource() {
    const t = { a: 0, b: 0 };
    Object.assign(t, { a: 1 }, t);
    console.log("self", t.a, t.b);
    const u = { a: 0, b: 0 };
    const alias = u;
    Object.assign(u, { a: 5 }, alias, { b: alias.a });
    console.log("alias", u.a, u.b);
}
class Logged {
    a = 0;
    _b = 0;
    get b() {
        return this._b;
    }
    set b(v) {
        log("set b " + v + " " + this.a);
        this._b = v;
    }
}
function setters() {
    const t = new Logged();
    Object.assign(t, src("s1", 2), { b: t.a + 60 }, { b: 3 });
    console.log("setter", t.a, t.b);
    done("setters");
}
function optionalFields() {
    const t = { a: 0 };
    const o = {};
    o.b = 7;
    Object.assign(t, { a: 1 }, o, { a: t.a + 70 });
    console.log("optional", t.a, t.b);
}
literals();
calls();
recordTarget();
classTarget();
spreads();
readsInCall();
neverSource();
asExpression();
selfSource();
setters();
optionalFields();
