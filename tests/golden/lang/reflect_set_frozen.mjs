const text = (e)=>e instanceof TypeError ? e.message : "no TypeError";
const frozen = {
    x: 1,
    list: [
        1
    ]
};
const open = {
    x: 1,
    list: [
        1
    ]
};
const tag = Symbol("tag");
function direct() {
    Object.freeze(frozen);
    console.log(Reflect.set(frozen, "x", 2), Reflect.set(open, "x", 2));
    console.log(Reflect.set(frozen, "name", "n" + 1), Reflect.set(open, "name", "n" + 1));
    console.log(Reflect.set(frozen, "list", [
        2,
        3
    ]), Reflect.set(open, "list", [
        2,
        3
    ]));
    console.log(Reflect.set(frozen, "other", 1), Reflect.set(frozen, "toString", 1));
    console.log(Reflect.set(frozen, 7, 1), Reflect.set(frozen, tag, 1));
    console.log(Reflect.defineProperty(frozen, "x", {
        value: 5
    }));
    console.log(frozen, open);
}
function dynamic(o) {
    try {
        o.x = 9;
    } catch (e) {
        console.log(text(e));
    }
    try {
        o.name = "added";
    } catch (e) {
        console.log(text(e));
    }
    try {
        o["oth" + "er"] = 1;
    } catch (e) {
        console.log(text(e));
    }
    try {
        o[7] = 1;
    } catch (e) {
        console.log(text(e));
    }
}
function trapped() {
    const p = new Proxy(frozen, {
        set (target, key, value) {
            const done = Reflect.set(target, key, value);
            console.log("set", key, done);
            return done;
        }
    });
    for(let i = 0; i < 2; i++){
        try {
            p.x = 7 + i;
            console.log("written");
        } catch (e) {
            console.log(text(e));
        }
    }
    console.log(Reflect.set(p, "x", 3), p.x);
}
function untrapped() {
    const p = new Proxy(new Proxy(frozen, {}), {});
    console.log(Reflect.set(p, "x", 3), Reflect.set(p, "name", "q"));
    try {
        p.x = 7;
    } catch (e) {
        console.log(text(e));
    }
    const a = p;
    try {
        a[tag] = 7;
    } catch (e) {
        console.log(text(e));
    }
    dynamic(a);
    const q = new Proxy(open, {});
    q.x = 8;
    console.log(Reflect.set(q, "name", "q"), open);
}
direct();
dynamic(frozen);
trapped();
untrapped();
console.log(frozen);
