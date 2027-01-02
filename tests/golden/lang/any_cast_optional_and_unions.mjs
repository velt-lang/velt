// Node twin of any_cast_optional_and_unions.velt: prints its .out.

class Param {
    p;
    q = 1;
    constructor(p){
        this.p = p;
    }
}
class Declared {
    q = 1;
    p = undefined;
}
function seen(o) {
    o.p = 3;
    const r = o;
    r.p += 3;
    const big = {
        inner: o
    };
    big.inner.p *= 2;
}
const param = new Param();
const declared = new Declared();
seen(param);
seen(declared);
console.log(param.p, declared.p, param, declared);
function absent(o) {
    const r = o;
    try {
        r.p = 4;
        return String(r.p);
    } catch (e) {
        return "stopped";
    }
}
console.log(absent(new Param(1)), absent(new Declared()));
function write(o) {
    const big = {
        inner: o
    };
    const b = big;
    if (b.inner) {
        b.inner.p += 1;
        console.log(b.inner.p, "z" in b.inner);
    }
    const t = big;
    if (typeof t.inner !== "string") {
        t.inner.p += 10;
    }
    return o;
}
const more = {
    q: 1,
    p: 3
};
const all = {
    q: 1,
    p: 3,
    z: 2
};
const exact = {
    p: 3
};
const none = {
    inner: null
};
const same = {
    inner: more
};
console.log(write(more), write(all), write(exact));
console.log(none.inner, same.inner === more, {
    inner: "s"
}.inner);
