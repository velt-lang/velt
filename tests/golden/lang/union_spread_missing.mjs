function plain(u) {
    return {
        ...u
    };
}
function more(u) {
    return {
        z: 0,
        ...u,
        c: 1
    };
}
console.log(plain({
    a: 1
}), plain(undefined), plain({
    b: "x"
}));
console.log(more({
    a: 1
}), more(null), more(), more({
    b: "y",
    o: 2
}), JSON.stringify(more({
    b: "z"
})));
const m = new Map([
    [
        "k",
        {
            a: 5
        }
    ],
    [
        "l",
        {
            b: "q"
        }
    ]
]);
console.log({
    ...m.get("k")
}, {
    ...m.get("no")
}, {
    ...m.get("l"),
    n: 2
});
const xs = [
    {
        a: 1
    },
    {
        b: "z"
    }
];
console.log({
    ...xs.find((x)=>"b" in x)
}, {
    ...xs.find(()=>false)
});
let order = "";
const note = (x)=>{
    order += x;
    return x;
};
const next = ()=>{
    order += "u";
    return order.length > 1 ? undefined : {
        a: order.length
    };
};
console.log({
    ...next(),
    p: note("p")
}, {
    ...next(),
    p: note("q")
}, order);
let st = null;
const set = (p)=>{
    st = p === null ? null : {
        ...p
    };
};
set({
    kind: "t",
    w: [
        "q"
    ]
});
console.log(st, {
    ...st
});
set(null);
console.log(st, {
    ...st
});
class Holder {
    s;
    copy() {
        return {
            id: 1,
            ...this.s
        };
    }
}
const h = new Holder();
console.log(h.copy());
h.s = {
    kind: "s",
    v: 2
};
console.log(h.copy(), h.s);
async function later(id) {
    await Promise.resolve();
    return id > 0 ? {
        a: id
    } : undefined;
}
console.log({
    ...await later(1)
}, {
    ...await later(0),
    z: 1
});
