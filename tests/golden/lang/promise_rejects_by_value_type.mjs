class A {
    n;
    constructor(n){
        this.n = n;
    }
}
class B {
    n;
    constructor(n){
        this.n = n;
    }
}
class C {
    n;
    constructor(n){
        this.n = n;
    }
}
class D {
    n;
    constructor(n){
        this.n = n;
    }
}
class E {
    n;
    constructor(n){
        this.n = n;
    }
}
class F {
    n;
    constructor(n){
        this.n = n;
    }
}
const tick = ()=>Promise.resolve();
async function plain(n) {
    await tick();
    return new A(n);
}
async function fails(n) {
    await tick();
    if (n > 1) {
        throw new Error("b" + n);
    }
    return new B(n);
}
const say = (e)=>e.message;
async function numberOfA(p) {
    return (await p).n;
}
async function numberOfB(p) {
    return (await p).n;
}
async function mapped(p, f) {
    return f(await p);
}
class Later {
    value;
    bad;
    constructor(value, bad){
        this.value = value;
        this.bad = bad;
    }
    async get() {
        await tick();
        if (this.bad) {
            throw new RangeError("later");
        }
        return this.value;
    }
}
class Good {
    async next(n) {
        return new E(n);
    }
}
class Bad {
    async next(n) {
        await tick();
        throw new TypeError("bad " + n);
    }
}
class Forwards {
    s;
    constructor(s){
        this.s = s;
    }
    next(n) {
        return this.s.next(n + 1);
    }
}
async function* steps(n) {
    for(let i = 0; i < n; i++){
        yield new F(i);
    }
    throw new Error("steps end");
}
async function main() {
    const as = await Promise.all([
        plain(1),
        plain(2),
        plain(3)
    ]);
    console.log("all plain", as.map((a)=>a.n).join());
    console.log("race plain", (await Promise.race([
        plain(4),
        plain(5)
    ])).n);
    console.log("await given", await numberOfA(plain(6)), await numberOfB(fails(1)));
    try {
        await numberOfB(fails(7));
    } catch (e) {
        console.log("given rejects", say(e));
    }
    const mixed = await Promise.allSettled([
        plain(8),
        fails(9),
        fails(0)
    ]);
    console.log("settled", mixed.map((r)=>r.status === "fulfilled" ? "ok " + r.value.n : "no " + say(r.reason)).join("; "));
    try {
        await Promise.all([
            plain(1),
            fails(2)
        ]);
    } catch (e) {
        console.log("all mixed", say(e));
    }
    const wider = plain(10);
    console.log("wider", (await wider)?.n);
    const either = [
        fails(11),
        plain(12)
    ];
    for (const p of either){
        try {
            console.log("either", (await p).n);
        } catch (e) {
            console.log("either rejects", say(e));
        }
    }
    console.log("mapped", (await mapped(plain(13), (a)=>new D(a.n + 1))).n);
    try {
        await mapped(plain(14), (a)=>{
            if (a.n > 13) {
                throw new Error("c" + a.n);
            }
            return new C(a.n);
        });
    } catch (e) {
        console.log("mapped rejects", say(e));
    }
    console.log("then", await plain(15).then((a)=>new D(a.n)).then((d)=>d.n).finally(()=>console.log("finally")));
    console.log("caught", (await fails(16).catch((e)=>new B(-1))).n);
    console.log("later", (await new Later(new D(17), false).get()).n);
    try {
        await new Later(new C(18), true).get();
    } catch (e) {
        console.log("later rejects", e instanceof RangeError, say(e));
    }
    for (const s of [
        new Good(),
        new Bad(),
        new Forwards(new Good()),
        new Forwards(new Bad())
    ]){
        try {
            console.log("slot", (await s.next(1)).n);
        } catch (e) {
            console.log("slot rejects", say(e));
        }
    }
    const fs = [
        async (n)=>new E(n),
        async (n)=>{
            throw new Error("arrow " + n);
        }
    ];
    for (const f of fs){
        try {
            console.log("value", (await f(2)).n);
        } catch (e) {
            console.log("value rejects", say(e));
        }
    }
    try {
        for await (const f of steps(2)){
            console.log("step", f.n);
        }
    } catch (e) {
        console.log("steps reject", say(e));
    }
    const held = plain(19);
    console.log("held", (await held).n, held === held);
    const heldBad = fails(20);
    try {
        await heldBad;
    } catch (e) {
        console.log("held rejects", say(e));
    }
    const list = Promise.resolve([
        Promise.resolve(new D(21))
    ]);
    console.log("nested", (await (await list)[0]).n);
    let settle = ()=>{};
    const made = new Promise((resolve)=>{
        settle = resolve;
    });
    tick().then(()=>settle(new D(22)));
    console.log("made", (await made).n);
    const refused = new Promise((_, reject)=>reject(new Error("refused")));
    try {
        await refused;
    } catch (e) {
        console.log("made rejects", say(e));
    }
}
main().then(()=>console.log("end"));
