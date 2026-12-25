let boom = true;
const r = new Proxy({ a: 1, b: 2 }, {
    get(t, k) {
        if (boom) {
            throw new RangeError("get " + String(k));
        }
        return t[k];
    },
    set(t, k, v) {
        t[k] = v;
        return k !== "no";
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
function list(f) {
    return f();
}
function pair(a, f) {
    return f(a)[1];
}
function opt(f) {
    return f ? f() : null;
}
class Memo {
    v = null;
    f;
    constructor(f) {
        this.f = f;
    }
    get() {
        this.v ??= this.f();
        return this.v;
    }
}
function memo(f) {
    return () => f();
}
async function later(f) {
    return f();
}
t("list", () => {
    console.log(list(() => [r.a + 0]));
});
t("pair", () => {
    console.log(pair(1, (a) => [a, r.b + 0]));
});
t("opt", () => {
    console.log(opt(() => r.a + 0));
});
t("memo class", () => {
    console.log(new Memo(() => r.a + 0).get());
});
t("memo", () => {
    console.log(memo(() => r.a + 0)());
});
t("nested", () => {
    console.log(list(() => list(() => [r.a + 0])));
});
t("map", () => {
    console.log([1, 2].map((x) => x + r.a));
});
t("write", () => {
    boom = false;
    console.log(list(() => {
        r.no = 1;
        return [1];
    }));
});
boom = true;
t("own", () => {
    console.log(list(() => {
        if (boom) {
            throw new SyntaxError("mine");
        }
        return [r.a + 0];
    }));
});
try {
    console.log(await later(() => r.b + 0));
}
catch (e) {
    console.log("later", e.message);
}
boom = false;
t("fine", () => {
    console.log(list(() => [r.a + 0]), opt(() => r.b + 0), [3, 1, 2].sort((x, y) => (x - y) * r.a));
});
