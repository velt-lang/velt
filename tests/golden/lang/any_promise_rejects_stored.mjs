// The Node twin of tests/golden/lang/any_promise_rejects_stored.velt; its .out is what Node 22 prints.
class Q {
    jobs = [];
    last = Promise.resolve(0);
    add(f) {
        const p = new Promise((ok, no) => {
            try {
                ok(f());
            }
            catch (e) {
                no(e);
            }
        });
        this.jobs.push(p);
        this.last = p;
        return p;
    }
}
async function stored() {
    const q = new Q();
    const a = [
        q.add(() => 1),
        q.add(() => {
            throw new Error("two");
        }),
        q.add(() => 3),
    ];
    console.log(a.length);
    for (const j of q.jobs) {
        try {
            console.log(await j);
        }
        catch (e) {
            console.log(e.message);
        }
    }
    console.log(await q.last);
    const r = await Promise.allSettled(q.jobs);
    console.log(r.map((x) => x.status).join());
}
const later = (f, ms) => new Promise((ok, no) => {
    setTimeout(() => {
        try {
            ok(f());
        }
        catch (e) {
            no(e);
        }
    }, ms);
});
async function wrap(f) {
    return await later(f, 1);
}
async function delayed() {
    try {
        console.log(await wrap(() => {
            throw new RangeError("r");
        }));
    }
    catch (e) {
        console.log(e instanceof RangeError, e.message);
    }
    console.log(await wrap(() => "ok"));
}
class A {
    f;
    constructor(f) {
        this.f = f;
    }
    get(k) {
        return new Promise((ok, no) => {
            try {
                ok(this.f(k));
            }
            catch (e) {
                no(e);
            }
        });
    }
}
class B {
    async get(k) {
        return k.length;
    }
}
async function use(a, k) {
    try {
        console.log(await a.get(k));
    }
    catch (e) {
        console.log("caught", e.message);
    }
}
async function behind() {
    const a = new A((k) => {
        if (k === "bad") {
            throw new Error(k);
        }
        return 1;
    });
    await use(a, "bad");
    await use(a, "x");
    await use(new B(), "abc");
}
stored().then(delayed).then(behind);
