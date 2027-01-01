const target = {
    b: 1,
    c: 2,
    "1": 3,
    "0": 4
};
const p = new Proxy(target, {
    ownKeys: ()=>[
            "b",
            "1",
            "c",
            "0"
        ]
});
const text = JSON.stringify({
    p
}, function(k, v) {
    if (k === "b") {
        this["1"] = 30;
        this["0"] = 40;
    }
    return v;
});
console.log(text);
console.log(JSON.stringify(p), JSON.stringify({
    p
}));
const log = [];
const told = new Proxy({
    x: 1,
    y: {
        z: [
            1,
            2
        ]
    },
    gone: undefined
}, {
    get (t, k) {
        log.push(String(k));
        return t[k];
    }
});
console.log(JSON.stringify([
    told,
    5
], (k, v)=>k === "x" ? 10 : v), log.join());
const xs = new Proxy([
    1,
    2,
    3
], {});
console.log(JSON.stringify({
    xs,
    none: new Proxy({}, {}),
    empty: new Proxy([], {})
}, (k, v)=>k === "1" ? undefined : v));
console.log(JSON.stringify(xs, (k, v)=>typeof v === "number" ? v * 2 : v, 1));
const bad = new Proxy({
    a: 1,
    b: 2
}, {
    get (t, k) {
        if (k === "b") {
            throw new RangeError("no b");
        }
        return t[k];
    }
});
try {
    console.log(JSON.stringify({
        bad
    }, (_k, v)=>v));
} catch (e) {
    console.log(e.name, e.message);
}
const round = {};
round.me = new Proxy(round, {});
try {
    console.log(JSON.stringify(round, (_k, v)=>v));
} catch (e) {
    console.log(e instanceof TypeError);
}
