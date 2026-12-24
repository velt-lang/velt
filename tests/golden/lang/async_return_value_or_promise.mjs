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
}