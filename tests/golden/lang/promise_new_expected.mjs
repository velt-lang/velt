function wait(ms) {
    return new Promise((r)=>{
        setTimeout(r, ms);
    });
}
async function wait2(ms) {
    return new Promise((r)=>setTimeout(r, ms));
}
async function ev(ok) {
    return new Promise((res, rej)=>{
        setTimeout(()=>{
            if (ok) {
                res("fine");
            } else {
                rej(new Error("bad"));
            }
        }, 1);
    });
}
await wait(1);
await wait2(1);
console.log(await ev(true));
try {
    await ev(false);
} catch (e) {
    console.log(e.message);
}
const never = new Promise(()=>{});
console.log(await Promise.race([
    never,
    ev(true)
]));
let n = 0;
const run = new Promise(()=>{
    n++;
});
console.log(n, run instanceof Promise);
const th = new Promise(()=>{
    throw new Error("in executor");
});
try {
    await th;
} catch (e) {
    console.log(e.message);
}
class T {
    #r = null;
    async next() {
        return new Promise((r)=>{
            this.#r = r;
        });
    }
    push(v) {
        this.#r?.(v);
    }
}
const t = new T();
const x = t.next();
t.push(5);
console.log(await x);
{
    async function g(x) {
        if (x > 5) {
            throw new Error("big " + x);
        }
        return x;
    }
    async function a(c) {
        return c > 1 ? new Promise((r, no)=>{
            if (c > 2) {
                r(c);
            } else {
                no(new Error("two"));
            }
        }) : g(c + 5);
    }
    async function b(c) {
        return c > 1 ? g(c + 4) : new Promise((r)=>{
            r(c);
        });
    }
    async function d(c) {
        return c > 1 ? Promise.reject(new RangeError("r")) : c > 0 ? 9 : Promise.resolve(4);
    }
    async function e(c) {
        return c ? new Promise((r)=>{
            r();
        }) : Promise.resolve();
    }
    async function f(c) {
        return c ? Promise.resolve([]) : Promise.all([
            Promise.resolve("q")
        ]);
    }
    async function h(m, k) {
        return m.get(k) ?? Promise.resolve(-1);
    }
    const i = async (c)=>c ? {
            v: null
        } : new Promise((r)=>{
            r({
                v: 2
            });
        });
    async function told(p) {
        try {
            return "v" + await p;
        } catch (e) {
            return e.name + ":" + e.message;
        }
    }
    console.log(await told(a(0)), await told(a(1)), await told(a(2)), await told(a(3)), await told(b(1)), await told(b(2)), await told(b(1.5)), await told(d(0)), await told(d(1)), await told(d(2)));
    console.log(await e(true) === undefined, await f(true), await f(false), await h(new Map(), "a"), await h(new Map([
        [
            "a",
            g(3)
        ]
    ]), "a"), await i(true), await i(false));
}const u = new Promise((r)=>{
    r(1);
});
const mk = ()=>new Promise((r)=>{
        r("made");
    });
const o = async ()=>new Promise((r)=>{
        r(undefined);
    });
console.log(await u, await mk(), await o());
