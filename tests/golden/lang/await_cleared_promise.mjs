// The Node twin of tests/golden/lang/await_cleared_promise.velt; its .out is what Node 22 prints.
// `await` of a promise that a test found and something set to `null` or `undefined` before the
// `await` (#6601): it takes one step and gives that nothing, as in JavaScript.
class Queue {
    q = null;
    n;
    both = null;
    clear() {
        this.q = null;
        this.n = undefined;
        this.both = undefined;
        return true;
    }
    fill() {
        this.q = Promise.resolve();
        this.n = Promise.resolve(1);
        this.both = Promise.resolve("s");
    }
    async statements() {
        this.fill();
        if (this.q && this.n && this.both) {
            this.clear();
            await this.q;
            await this.n;
            await this.both;
            await this.q;
            await (1 < 2 ? this.n : Promise.resolve(2));
            console.log("statements");
        }
        this.fill();
        if (this.q && this.clear()) {
            await this.q;
        }
        this.fill();
        this.q && this.clear() && (await this.q);
        this.fill();
        if (!this.q || !this.clear()) {
            return;
        }
        await this.q;
        await Promise.all([this.q, Promise.resolve(1)]);
        console.log("after calls in the test");
    }
    async values() {
        this.fill();
        if (this.q && this.n && this.both) {
            this.clear();
            console.log(await this.q, await this.n, await this.both);
            console.log(`${await this.n}`, (await this.n) ?? "none", (await this.n) ? 1 : 2);
            const n = await this.n;
            const r = await this.n;
            const v = await this.q;
            console.log(n, r, typeof r, v);
        }
    }
    async loops() {
        this.fill();
        if (this.n) {
            for (let i = 0; i < 2; i++) {
                console.log(await this.n);
                this.clear();
            }
        }
    }
    async typed() {
        this.fill();
        if (this.q) {
            this.clear();
            return this.q;
        }
    }
    async typedAwait() {
        this.fill();
        if (this.q) {
            this.clear();
            return await this.q;
        }
    }
    async inferred() {
        this.fill();
        if (this.q) {
            this.clear();
            return this.q;
        }
    }
    async inClosure() {
        this.fill();
        if (this.q) {
            this.clear();
            const f = async () => {
                await this.q;
                console.log("in a closure");
            };
            await f();
        }
    }
    // Not cleared: the value, of the promise's own type also beside others.
    async kept() {
        this.fill();
        if (this.n) {
            console.log("kept");
            const r = await this.n;
            const o = { r, xs: [r, 2] };
            const twice = () => o.r * 2 + o.xs[0];
            return twice() + r;
        }
        return 0;
    }
}
async function locals() {
    let p = Promise.resolve(1);
    let u = Promise.resolve();
    const clear = () => {
        p = null;
        u = undefined;
    };
    if (p && u) {
        clear();
        await p;
        await u;
        console.log("locals", await p);
    }
}
function clearState(state) {
    state.q = null;
}
async function record(state) {
    state.q = Promise.resolve(1);
    if (state.q) {
        clearState(state);
        await state.q;
        console.log("record", await state.q);
    }
}
// The step it takes: beside another task's.
async function order() {
    const log = [];
    const tick = (n) => {
        if (n === 0) {
            return;
        }
        Promise.resolve().then(() => {
            log.push(`t${n}`);
            tick(n - 1);
        });
    };
    const c = new Queue();
    c.fill();
    if (c.q) {
        c.clear();
        tick(3);
        await c.q;
        log.push("one");
        await c.q;
        log.push("two");
    }
    console.log(log.join(" "));
}
const c = new Queue();
await c.statements();
await c.values();
await c.loops();
await c.typed();
await c.typedAwait();
await c.inferred();
await c.inClosure();
console.log(await c.kept());
await locals();
await record({ q: null });
await order();
class Base {
    n = 1;
}
class Sub extends Base {
    more() {
        return 7;
    }
}
class Held {
    shape = Promise.resolve({ kind: "text", s: "z" });
    base = Promise.resolve(new Sub());
    mixed = Promise.resolve(5);
    clear(all) {
        if (all) {
            this.shape = this.base = this.mixed = null;
        }
    }
    async go(all) {
        if (this.shape && this.base && this.mixed) {
            this.clear(all);
            const shape = await this.shape;
            const base = await this.base;
            const mixed = await this.mixed;
            if (base instanceof Sub) {
                console.log(base.more());
            }
            else {
                console.log("no base");
            }
            if (typeof mixed === "string") {
                console.log(mixed.length);
            }
            else if (typeof mixed === "number") {
                console.log(mixed + 1);
            }
            else {
                console.log("neither", mixed);
            }
            if (all) {
                return;
            }
            if (shape.kind === "box") {
                console.log(shape.n);
            }
            else {
                console.log(shape.s);
            }
        }
    }
}
await new Held().go(false);
await new Held().go(true);
// A module variable that holds a promise.
let shared = null;
function clearShared() {
    shared = null;
}
async function moduleVariable() {
    shared = Promise.resolve(1);
    if (shared) {
        clearShared();
        await shared;
        console.log("module variable", await shared);
    }
}
await moduleVariable();
// Two promises of a type parameter, one beside `null` and one beside `undefined`, are read as what
// the tests left.
class Pair {
    q = null;
    u;
    n = 0;
    constructor(make) {
        this.q = make();
        this.u = make();
    }
    count() {
        this.n++;
    }
    async all() {
        if (this.q && this.u) {
            this.count();
            await Promise.all([this.q, this.u]);
            await Promise.allSettled([this.q, this.u, Promise.resolve(1)]);
            await Promise.race([this.q, this.u]);
            console.log("pair", this.n);
        }
    }
    // Both beside `null`: as they are.
    async cleared(other) {
        if (this.q) {
            this.q = null;
            this.count();
        }
        this.q = other;
        if (this.q) {
            this.drop();
            await Promise.all([this.q, other]);
            console.log("cleared pair", this.n);
        }
    }
    drop() {
        this.q = null;
    }
}
const pair = new Pair(async () => 7);
await pair.all();
await pair.cleared(Promise.resolve(8));
