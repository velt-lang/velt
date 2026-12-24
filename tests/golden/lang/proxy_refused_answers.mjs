function attempt(name, f) {
    try {
        f();
        console.log(name, "done");
    }
    catch (e) {
        console.log(name, String(e));
    }
}
function put(x, k) {
    x[k] = 1;
}
function write(x, v) {
    x.a = v;
}
function trap(t, k, v) {
    return undefined;
}
function main() {
    const no = new Proxy({ n: 1 }, {
        set(t, k, v) {
            return false;
        },
    });
    attempt("string key", () => put(no, "n"));
    attempt("symbol key", () => put(no, Symbol("q")));
    const plain = { n: 0 };
    put(plain, "n");
    console.log(plain);
    const silent = new Proxy({ a: 1 }, {
        set(t, k, v) {
            t[k] = v;
        },
    });
    attempt("no return", () => write(silent, 2));
    const some = new Proxy({ a: 1 }, {
        set(t, k, v) {
            if (v > 1) {
                return true;
            }
        },
    });
    attempt("some return true", () => write(some, 2));
    attempt("some return nothing", () => write(some, 0));
    const arrow = new Proxy({ a: 1 }, { set: (t, k, v) => v });
    attempt("truthy number", () => write(arrow, 3));
    attempt("zero", () => write(arrow, 0));
    const named = new Proxy({ a: 1 }, { set: trap });
    attempt("named trap", () => write(named, 3));
    const thrown = new Proxy({ a: 1 }, {
        set(t, k, v) {
            throw new RangeError("no " + k);
        },
    });
    attempt("throws", () => write(thrown, 3));
    const gone = new Proxy({ a: 1 }, {
        deleteProperty(t, k) {
            delete t[k];
        },
    });
    attempt("delete", () => {
        delete gone.a;
    });
    const has = new Proxy({ a: 1 }, {
        has(t, k) {
            return k === "x" ? "yes" : "";
        },
    });
    console.log("x" in has, "a" in has);
}
main();
