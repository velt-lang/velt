// Node twin of key_order_spread_optional.velt.
function mk(k) {
    return k === 0 ? undefined : k === 1 ? {
        w: 1,
        t: 2
    } : {
        t: 2,
        w: 1
    };
}
for (const k of [
    0,
    1,
    2
]){
    const o = mk(k);
    console.log(k, JSON.stringify({
        ...o,
        t: 9
    }), JSON.stringify({
        z: "a",
        ...o
    }), JSON.stringify({
        ...o
    }), JSON.stringify({
        ...o,
        ...mk(2)
    }), JSON.stringify({
        ...mk(k),
        ...o,
        w: 0
    }));
    const r = {
        ...o,
        z: "q"
    };
    console.log(JSON.stringify(r), r);
}
function hs(h) {
    return {
        ...h.o,
        t: 5
    };
}
console.log(JSON.stringify(hs({
    n: 1
})), JSON.stringify(hs({
    n: 1,
    o: {
        w: 1
    }
})), JSON.stringify(hs({
    n: 1,
    o: {
        z: "k",
        w: 1,
        t: 1
    }
})));
function nl(o) {
    return {
        q: 1,
        ...o
    };
}
console.log(JSON.stringify(nl(null)), JSON.stringify(nl({
    w: 3,
    t: 1
})));
const m = new Map();
m.set("a", {
    z: "z",
    t: 1
});
console.log(JSON.stringify({
    ...m.get("a"),
    w: 1
}), JSON.stringify({
    ...m.get("b"),
    w: 1
}));
async function ao(k) {
    return {
        ...await Promise.resolve(mk(k)),
        t: 7
    };
}
console.log(JSON.stringify(await ao(0)), JSON.stringify(await ao(1)));
function gp(p, o) {
    return {
        ...p,
        ...o,
        a: 1
    };
}
console.log(JSON.stringify(gp({
    a: 3
}, {
    w: 1,
    t: 2
})), JSON.stringify(gp({
    b: 3,
    a: 4
}, undefined)));
function* go(o) {
    yield {
        ...o,
        t: 1
    };
    yield {
        ...o ?? {
            z: "d"
        },
        w: 2
    };
}
for (const x of go({
    w: 1
})){
    console.log(JSON.stringify(x));
}
for (const x of go()){
    console.log(JSON.stringify(x));
}
function rq(r) {
    return {
        ...r,
        a: 1
    };
}
console.log(JSON.stringify(rq({
    b: "x",
    a: 2
})), JSON.stringify(rq(undefined)));
const f = (c, r)=>({
        ...c ? r : undefined,
        n: 1
    });
console.log(JSON.stringify(f(true, {
    b: "x",
    a: 2
})), JSON.stringify(f(false, {
    b: "x",
    a: 2
})));
