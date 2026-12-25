class E1 extends Error {
}
const o = { a: "x", b: "y" };
const p = new Proxy(o, {
    set(t, k, v) {
        throw new E1("no set " + String(k));
    },
    get(t, k) {
        if (k === "b") {
            throw new E1("no get " + String(k));
        }
        return t[k];
    },
});
function check(name, f) {
    try {
        f();
        console.log(name, "nothing thrown");
    }
    catch (e) {
        console.log(name, e.message, e instanceof E1);
    }
}
class C {
    cb = (r) => "none";
    opt = null;
    run(r) {
        return this.cb(r);
    }
}
// given to a function
function case1() {
    function run(f, r) {
        return f(r);
    }
    check("read", () => {
        run((r) => r.b, p);
    });
    check("write", () => {
        run((r) => {
            r.a = "z";
            return "w";
        }, p);
    });
    check("fine", () => {
        console.log(run((r) => r.a, p));
    });
}
// a named function
function case2() {
    function run(f, r) {
        return f(r);
    }
    function readB(r) {
        return r.b;
    }
    check("named", () => {
        run(readB, p);
    });
}
// returned
function case3() {
    function writer(raw) {
        return (v) => {
            raw.a = v;
        };
    }
    check("returned", () => writer(p)("z"));
    const w = writer(p);
    check("held", () => w("q"));
}
// in a field, an element and a `Map`
function case4() {
    const c = new C();
    c.cb = (r) => r.b;
    c.opt = (r) => r.b + "!";
    check("field", () => {
        c.run(p);
    });
    check("optional", () => {
        c.opt?.(p);
    });
    const ls = [(r) => r.a, (r) => r.b];
    check("element", () => {
        for (const l of ls) {
            l(p);
        }
    });
    const m = new Map();
    m.set("k", (r) => r.b);
    check("map", () => {
        m.get("k")(p);
    });
}
// in an interface, an optional member and nested objects
function case5() {
    const h = { on: (r) => r.b };
    check("iface", () => {
        h.on(p);
    });
    const os = { get: (r) => r.b, list: [{ f: (r) => r.b }] };
    check("opts", () => {
        os.get(p);
    });
    check("deep", () => {
        os.list[0].f(p);
    });
}
// with a `catch` of its own, nested and wrapped
function case6() {
    function run(f, r) {
        return f(r);
    }
    check("own catch", () => {
        console.log(run((r) => {
            try {
                return r.b;
            }
            catch (e) {
                return "caught " + e.message;
            }
        }, p));
    });
    check("nested", () => {
        run((r) => run((q) => q.b, r), p);
    });
    function twice(f) {
        return (r) => f(r) + f(r);
    }
    check("wrapped", () => {
        twice((r) => r.b)(p);
    });
}
// reading a record
function case7() {
    const r = new Proxy({ a: 1 }, {
        get(t, k) {
            if (k === "b") {
                throw new E1("rec " + String(k));
            }
            return t[k];
        },
    });
    function run(f, r) {
        return f(r);
    }
    check("record", () => {
        run((q) => String(q.b), r);
    });
    check("record in", () => {
        run((q) => String("a" in q), r);
    });
}
// chosen, replaced, a default and spread
function case8() {
    const flag = Math.random() < 2;
    const f = flag ? (r) => r.b : (r) => r.a;
    check("cond", () => {
        f(p);
    });
    let g = (r) => r.a;
    g = (r) => r.b;
    check("let", () => {
        g(p);
    });
    function dflt(r, h = (r) => r.b) {
        return h(r);
    }
    check("default", () => {
        dflt(p);
    });
    const spread = [...[(r) => r.b]];
    check("spread", () => {
        spread[0](p);
    });
}
// beside an error of its own
function case9() {
    function run(f, r) {
        return f(r);
    }
    check("throws another", () => {
        run((r) => {
            if (r.a === "x") {
                throw new RangeError("own");
            }
            return r.b;
        }, p);
    });
    check("trap", () => {
        run((r) => {
            if (r.a === "no") {
                throw new RangeError("own");
            }
            return r.b;
        }, p);
    });
    function quiet(f, r) {
        try {
            return f(r);
        }
        catch {
            return "quiet";
        }
    }
    console.log(quiet((r) => r.b, p), quiet((r) => r.a, p));
    const plain = { a: "1", b: "2" };
    console.log(run((r) => r.b, plain));
}
// an async function
async function last() {
    const f = async (r) => r.b;
    try {
        await f(p);
    }
    catch (e) {
        console.log("async", e.message);
    }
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
last();
