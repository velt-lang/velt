// Node twin of fn_given_twice_task.velt: prints fn_given_twice_task.out.
const spawn = (task) => task;
async function same(f, g) {
    return f === g;
}
async function same2(f, g) {
    return `${f === g} ${f() + g()}`;
}
async function same3(o) {
    return `${o.f === o.g} ${o.f()}`;
}
const o = {
    k: 1
};
async function inner() {
    const f = ()=>o.k;
    f.tag = {
        a: 1
    };
    console.log(await spawn(same(f, f)));
    const g = ()=>7;
    g.tag = {
        a: 1
    };
    console.log(await spawn(same(g, g)));
    const h = ()=>7;
    console.log(await spawn(same2(h, h)), await spawn(same3({
        f: h,
        g: h
    })));
    const m = {
        v: 2
    };
    const i = ()=>m.v;
    console.log(await spawn(same2(i, i)), await spawn(same3({
        f: i,
        g: i
    })));
}
await inner();
