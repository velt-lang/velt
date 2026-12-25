// The Node twin of tests/golden/lang/getter_throws_to_caller.velt; its .out is what Node 22 prints.
// What a getter or a setter throws reaches the caller's `catch` where the object is read through
// `any`, as a `Record`, or as its data type (#3926).
class Box {
    n;
    constructor(n) {
        this.n = n;
    }
    get x() {
        if (this.n > 1) {
            throw new RangeError(`getter ${this.n}`);
        }
        return this.n;
    }
    set x(v) {
        throw new Error(`setter ${v}`);
    }
}
function attempt(what, f) {
    try {
        console.log(what, f());
    }
    catch (e) {
        console.log(what, "caught", e.name, e.message);
    }
    finally {
        console.log("-");
    }
}
const read = (b) => b.x;
const readKey = (b, k) => b[k];
function add(b) {
    b.x += 1;
}
const good = new Box(1);
const bad = new Box(2);
attempt("read", () => read(bad));
attempt("read", () => read(good));
attempt("key", () => readKey(bad, "x"));
attempt("chain", () => bad?.x.toFixed(1));
attempt("write", () => add(good));
attempt("update", () => add(bad));
attempt("pattern", () => {
    const { x } = bad;
    return x;
});
attempt("call", () => bad.x());
attempt("map", () => [good, bad].map((b) => b.x));
attempt("sort", () => [bad, good].sort((a, b) => a.x - b.x).length);
attempt("Reflect", () => Reflect.get(bad, "x"));
const own = {
    a: 1,
    get b() {
        throw new RangeError("own");
    },
};
attempt("spread", () => ({ ...own }));
attempt("values", () => Object.values(own));
attempt("entries", () => Object.entries(own));
attempt("assign", () => Object.assign({}, own));
attempt("keys", () => Object.keys(own).join());
const record = own;
attempt("record", () => record["b"]);
attempt("record", () => record["a"]);
function context(init) {
    return {
        url: init.url ?? "/",
        get request() {
            if (init.request) {
                return init.request;
            }
            throw new Error("no request");
        },
    };
}
function key(c) {
    try {
        return c.request.method;
    }
    catch (e) {
        return e.message;
    }
}
const method = (c) => c.request.method;
console.log(key(context({})), key(context({ request: { method: "GET" } })));
attempt("data", () => method(context({})));
attempt("data", () => method(context({ url: "/a", request: { method: "PUT" } })));
attempt("copy", () => ({ ...context({}) }));
attempt("pattern", () => {
    const { url, request } = context({});
    return url + request.method;
});
const named = {
    get name() {
        return "n";
    },
    set name(v) {
        throw new TypeError(`no ${v}`);
    },
};
const rename = (n) => {
    n.name = "m";
};
attempt("data write", () => rename(named));
async function later(b) {
    await null;
    return b.x;
}
await later(bad).catch((e) => console.log("rejected", e.message));
for (const b of [good, bad]) {
    try {
        if (b.x === 2) {
            continue;
        }
        console.log("loop", b.x);
    }
    catch {
        console.log("loop caught");
    }
}
