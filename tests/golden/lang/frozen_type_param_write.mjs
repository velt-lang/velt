// The Node twin of tests/golden/lang/frozen_type_param_write.velt.
function msg(e) {
    return e.message;
}
function bump(x) {
    try {
        x.n++;
        return "w";
    } catch (e) {
        return msg(e);
    }
}
function named(x) {
    try {
        x.n = 7;
        return "w";
    } catch (e) {
        return msg(e);
    }
}
function each(xs) {
    let out = "";
    for(let i = 0; i < xs.length; i++){
        try {
            xs[i].n += 2;
            out += "w";
        } catch (e) {
            out += "T";
        }
    }
    return out;
}
class Keeper {
    held;
    constructor(held){
        this.held = held;
    }
    put(v) {
        try {
            this.held.n = v;
            return "w";
        } catch (e) {
            return msg(e);
        }
    }
}
function opt(x) {
    try {
        x.more = "m";
        return "w";
    } catch {
        return "T";
    }
}
class K {
    n = 1;
}
const a = Object.freeze({
    n: 1,
    s: "a"
});
console.log(bump(a), a.n, named(a), a.n, new Keeper(a).put(3), a.n);
const b = {
    n: 1,
    s: "a"
};
console.log(bump(b), b.n, named(b), b.n, new Keeper(b).put(3), b.n);
const c = Object.freeze({
    n: 1
});
console.log(bump(c), c.n, named(c), c.n, new Keeper(c).put(3), c.n);
const d = {
    n: 1,
    t: true
};
console.log(bump(d), d.n);
Object.freeze(d);
console.log(bump(d), d.n);
const k = new K();
console.log(bump(k), k.n, named(k), k.n);
const list = [
    c,
    {
        n: 4
    }
];
console.log(each(list), list[0].n, list[1].n);
const o = Object.freeze({
    n: 1
});
const plain = {
    n: 2
};
console.log(opt(o), o.more, opt(plain), plain.more);
function two(x, xs) {
    let out = "";
    try {
        x.n = 9;
        out += "w";
    } catch  {
        out += "T";
    }
    try {
        xs.held.n = 9;
        out += "w";
    } catch  {
        out += "T";
    }
    return out;
}
console.log(two(a, {
    held: a
}), a.n, two({
    n: 1,
    s: "b"
}, {
    held: a
}), a.n);
function parts(x) {
    let out = "";
    try {
        ({ n: x.n } = {
            n: 4
        });
        out += "w";
    } catch  {
        out += "T";
    }
    x.z.push(3);
    return out;
}
const deep = Object.freeze({
    n: 1,
    z: [
        1
    ]
});
console.log(parts(deep), deep.n, deep.z.length);
const boxed = Object.freeze({
    tag: 3,
    n: 1
});
function w(x, v) {
    try {
        x.tag = v;
        return "w";
    } catch  {
        return "TE";
    }
}
console.log(w(boxed, 4), boxed.tag);
const uAny = {
    tag: 3,
    n: 1
};
console.log(w(uAny, 4), uAny.tag);
const sAny = [
    Object.freeze({
        tag: "x",
        n: 1
    })
];
console.log(w(sAny[0], "y"), sAny[0].tag);
const pAny = {
    inner: Object.freeze({
        tag: "x",
        n: 1
    })
};
console.log(w(pAny.inner, "y"), pAny.inner.tag);
