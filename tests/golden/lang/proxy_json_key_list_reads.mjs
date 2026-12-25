// `JSON.stringify(proxy, keys)` reads the listed members and asks the proxy for no keys or
// descriptors (#6085): held as `any`, as a `Record`, nested, in an array, and with keys it lacks.
// Same output as Node.
const log = [];
const traps = {
    ownKeys(t) {
        log.push("ownKeys");
        return Reflect.ownKeys(t);
    },
    getOwnPropertyDescriptor(t, k) {
        log.push("desc " + String(k));
        return Reflect.getOwnPropertyDescriptor(t, k);
    },
    get(t, k) {
        log.push("get " + String(k));
        return t[k];
    },
};
function show(s) {
    console.log(s, "|", log.join(", "));
    log.length = 0;
}
const p = new Proxy({ a: 1, b: 2, c: 3 }, traps);
show(JSON.stringify(p, ["a", "b"]));
show(JSON.stringify(p, ["c", "a", "c"]));
show(JSON.stringify(p, ["x", "b"]));
show(JSON.stringify(p, []));
show(JSON.stringify(p));
const deep = new Proxy({ a: { b: 1, z: 2 }, b: 5 }, traps);
show(JSON.stringify(deep, ["b", "a"]));
const inner = { a: p, d: [p] };
show(JSON.stringify(inner, ["d", "a"]));
const arr = new Proxy([p, 4], traps);
show(JSON.stringify(arr, ["b"]));
const rec = new Proxy({ a: 1, b: 2 }, traps);
show(JSON.stringify(rec, ["b"]));
const bad = new Proxy({ a: 1 }, {
    ownKeys(t) {
        throw new Error("keys");
    },
});
console.log(JSON.stringify(bad, ["a"]));
try {
    console.log(JSON.stringify(bad));
}
catch (e) {
    console.log(e.message);
}
const nest = new Proxy({ a: 1, b: 2 }, {
    get(t, k) {
        log.push(JSON.stringify({ z: 1, a: 2 }));
        return t[k];
    },
});
show(JSON.stringify(nest, ["b"]));
show(JSON.stringify(nest, ["b"]));
const holder = { r: rec, n: 1 };
show(JSON.stringify(holder, ["r", "a"]));
