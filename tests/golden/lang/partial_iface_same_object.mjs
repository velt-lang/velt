let seen = null;
function use(p) {
    seen = p;
    const got = p.status?.(3) ?? -1;
    p.log?.push("use");
    if (p.n !== undefined) p.n = p.n + 100;
    return got;
}
class Counter {
    n = 7;
    locals = {
        from: "class"
    };
    log = [];
    #calls = 0;
    status(code) {
        this.#calls += 1;
        this.n += code;
        return this.#calls;
    }
}
class Loud extends Counter {
    status(code) {
        this.log.push(`loud ${code}`);
        return super.status(code) * 10;
    }
}
function show(name, c, got) {
    console.log(name, got, c.n, c.log.join(), seen === c);
}
let last = 0;
const plain = {
    n: 1,
    locals: {},
    log: [],
    status (code) {
        last = code;
        return code * 2;
    }
};
show("plain", plain, use(plain));
console.log(last);
const own = {
    n: 2,
    locals: {},
    log: [],
    status (code) {
        this.n += code;
        return this.n;
    }
};
show("own", own, use(own));
const counter = new Counter();
show("counter", counter, use(counter));
show("counter", counter, use(counter));
const loud = new Loud();
show("loud", loud, use(loud));
const direct = new Counter();
show("direct", direct, use(direct));
console.log(use({}), use({
    n: 1
}), use({
    status: (c)=>c + 1
}));
const part = {
    n: 5
};
use(part);
console.log(part.n, seen === part, part.status === undefined, part.locals === undefined);
const req = {
    n: 3,
    locals: {
        a: 1
    },
    log: [],
    path: "/",
    status: (c)=>c
};
show("request", req, use(req));
function kind(x) {
    if (typeof x === "string") return `text ${x}`;
    return x.locals !== undefined ? `context ${Object.keys(x.locals).join()}` : "part";
}
console.log(kind("a"), kind(counter), kind(req), kind({
    n: 1
}), kind(plain));
const give = ()=>counter;
const giveCtx = give;
const givePartial = giveCtx;
console.log(givePartial() === counter, counter.n === counter.n);
const parts = [
    counter,
    {
        n: 9
    }
];
console.log(parts.length, parts[0] === counter, parts[0].status?.(1), parts[1].n);
function origin(s) {
    if (typeof s === "string") return "text";
    return s.locals ? "context" : "node";
}
console.log(origin("a"), origin(counter), origin({
    headers: {}
}));
