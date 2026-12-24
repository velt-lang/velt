const throws = new Proxy({ a: 1 }, {
    get(t, k) {
        if (k === "bad") {
            throw new TypeError("get " + k);
        }
        return t[k];
    },
    set(t, k, v) {
        throw new RangeError("set " + k);
    },
});
const refuses = new Proxy({ a: 1 }, {
    set(t, k, v) {
        return false;
    },
});
const typed = new Proxy({ n: 1 }, {
    set(t, k, v) {
        throw new RangeError("typed " + k);
    },
});
function write(r) {
    r.a = 2;
}
async function main() {
    const says = (e) => console.log(String(e));
    await new Promise((resolve) => {
        throws.a = 2;
        resolve();
    }).catch(says);
    await new Promise((resolve) => {
        resolve(throws.bad);
    }).then((n) => console.log(n), says);
    await new Promise((resolve) => {
        refuses.a = 2;
        resolve();
    }).catch(says);
    await new Promise((resolve) => {
        typed.n = 2;
        resolve();
    }).catch(says);
    await new Promise((resolve) => {
        write(throws);
        resolve();
    }).catch(says);
    await new Promise((resolve) => {
        resolve();
        throws.a = 3;
    }).then(() => console.log("resolved first"));
    await new Promise((resolve) => {
        try {
            throws.a = 2;
        }
        catch (e) {
            console.log("caught", String(e));
        }
        resolve();
    });
    try {
        await new Promise((resolve) => {
            throws.a = 2;
            resolve();
        });
    }
    catch (e) {
        console.log("awaited", e instanceof RangeError);
    }
}
main();
