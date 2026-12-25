const c1 = { m: null };
let c2 = { m: null };
const c3 = { m: undefined, l: [0], o: {}, n: 1, d: { x: { y: null } } };
function vals() {
    c1.m = "s";
    console.log(c1.m);
    c1.m = { a: 1 };
    console.log(c1.m === null, c1.m.a);
    const r = {};
    c1.m = r;
    c1.m.name = "c";
    console.log(c1.m.name, r.name);
    const b = {};
    c1.m = b;
    c1.m.name = "d";
    console.log(c1.m.name, b.name);
    c2.m = "s";
    console.log(c2.m);
    c2 = { m: null };
    c2.m = 4;
    console.log(c2.m);
    c3.m = 3;
    c3.l.push(1);
    c3.l.push(2);
    c3.n++;
    c3.n += 5;
    c3.d.x.y = "deep";
    console.log(c3.m, c3.l, c3.n, c3.d.x.y, c3.l.length);
}
vals();
console.log(c1.m.name, c2.m, c3);
const st = { m: null, list: [1], inner: { v: 0 } };
const set = (v) => {
    st.m = v;
};
function via(o) {
    o.m = "via";
}
function part() {
    const i = st.inner;
    i.v = 40;
    const l = st.list;
    l.push(7);
}
class U {
    run() {
        st.m = "cls";
    }
}
async function later() {
    await Promise.resolve();
    st.m = "async";
}
function* g() {
    st.m = "gen";
    yield 1;
}
async function flows() {
    set("arrow");
    console.log(st.m);
    via(st);
    console.log(st.m);
    part();
    console.log(st.inner.v, st.list);
    new U().run();
    console.log(st.m);
    await later();
    console.log(st.m);
    for (const x of g()) {
        console.log(x, st.m);
    }
    st["m"] = "key";
    const k = "m";
    console.log(st[k]);
}
flows();
const xs = [{ n: 1 }, null];
const ys = [1, 2];
const t = { a: { q: 1 } };
const rec = { k: { z: 1 } };
const u = { w: 1 };
const o = { w: 1 };
function holders() {
    xs[0].n = 5;
    ys.push(3);
    ys[0] = 9;
    t.a.q = 8;
    rec.k.z = 4;
    rec.nn = 1;
    u.w = 6;
    o.w = 7;
}
holders();
console.log(xs, ys, t, rec, u, o);
class S {
    static state = { m: null };
    static ro = { m: null };
    static set(v) {
        S.state.m = v;
        S.ro.m = v;
    }
}
S.set("x");
console.log(S.state.m, S.ro.m);
function locals() {
    const c = { m: undefined, n: 1 };
    c.m = 3;
    console.log(c.m, c);
    c.m = "s";
    console.log(c.m);
    const d = { m: null };
    d.m = undefined;
    console.log(d.m, d);
    d.m = 5;
    console.log(d.m);
}
locals();
