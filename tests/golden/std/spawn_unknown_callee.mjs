const spawn = (p) => p;
async function work(items, by) {
    for (const x of items){
        x.n += by;
    }
    await null;
    for (const x of items){
        x.n += by;
    }
    return items.length;
}
class Alone {
    held = [
        {
            n: 0
        }
    ];
    own() {
        return work(this.held, 1);
    }
    given(xs) {
        return work(xs, 1);
    }
}
class Base {
    held = [
        {
            n: 0
        }
    ];
    own() {
        return work(this.held, 1);
    }
    given(xs) {
        return work(xs, 1);
    }
}
class Sub extends Base {
    own() {
        return work(this.held, 10);
    }
    given(xs) {
        return work(xs, 10);
    }
}
class Nested {
    held = [
        {
            n: 0
        }
    ];
    calls = 0;
    inner;
    constructor(inner){
        this.inner = inner;
    }
    own() {
        this.calls += 1;
        spawn(this.inner.own());
        return work(this.held, 1);
    }
    given(xs) {
        this.calls += 1;
        spawn(this.inner.given([
            {
                n: 5
            }
        ]));
        return work(xs, 1);
    }
}
class Quiet {
    async own() {
        return 1;
    }
    async given(xs) {
        return xs.length;
    }
}
function pick(k) {
    return k > 0 ? (xs, by)=>work(xs, by) : (xs, by)=>work(xs, -by);
}
async function through(go, what) {
    const xs = [
        {
            n: 0
        }
    ];
    const got = [
        await spawn(go.own()),
        await spawn(go.given(xs))
    ];
    console.log(what, got.join(" "), xs[0].n);
}
async function below(b) {
    const xs = [
        {
            n: 0
        },
        {
            n: 1
        }
    ];
    const got = [
        await spawn(b.own()),
        await spawn(b.given(xs))
    ];
    console.log("class", got.join(" "), b.held[0].n, xs[0].n, xs[1].n);
}
function later(f) {
    return spawn(f());
}
async function values() {
    const xs = [
        {
            n: 0
        }
    ];
    const f = pick(xs.length);
    await spawn(f(xs, 1));
    await spawn(pick(0)(xs, 3));
    const held = [
        {
            n: 0
        }
    ];
    const captured = ()=>work(held, 1);
    await spawn(captured());
    const both = (a, b)=>work([
            a[0],
            b[0],
            held[0]
        ], 1);
    await spawn(both(held, held));
    await later(()=>work(held, 100));
    console.log("value", xs[0].n, held[0].n);
    const fails = (xs)=>{
        xs[0].n = 100;
        if (xs.length === 1) {
            throw new Error("none");
        }
        return work(xs, 1);
    };
    try {
        await spawn(fails(xs));
    } catch (e) {
        console.log(e.message, xs[0].n);
    }
    let sum = 0;
    const plain = (n)=>work([
            {
                n
            },
            {
                n
            }
        ], 1);
    for(let i = 0; i < 20; i++){
        sum += await spawn(plain(i));
    }
    console.log("plain", sum);
}
async function main() {
    const alone = new Alone();
    await through(alone, "interface");
    console.log(alone.held[0].n);
    const nested = new Nested(new Quiet());
    await through(nested, "nested");
    console.log(nested.held[0].n, nested.calls);
    await through(new Nested(new Alone()), "both");
    await below(new Base());
    await below(new Sub());
    await values();
}
await main();
