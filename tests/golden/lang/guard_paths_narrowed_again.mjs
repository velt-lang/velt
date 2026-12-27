function isMsg(x) {
    return x === null || typeof x === "object" && "kind" in x;
}
function same(x) {
    if (!isMsg(x)) {
        return "no";
    }
    if (!x) {
        return "null";
    }
    if (x.kind === "a") {
        x.v += 1;
        const y = x;
        y.v *= 10;
        return String(x.v) + (x === y);
    }
    x.s += "!";
    return x.s;
}
const o = {
    kind: "a",
    v: 1,
    extra: 5
};
console.log(same(o), JSON.stringify(o), same({
    kind: "b",
    s: "z"
}), same(null), same(3));
async function later(x) {
    if (!isMsg(x) || x === null) {
        return "none";
    }
    await Promise.resolve();
    if (x.kind === "b") {
        await Promise.resolve();
        return x.s;
    }
    return "v" + x.v;
}
later({
    kind: "b",
    s: "late"
}).then((t)=>console.log(t));
later({
    kind: "a",
    v: 4
}).then((t)=>console.log(t));
function* gen(x) {
    if (isMsg(x) && x !== null && x.kind === "a") {
        yield x.v;
        yield x.v + 1;
    }
}
console.log([
    ...gen({
        kind: "a",
        v: 8
    })
], [
    ...gen(null)
]);
function meet(x, c) {
    if (!isMsg(x)) {
        return "no";
    }
    if (c) {
        if (x === null) {
            return "early";
        }
    } else {
        if (x === null) {
            return "early2";
        }
    }
    return x.kind;
}
console.log(meet({
    kind: "a",
    v: 1
}, true), meet({
    kind: "a",
    v: 1
}, false), meet(null, true));
let w = {
    kind: "a",
    v: 1
};
if (isMsg(w)) {
    while(w !== null){
        console.log(w.kind);
        w = null;
        break;
    }
}
console.log(w);
try {
    if (isMsg(w) && w === null) {
        throw new Error("n");
    }
} catch (e) {
    console.log(e.message);
}
function path(e) {
    if (!isMsg(e.body) || e.body === null) {
        return "no";
    }
    if (e.body.kind === "a") {
        return "a" + e.body.v;
    }
    return e.body.s;
}
function pathSw(e) {
    if (isMsg(e.body) && e.body !== null) {
        switch(e.body.kind){
            case "a":
                return "a" + e.body.v;
            case "b":
                return "b" + e.body.s;
        }
    }
    return "no";
}
for (const b of [
    {
        kind: "a",
        v: 1
    },
    {
        kind: "b",
        s: "q"
    },
    1
]){
    console.log(path({
        body: b,
        tag: "t"
    }), pathSw({
        body: b,
        tag: "t"
    }));
}
const box = {
    m: {
        kind: "a",
        v: 1
    }
};
if (isMsg(box.m) && box.m !== null && box.m.kind === "a") {
    box.m = {
        kind: "b",
        s: "new"
    };
    if (isMsg(box.m) && box.m !== null && box.m.kind === "b") {
        console.log(box.m.s);
    }
}
