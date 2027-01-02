// The same program for Node 22, which has no `using`: each is written out.
class Own {
    items = [
        1
    ];
    n = 0;
    closed = 0;
    [Symbol.dispose]() {
        this.items.push(9);
        this.closed += 1;
    }
}
class Sub extends Own {
    extra = 1;
}
class Later {
    closed = 0;
    async [Symbol.asyncDispose]() {
        await Promise.resolve();
        this.closed += 1;
    }
}
class Box {
    own = new Own();
    maybe = null;
}
function show(name, o) {
    console.log(name, o.items.join(), o.n, o.closed);
}
function local() {
    const p = new Own();
    {
        const q = p;
        try {
            q.items.push(2);
            q.n = 3;
            show("in the block", p);
        } finally{
            q[Symbol.dispose]();
        }
    }
    show("local", p);
    p.n = 7;
    p.items.push(4);
    show("used after", p);
}
function parameter(o) {
    const x = o;
    try {
        x.n++;
    } finally{
        x[Symbol.dispose]();
    }
}
function field(b) {
    const x = b.own;
    try {
        const none = b.maybe;
        try {
            x.n = 5;
        } finally{
            none?.[Symbol.dispose]();
        }
    } finally{
        x[Symbol.dispose]();
    }
}
function element(list) {
    const x = list[1];
    try {
        return x.n + list.length;
    } finally{
        x[Symbol.dispose]();
    }
}
function thrown(o) {
    try {
        const x = o;
        try {
            x.n = 8;
            throw new Error("in the block");
        } finally{
            x[Symbol.dispose]();
        }
    } catch (e) {
        console.log(e.message, o.closed);
    }
}
function twice(o) {
    const a = o;
    try {
        const b = a;
        try {} finally{
            b[Symbol.dispose]();
        }
    } finally{
        a[Symbol.dispose]();
    }
}
function base(s) {
    const x = s;
    x[Symbol.dispose]();
}
function* steps(o) {
    const x = o;
    try {
        yield 1;
        x.n = 6;
        yield 2;
    } finally{
        x[Symbol.dispose]();
    }
}
function captured(o) {
    const x = o;
    try {
        return ()=>o.closed;
    } finally{
        x[Symbol.dispose]();
    }
}
async function waits(o) {
    const x = o;
    try {
        await Promise.resolve();
        x.n = 4;
    } finally{
        x[Symbol.dispose]();
    }
}
async function later(o) {
    await o[Symbol.asyncDispose]();
}
Symbol.asyncDispose ??= Symbol.for('ad');
async function main() {
    local();
    const o = new Own();
    parameter(o);
    show("parameter", o);
    const b = new Box();
    field(b);
    show("field", b.own);
    const list = [
        new Own(),
        new Own()
    ];
    console.log(element(list));
    show("element", list[1]);
    show("its neighbour", list[0]);
    const t = new Own();
    thrown(t);
    show("thrown", t);
    const w = new Own();
    twice(w);
    show("twice", w);
    const s = new Sub();
    base(s);
    show("base", s);
    const g = new Own();
    for (const i of steps(g)){
        console.log("step", i, g.closed);
    }
    show("generator", g);
    const c = new Own();
    console.log("captured", captured(c)());
    const a = new Own();
    await waits(a);
    show("async", a);
    const l = new Later();
    await later(l);
    console.log("await using", l.closed);
}
await main();
