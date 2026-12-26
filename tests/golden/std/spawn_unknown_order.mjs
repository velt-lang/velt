const spawn = (p) => p;
const log = [];
function note(what, v) {
    log.push(what);
    return v;
}
function show(what) {
    console.log(what, log.join(" "));
    log.length = 0;
}
async function later(xs) {
    log.push("later");
    await null;
    return xs.length;
}
class Plain {
    go(a, b, c) {
        log.push(`plain${a.n}${b}${c.length}`);
        return later(c);
    }
}
class Sub extends Plain {
    go(a, b, c) {
        log.push(`sub${a.n}${b}${c.length}`);
        return later([
            a
        ]);
    }
}
class Async {
    async go(a, b, c) {
        await null;
        return a.n * 100 + b.length * 10 + c.length;
    }
}
async function method(what, g) {
    const r = await spawn(note("on", g).go(note("a", {
        n: 1
    }), note("b", "x"), note("c", [
        {
            n: 2
        },
        {
            n: 3
        }
    ])));
    log.push(`${r}`);
    show(what);
}
async function base(what, g) {
    const r = await spawn(note("on", g).go(note("a", {
        n: 1
    }), note("b", "x"), note("c", [])));
    log.push(`${r}`);
    show(what);
}
async function value(what, f) {
    const one = {
        n: 1
    };
    const r = await spawn(note("f", f)(note("a", one), note("b", [
        one,
        one
    ])));
    log.push(`${r}`);
    show(what);
}
async function main() {
    await method("interface", new Plain());
    await method("interface, async", new Async());
    await base("class", new Plain());
    await base("subclass", new Sub());
    await value("value", (a, b)=>{
        log.push(`f${a.n}${b.length}`);
        return later(b);
    });
    await value("value, async", async (a, b)=>a.n * 10 + b.length);
    const fails = (a)=>{
        log.push("fails");
        throw new Error(`${a.n}`);
    };
    try {
        await value("never", fails);
    } catch (e) {
        show(`throws ${e.message}`);
    }
}
await main();
