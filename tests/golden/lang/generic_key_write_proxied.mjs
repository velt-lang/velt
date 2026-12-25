// A write by a key only known at run time into a parameter of a generic type whose objects may have
// a `Proxy` (#5654): what the write keeps for one key's field is dropped with that key's write, for
// an object whose fields have one type and one whose fields don't, and a trap's error is the
// function's.
function put(raw, k, v) {
    raw[k] = v;
}
function get(raw, k) {
    return raw[k];
}
function has(raw, k) {
    return k in raw;
}
function case1() {
    const t = { a: { n: 1 }, b: { n: 2 }, c: { n: 3 } };
    const p = new Proxy(t, {});
    for (let i = 0; i < 4; i++) {
        for (const k of ["c", "a", "b"]) {
            put(t, k, { n: i * 10 });
            put(p, k, { n: i * 10 + get(t, k).n });
        }
    }
    console.log(JSON.stringify(t), p.b.n);
}
function case2() {
    const t = { a: "x" };
    const p = new Proxy(t, {});
    put(t, "b", "v".repeat(30));
    put(p, "a", "w".repeat(30));
    console.log(JSON.stringify(t), Object.keys(p).join(), p.b);
}
function case3() {
    const t = { a: "x".repeat(20), b: "y" };
    const p = new Proxy(t, {
        set(o, k, v) {
            if (k === "b") {
                throw new Error("no " + String(k));
            }
            o[k] = v;
            return true;
        },
    });
    put(p, "a", "v".repeat(30));
    try {
        put(p, "b", "w".repeat(30));
    }
    catch (e) {
        console.log(e.message);
    }
    console.log(t.a, t.b);
}
function putf4(raw, k, f) {
    raw[k] = f();
}
function case4() {
    const t = { a: "x".repeat(20), b: "y" };
    const p = new Proxy(t, {});
    for (const k of ["a", "b"]) {
        try {
            putf4(t, k, () => {
                if (k === "b") {
                    throw new Error("stop");
                }
                return "ok".repeat(20);
            });
        }
        catch (e) {
            console.log(e.message);
        }
    }
    console.log(t.a, p.b);
}
function case5() {
    const t = { a: "x", b: 1 };
    const p = new Proxy(t, {});
    put(t, "a", "v".repeat(30));
    put(t, "b", 7);
    put(p, "c", "w".repeat(30));
    put(p, "a", "q".repeat(30));
    console.log(JSON.stringify(t), p.a, get(p, "b"));
}
function case6() {
    const r = { a: "x" };
    const p = new Proxy(r, {});
    put(r, "b", "v".repeat(30));
    put(p, "c", "w".repeat(30));
    console.log(JSON.stringify(r), p.b, get(p, "c"), has(p, "b"));
}
function case7() {
    const log = [];
    const t = { a: "x".repeat(20), b: "y" };
    const p = new Proxy(t, {
        set(o, k, v) {
            log.push(`set ${String(k)}`);
            o[k] = v;
            return true;
        },
        get(o, k) {
            log.push(`get ${String(k)}`);
            return o[k];
        },
    });
    put(p, "a", "v".repeat(30));
    put(p, "b", "w".repeat(30));
    console.log(get(p, "a"), t.b, log.join());
}
function observe8(target, on) {
    return new Proxy(target, {
        set(o, k, v) {
            on(String(k));
            target[k] = v;
            return true;
        },
        get(o, k) {
            return target[k];
        },
    });
}
function case8() {
    const seen = [];
    const t = { a: "x", b: "y" };
    const p = observe8(t, (k) => seen.push(k));
    p.a = "v".repeat(30);
    p.b = "w".repeat(30);
    console.log(t.a, t.b, seen.join());
}
function puts9(raw, k, f) {
    raw[k] = f();
}
function case9() {
    const t = { a: "x", b: "y" };
    let n = 0;
    const next = () => {
        n++;
        return "v".repeat(20) + n;
    };
    puts9(t, "b", next);
    puts9(t, "a", next);
    console.log(t.a, t.b, n);
}
case1();
case2();
case3();
case4();
case5();
case6();
case7();
case8();
case9();
