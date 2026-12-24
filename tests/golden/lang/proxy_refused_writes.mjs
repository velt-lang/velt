let ans = false;
const r = new Proxy({ a: 1, b: 2 }, {
    get(t, k) {
        if (k === "boom") {
            throw new RangeError("get " + String(k));
        }
        return t[k];
    },
    set(t, k, v) {
        return ans;
    },
});
function t(n, f) {
    try {
        f();
        console.log(n, "no");
    }
    catch (e) {
        console.log(n, e.name, e.message);
    }
}
function ap(x, f) {
    return f(x);
}
function mkw(x) {
    const w = (v) => {
        x.a = v;
    };
    return w;
}
function mkr(x) {
    const g = () => x.boom;
    return g;
}
t("ap", () => {
    console.log(ap(r, (x) => x.boom + 0));
});
t("ap write", () => {
    ap(r, (x) => {
        x.a = 1;
    });
});
t("held write", () => {
    mkw(r)(1);
});
t("held read", () => {
    console.log(mkr(r)());
});
class D {
    x;
    constructor(x) {
        this.x = x;
    }
    put(v) {
        this.x.a = v;
    }
    get w() {
        return this.x.boom;
    }
    set w(v) {
        this.x.a = v;
    }
    static s(x) {
        x.a = 1;
    }
}
const d = new D(r);
const p = d;
t("method", () => {
    d.put(1);
});
t("iface", () => {
    p.put(1);
});
t("getter", () => {
    console.log(d.w);
});
t("setter", () => {
    d.w = 1;
});
t("static", () => {
    D.s(r);
});
async function aw(x) {
    await Promise.resolve();
    x.a = 5;
}
try {
    await aw(r);
    console.log("no");
}
catch (e) {
    console.log("async", e.message);
}
await aw(r).catch((e) => {
    console.log("catch", e.message);
});
await Promise.resolve(1)
    .then((v) => {
    r.a = v;
})
    .catch((e) => {
    console.log("then", e.message);
});
function* gen(x) {
    x.a = 1;
    yield 1;
}
t("gen", () => {
    for (const v of gen(r)) {
        console.log(v);
    }
});
t("forEach", () => {
    [1, 2].forEach((v) => {
        r.a = v;
    });
});
t("map", () => {
    console.log([1, 2].map((v) => {
        r.a = v;
        return v;
    }));
});
function fin(x) {
    try {
        x.a = 1;
        return "a";
    }
    finally {
        console.log("finally");
    }
}
t("finally", () => {
    console.log(fin(r));
});
function re(x) {
    try {
        x.a = 1;
    }
    catch (e) {
        throw e;
    }
}
t("rethrow", () => {
    re(r);
});
function some(x) {
    try {
        x.a = 1;
    }
    catch (e) {
        if (e instanceof RangeError) {
            return;
        }
        throw e;
    }
}
t("some", () => {
    some(r);
});
t("compound", () => {
    r.a += 1;
});
t("logical", () => {
    r.zz ??= 1;
});
t("destruct", () => {
    [r.a, r.b] = [1, 2];
});
const h = {
    f: (x) => {
        x.a = 1;
    },
};
t("table", () => {
    h.f(r);
});
const any = r;
t("any push", () => {
    any.a = 1;
});
t("reflect", () => {
    console.log(Reflect.set(r, "a", 1));
});
ans = true;
t("fine", () => {
    r.a = 5;
    ap(r, (x) => {
        x.a = 1;
    });
    d.put(1);
});
