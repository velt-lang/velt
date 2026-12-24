const inner = new Error("inner");
const e = new Error("outer", {
    cause: inner
});
console.log(e.message, e.cause === inner, e.cause instanceof Error);
if (e.cause instanceof Error) {
    console.log(e.cause.message);
}
console.log(new Error("x").cause === undefined, new Error("x").cause);
const t = new TypeError("t", {
    cause: 42
});
console.log(t.name, t.cause, t instanceof Error);
const r = new RangeError("r", {
    cause: "text"
});
console.log(typeof r.cause, r.cause);
const n = new Error("n", {
    cause: null
});
console.log(n.cause);
const o = new Error("o", {});
console.log(o.cause);
o.cause = "late";
console.log(o.cause, o.message);
o.stack = "s";
console.log(o.stack, o.cause);
const opts = {
    cause: {
        code: 7
    }
};
const p = new Error(undefined, opts);
console.log(p.message === "", p.cause);
class AppError extends Error {
    code;
    constructor(message, code, options){
        super(message, options);
        this.name = "AppError";
        this.code = code;
    }
}
function load() {
    try {
        const n = JSON.parse("{");
        console.log(n);
    } catch (e) {
        throw new AppError("load", 3, {
            cause: e
        });
    }
    throw new Error("no");
}
try {
    load();
} catch (e) {
    if (e instanceof AppError) {
        console.log(e.name, e.code, e.cause instanceof SyntaxError);
    }
}
function chain(e) {
    const out = [];
    let cur = e;
    while(cur instanceof Error){
        out.push(cur.message);
        cur = cur.cause;
    }
    return out.join(" <- ");
}
console.log(chain(new Error("a", {
    cause: new TypeError("b", {
        cause: new Error("c")
    })
})));
const held = new Error("b", {
    cause: 1
});
function f(e) {
    console.log(e.cause, e.message);
}
f(held);
f(new Error("z"));
const d = new TypeError("q", {
    cause: held
});
console.log(d.cause.message);
class E2 extends Error {
    constructor(m, o){
        super(m, o);
    }
}
console.log(new E2("x", {
    cause: "y"
}).cause);
