const r = new Proxy({ a: 1 }, {
    set(t, k, v) {
        if (v > 5) {
            throw new RangeError("no");
        }
        return false;
    },
});
const show = (e) => console.log("rejected", String(e));
await new Promise((resolve) => {
    [1].forEach((x) => {
        r.a = x;
    });
    resolve();
}).catch(show);
await new Promise((resolve) => {
    const f = () => {
        r.a = 1;
    };
    f();
    resolve();
}).catch(show);
await new Promise((resolve, reject) => {
    const f = () => {
        r.a = 9;
    };
    const g = () => f();
    g();
    resolve(1);
}).then((x) => console.log(x), show);
const kept = [];
await new Promise((resolve) => {
    kept.push(() => {
        console.log("later");
    });
    const safe = () => {
        try {
            r.a = 9;
        }
        catch (e) {
            console.log("inside", String(e));
        }
    };
    safe();
    resolve();
}).then(() => console.log("done"));
kept[0]();
async function work(n) {
    return await new Promise((resolve) => {
        const w = (v) => {
            r.b = v;
            return v;
        };
        resolve(w(n));
    });
}
try {
    await work(2);
}
catch (e) {
    show(e);
}
