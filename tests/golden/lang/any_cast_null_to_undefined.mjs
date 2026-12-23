class Box {
    x = 1;
}
function owners(leaf) {
    const names = [];
    let owner = leaf;
    while(owner){
        names.push(owner.name);
        owner = owner.parent;
    }
    return `${names.join(" < ")} (${owner === null ? "null" : "not null"}, ${typeof owner})`;
}
console.log(owners({
    name: "a",
    parent: {
        name: "b",
        parent: {
            name: "c",
            parent: null
        }
    }
}));
console.log(owners({
    name: "a",
    parent: {
        name: "b"
    }
}), owners(null), owners(undefined));
function show(x) {
    return x == null ? "nothing" : `id ${x.id}`;
}
function optional(x) {
    return x == null ? "nothing" : `id ${x.id}`;
}
function variable(held) {
    const v = held.v;
    console.log(v ? "truthy" : "falsy", !v, v == null, v === null, v === undefined);
    console.log(v !== null, v !== undefined, typeof v, typeof v === "object", typeof v === "undefined");
    console.log(v?.id, (v ?? {
        id: 7
    }).id, (v || {
        id: 8
    }).id, show(v), optional(v));
    console.log(v, `${v}`, String(v), "+" + v);
    const a = v;
    const copy = v;
    const inner = ()=>[
            copy === null,
            v === null,
            typeof copy
        ].join(" ");
    console.log(a === null, a === undefined, inner());
    if (v !== undefined && v !== null) {
        console.log("id", v.id);
    }
    if (v === undefined) {
        console.log("left out");
    }
    const field = {
        n: held.v
    };
    const list = [
        held.v
    ];
    console.log(show(field.n), show(list[0]), show(held.v));
}
variable({
    v: null
});
variable({});
variable({
    v: {
        id: 3
    }
});
function direct(held) {
    console.log(held.v === null, typeof held.v);
    console.log(held.v, `${held.v}`);
    console.log(String(held.v), "+" + held.v);
    console.log(held.v?.id, held.v ?? "none");
}
direct({
    v: null
});
direct({});
function assigned(held) {
    let m = held.v;
    console.log(m === null);
    m = 4;
    console.log(m === null, m);
    m = undefined;
    console.log(m === null, m === undefined, typeof m);
    m = held.v;
    console.log(m === null, m);
    const set = ()=>{
        m = 2;
    };
    set();
    console.log(m === null, m);
    for (const h of [
        held,
        {
            v: 1
        },
        {}
    ]){
        const x = h.v;
        console.log(x === null, x);
    }
}
assigned({
    v: null
});
function filled(held) {
    let v = held.v;
    let w = held.w;
    let x = held.v;
    v ??= 3;
    w ||= "w";
    x &&= 4;
    console.log(v === null, v, w === null, w, x === null, x);
}
filled({
    v: null,
    w: null
});
filled({});
filled({
    v: 1
});
function same(h, o) {
    const v = h.v;
    const w = h.w;
    console.log(v === w, v !== w, v === o, o === v, h.v === o, v === h.v);
}
const node = {
    id: 1
};
same({
    v: null
}, undefined);
same({
    v: null,
    w: null
}, undefined);
same({
    v: node,
    w: node
}, node);
same({}, node);
let calls = 0;
function once() {
    calls++;
    return null;
}
function evaluated() {
    const v = once();
    console.log(v === null, once(), calls);
}
evaluated();
function kinds(h) {
    const b = h.b;
    const g = h.g;
    const l = h.l;
    console.log(b === null, b?.x, g === null, typeof g, g?.(), l === null, l?.length);
}
kinds({
    b: null,
    g: null,
    l: null
});
kinds({
    b: new Box(),
    g: ()=>4,
    l: [
        1,
        2
    ]
});
async function later(h) {
    const v = h.v;
    await null;
    console.log(v === null, v);
}
function* each(h) {
    const v = h.v;
    yield v === null;
    yield v === undefined;
}
console.log([
    ...each({
        v: null
    })
]);
await later({
    v: null
});
