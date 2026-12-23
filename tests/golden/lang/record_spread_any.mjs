const r = {
    a: 1,
    b: 2
};
const log = [];
const p = new Proxy(r, {
    get (t, k, receiver) {
        log.push("get " + String(k));
        return Reflect.get(t, k, receiver);
    },
    ownKeys (t) {
        log.push("ownKeys");
        return Reflect.ownKeys(t);
    }
});
const s = {
    z: 0,
    ...p,
    b: 3
};
console.log(s, log.join());
s.a = 10;
console.log(r.a, s.a);
const data = {
    x: 5,
    y: 6
};
const c = {
    ...data
};
c.x = 7;
console.log(c, data.x);
const merged = {
    ...c,
    ...data,
    w: 1
};
console.log(merged, Object.keys({
    ...data,
    ...c
}).join());
const none = undefined;
const empty = {
    ...none,
    only: 1
};
console.log(empty);
const names = {
    first: "a",
    second: "b"
};
const texts = {
    ...names
};
console.log(texts.first + texts.second);
const lists = {
    ...{
        l: [
            1,
            2
        ]
    }
};
lists.l.push(3);
console.log(lists);
const flags = {
    ...{
        f: "on"
    }
};
console.log(flags.f === "on");
