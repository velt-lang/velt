// check: no leaks
// An async function or a generator that keeps a parameter in a closure and then changes it, never
// started, started or left early (#5686): one without an `await` didn't build, and one dropped
// before it started crashed.
class B {
    v = 1;
}
let fs = [];
async function f(o) {
    fs.push(() => o.v);
    o.v++;
}
async function g(n) {
    fs.push(() => n);
    n++;
    return n;
}
const h = async (n) => {
    fs.push(() => n);
    n += 5;
    return n;
};
class C {
    async m(n) {
        fs.push(() => n);
        n = 9;
    }
}
async function l(n) {
    for (let i = 0; i < 2; i++) {
        fs.push(() => n + i);
        n++;
    }
}
async function t(b) {
    fs.push(() => b.v);
    b.v = 7;
    throw new Error("x");
}
async function changes() {
    await f(new B());
    await g(1);
    await h(1);
    await new C().m(1);
    await l(1);
    try {
        await t(new B());
    }
    catch (e) {
        console.log(String(e));
    }
    console.log(fs.map((x) => x()));
}
function* gen(o, n, s) {
    fs.push(() => o.v + n + s.length);
    o = new B();
    n++;
    s += "x";
    yield n;
    yield o.v;
}
async function* ag(o) {
    fs.push(() => o.v);
    o = new B();
    await null;
    yield o.v;
}
async function waits(o, s) {
    fs.push(() => o.v + s.length);
    s += "q";
    o = new B();
    await null;
}
function never(k) {
    const it = gen(new B(), 1, "abc" + String(k));
    if (k) {
        for (const v of it) {
            console.log(v);
        }
    }
}
function closed() {
    const it = gen(new B(), 1, "abc");
    it.return(undefined);
    console.log(it.next().done);
}
async function unstarted() {
    fs = [];
    never(false);
    never(true);
    closed();
    const a = ag(new B());
    const p = waits(new B(), "s");
    await p;
    const l = [gen(new B(), 2, "z"), gen(new B(), 3, "zz")];
    console.log(l.length);
    for (const v of l[1]) {
        console.log(v);
        break;
    }
    for await (const x of ag(new B())) {
        console.log(x);
    }
    console.log(fs.map((f) => f()));
}
// Generators that never yield.
function* silent(o, n) {
    fs.push(() => o.v + n);
    n++;
    o.v = 5;
}
async function* silentAsync(n) {
    fs.push(() => n);
    n *= 3;
}
async function yieldless() {
    fs = [];
    for (const v of silent(new B(), 1)) {
        console.log(v);
    }
    for await (const v of silentAsync(2)) {
        console.log(v);
    }
    const made = [silent(new B(), 1)];
    const late = silentAsync(4);
    console.log(made.length, fs.map((f) => f()));
}
async function main() {
    await changes();
    await unstarted();
    await yieldless();
}
main();
