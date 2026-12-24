const src = (n)=>({
        x: "a" + n,
        d: n,
        y: [
            n,
            n + 1
        ]
    });
const add = (a)=>{
    a.late = 5;
    return 1;
};
const change = (a)=>{
    a.x = "changed";
    a.y.push(9);
    return 2;
};
const drop = (a)=>{
    delete a.x;
    return 3;
};
const field = (t)=>{
    t.d = 77;
    delete t.d;
    return "f";
};
let t = src(1);
console.log({
    ...t,
    w: add(t)
}, t);
console.log({
    ...t,
    w: change(t)
}, t);
console.log({
    ...t,
    w: drop(t)
}, t);
t = src(2);
console.log({
    ...t,
    w: field(t)
}, t);
console.log({
    w: add(t),
    ...t,
    v: drop(t),
    ...t
});
const t3 = src(3);
const made = {
    a: 1,
    ...t,
    b: add(t),
    ...t3,
    c: change(t)
};
console.log(made);
const o = {
    t: src(4),
    list: [
        src(5),
        {
            d: 1
        }
    ]
};
console.log({
    ...o.t,
    z: add(o.t)
}, {
    ...o.list[0],
    z: drop(o.list[0])
}, {
    ...o.list[1],
    z: add(o.list[1])
});
const raw = {
    extra: {
        k: [
            1
        ]
    },
    name: "n1",
    tags: [
        "a"
    ],
    inner: {
        a: 1,
        b: 2
    }
};
const n = raw;
const m = {
    ...n,
    w: add(n)
};
console.log(m, n, m.tags === n.tags, m.inner === n.inner);
const maybe = (x)=>({
        ...x,
        r: x === undefined ? 0 : add(x)
    });
console.log(maybe(undefined), maybe(src(6)));
const { d, ...rest } = {
    ...t,
    e: change(t)
};
console.log(d, rest);
async function later(x) {
    const one = {
        ...x,
        p: await Promise.resolve(add(x)),
        s: drop(x)
    };
    console.log(one, x);
}
const run = ()=>{
    const same = src(8);
    try {
        const got = {
            ...same,
            bad: (()=>{
                add(same);
                throw new Error("no");
            })()
        };
        return String(got.bad);
    } catch (e) {
        return e.message + Object.keys(same).join();
    }
};
console.log(run());
later(src(9));
