const spawn = (p) => p;
async function list() {
    await Promise.resolve();
    const items = [];
    const add = async ()=>{
        items.push(1);
        return items.length;
    };
    throw {
        a: add,
        b: add,
        items
    };
}
async function variable() {
    await Promise.resolve();
    let n = 0;
    const one = async ()=>{
        n++;
        return n;
    };
    const ten = async ()=>{
        n += 10;
        return n;
    };
    throw {
        a: one,
        b: one,
        c: ten,
        d: ten
    };
}
async function object() {
    await Promise.resolve();
    const s = {
        n: 0
    };
    const one = async ()=>{
        s.n++;
        return s.n;
    };
    const ten = async ()=>{
        s.n += 10;
        return s.n;
    };
    throw {
        a: one,
        b: one,
        c: ten,
        d: ten
    };
}
async function nested() {
    await Promise.resolve();
    let n = 0;
    const inner = async ()=>{
        n++;
        return n;
    };
    const outer = async ()=>{
        await inner();
        n += 5;
        return n;
    };
    throw {
        outer,
        again: outer,
        inner
    };
}
async function plain() {
    await Promise.resolve();
    let n = 0;
    const bump = ()=>{
        n++;
    };
    const f = async ()=>{
        bump();
        return n;
    };
    const g = async ()=>{
        bump();
        bump();
        return n;
    };
    throw {
        f,
        f2: f,
        g,
        g2: g
    };
}
async function shadowed() {
    await Promise.resolve();
    let n = 1;
    {
        let n = 5;
        const f = async ()=>{
            n++;
            return n;
        };
        const get = async ()=>n;
        throw {
            f,
            f2: f,
            get
        };
    }
}
async function main() {
    try {
        await spawn(list());
    } catch (e) {
        const x = e;
        console.log(await x.a(), await x.b(), x.items.length);
    }
    try {
        await spawn(variable());
    } catch (e) {
        const x = e;
        console.log(await x.a(), await x.b(), await x.c(), await x.d());
    }
    try {
        await spawn(object());
    } catch (e) {
        const x = e;
        console.log(await x.a(), await x.b(), await x.c(), await x.d());
    }
    try {
        await spawn(nested());
    } catch (e) {
        const x = e;
        console.log(await x.outer(), await x.again(), await x.inner());
    }
    try {
        await spawn(plain());
    } catch (e) {
        const x = e;
        console.log(await x.f(), await x.f2(), await x.g(), await x.g2());
    }
    try {
        await spawn(shadowed());
    } catch (e) {
        const x = e;
        console.log(await x.f(), await x.f2(), await x.get());
    }
}
main();
