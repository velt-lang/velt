// Node twin of any_later_cast_held_alone.velt: prints its .out.

function a() {
    const o = {
        q: 1
    };
    o.pa = 3;
    const big = {
        inner: o
    };
    const b = big;
    b.inner.pa = 6;
    return o.pa;
}
function b() {
    const o = {
        q: 1
    };
    o.pb = 3;
    const big = {
        inner: o
    };
    const b = big;
    b.inner.pb = 6;
    return o.pb;
}
function c() {
    const o = {
        q: 1
    };
    o.pc = 3;
    const big = {
        at: {
            inner: o
        }
    };
    const b = big;
    b.at.inner.pc = 6;
    return o.pc;
}
function take(b) {
    b.inner.pd = 6;
}
function d() {
    const o = {
        q: 1
    };
    o.pd = 3;
    const big = {
        inner: o
    };
    take(big);
    return o.pd;
}
function apart({ inner }) {
    inner.pe = 6;
}
function e() {
    const o = {
        q: 1
    };
    o.pe = 3;
    const big = {
        inner: o
    };
    apart(big);
    return o.pe;
}
function as(x) {
    return x;
}
function f() {
    const o = {
        q: 1
    };
    o.pf = 3;
    const big = {
        inner: o
    };
    as(big).inner.pf = 6;
    return o.pf;
}
function g() {
    const o = {
        q: 1
    };
    o.pg = 3;
    const big = {
        inner: o
    };
    const b = big;
    if (typeof b.inner !== "string") {
        b.inner.pg = 6;
    }
    return o.pg;
}
function h() {
    const o = {
        q: 1
    };
    o.ph = 3;
    const big = {};
    big["inner"] = o;
    const b = big;
    b.inner.ph = 6;
    return o.ph;
}
function i() {
    const o = {
        q: 1
    };
    o.pi = 3;
    const big = {
        n: 1
    };
    big.inner = o;
    const b = big;
    const same = b.inner === o;
    b.inner.pi = same ? 6 : 0;
    return o.pi;
}
function other(u) {
    const r = u;
    r.pj++;
    return u.pj;
}
function j() {
    const o = {
        q: 1
    };
    o.pj = 3;
    const big = {
        inner: o
    };
    big.inner.pj = other({
        pj: 5,
        w: "w"
    });
    return o.pj;
}
console.log(a(), b(), c(), d(), e(), f(), g(), h(), i(), j());
