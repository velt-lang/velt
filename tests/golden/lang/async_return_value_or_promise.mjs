{
    class Api {
        hits = new Map();
        async load(k) {
            await null;
            const v = k.length;
            this.hits.set(k, v);
            return v;
        }
        async get(k) {
            const h = this.hits.get(k);
            return h !== undefined ? h : this.load(k);
        }
        async get2(k) {
            return this.hits.has(k) ? this.hits.get(k) : k === "x" ? -1 : this.load(k);
        }
        async opt(k) {
            return k ? this.load(k) : undefined;
        }
        async opt2(k) {
            return k === "" ? null : this.load(k);
        }
    }
    const a = new Api();
    console.log(await a.get("abc"), await a.get("abc"), await a.get2("x"), await a.get2("qwert"), await a.get2("qwert"), await a.opt("ab"), await a.opt(""), await a.opt2(""), await a.opt2("z"));
}{
    async function g(x) {
        if (x > 5) {
            throw new Error("big " + x);
        }
        return x;
    }
    async function s(x) {
        await null;
        return "s" + x;
    }
    const a = await Promise.all([
        1,
        2
    ].map(async (x)=>g(x)));
    console.log(a);
    const b = await Promise.all([
        1,
        2
    ].map(async (x)=>x > 1 ? g(x) : 0));
    console.log(b);
    const c = await Promise.all([
        1,
        2
    ].map(async (x)=>x > 1 ? s(x) : "none"));
    console.log(c);
    try {
        await Promise.all([
            3,
            9
        ].map(async (x)=>x > 5 ? g(x) : x));
    } catch (e) {
        console.log(e.message);
    }
    const d = await Promise.all([
        "a",
        "bcd"
    ].map(async (x)=>x.length));
    console.log(d);
    const e = await Promise.all([
        "a",
        "bcd"
    ].map(async (x)=>{
        return x.indexOf("c");
    }));
    console.log(e);
    const f = await Promise.all([
        [
            1
        ],
        [
            2,
            3
        ]
    ].map(async (x)=>x.length > 1 ? x.length : g(4)));
    console.log(f);
}{
    let log = [];
    async function p(n) {
        log.push("start " + n);
        await null;
        log.push("end " + n);
        return n;
    }
    async function f(c) {
        try {
            return c ? p("a") : "plain";
        } finally{
            log.push("finally");
        }
    }
    async function r(c) {
        try {
            return c ? Promise.reject(new Error("no")) : "ok";
        } catch  {
            return "caught";
        }
    }
    console.log(await f(true), await f(false), log.join());
    log = [];
    console.log(await r(false));
    try {
        console.log(await r(true));
    } catch (e) {
        console.log("outside", e.message);
    }
    async function o(c, tag) {
        return c ? p(tag).then(()=>{}) : undefined;
    }
    const q = o(true, "x").then(()=>log.push("o1"));
    const w = o(false, "y").then(()=>log.push("o2"));
    await q;
    await w;
    console.log(log.join());
}{
    async function load(k) {
        await null;
        if (k === "bad") {
            throw new RangeError("bad key");
        }
        return k.length;
    }
    class S {
        p;
        m = new Map([
            [
                "k",
                (async ()=>4)()
            ]
        ]);
        n = 0;
        async a(b) {
            return b ? 1 : this.p ??= load("abc");
        }
        async b(b) {
            return b ? 1 : this.p ?? load("abc");
        }
        async c(b) {
            return b ? 1 : this.p;
        }
        async d(b) {
            return b ? 1 : this.m.get("k");
        }
        async e(b) {
            return b ? 1 : load("abc");
        }
        async f(b) {
            return b ? 1 : this.p = load("abcde");
        }
        async g(b) {
            return this.p ?? (b ? 1 : load("abc"));
        }
        async h(b) {
            this.p = undefined;
            return this.p ?? (b ? 1 : load("abcdefg"));
        }
        async i(k) {
            try {
                return k ? load(k) : -1;
            } catch  {
                return -2;
            } finally{
                this.n++;
            }
        }
        async j(x, b) {
            return x || (b ? load("ab") : 3);
        }
        async k(b) {
            return b > 2 ? "s" : b > 1 ? load("abc") : b > 0 ? Promise.resolve("p") : 5;
        }
    }
    const s = new S();
    console.log(await s.a(true), await s.a(false), await s.b(false), await s.c(false), await s.d(false), await s.e(false), await s.f(false), await s.g(false), await s.h(true), await s.h(false), await s.i("abc"), await s.i(""), await s.j(null, true), await s.j(0, false), await s.j(9, false));
    console.log(await s.k(3), await s.k(2), await s.k(1), await s.k(0));
    try {
        await s.i("bad");
    } catch (e) {
        console.log(e.name, s.n);
    }
    const ids = await Promise.all([
        "a",
        "b"
    ].map(async (id, i)=>i));
    console.log(ids);
    const ids2 = await Promise.all([
        "a",
        "bcd"
    ].map(async (id, i)=>i > 0 ? load(id) : i));
    console.log(ids2, await Promise.all([
        "x"
    ].map(async (id)=>id.indexOf("x"))));
}