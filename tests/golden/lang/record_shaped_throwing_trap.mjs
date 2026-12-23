const bad = new Proxy({
    a: 1
}, {
    get (t, k) {
        if (k === "bad") throw new Error("get " + k);
        return t[k];
    },
    set (t, k, v) {
        if (k === "bad") throw new Error("set " + k);
        t[k] = v;
        return true;
    },
    has (t, k) {
        if (k === "bad") throw new Error("has " + k);
        return k in t;
    },
    deleteProperty (t, k) {
        if (k === "bad") throw new Error("delete " + k);
        delete t[k];
        return true;
    }
});
function get(r, k) {
    try {
        return String(r[k]);
    } catch (e) {
        return e.message;
    }
}
function set(r, k, v) {
    try {
        r[k] = v;
        return String(r["a"]);
    } catch (e) {
        return e.message;
    }
}
function has(r, k) {
    try {
        return String(k in r);
    } catch (e) {
        return e.message;
    }
}
function remove(r, k) {
    try {
        delete r[k];
        return Object.keys(r).join();
    } catch (e) {
        return e.message;
    }
}
function main() {
    const literal = {
        a: "own",
        b: {
            deep: [
                1,
                2
            ]
        },
        bad: "a plain key"
    };
    const view = bad;
    for (const r of [
        literal,
        view
    ]){
        console.log(get(r, "a"), get(r, "bad"), get(r, "none"));
        console.log(has(r, "a"), has(r, "bad"), has(r, "none"));
        console.log(set(r, "a", "written"), set(r, "bad", 2), set(r, "c", 3));
        console.log(remove(r, "bad"), remove(r, "c"));
    }
    const shaped = {
        a: 1,
        b: "two"
    };
    console.log(get(shaped, "b"), has(shaped, "b"), JSON.stringify(shaped));
}
main();
