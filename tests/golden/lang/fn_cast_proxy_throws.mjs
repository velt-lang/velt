const src = {
    load (x) {
        if (x === "bad") {
            throw new RangeError("bad");
        }
        return 1;
    }
};
let state = "ok";
const props = new Proxy({
    base: 1
}, {
    get (t, k) {
        return src.load(state) + t.base;
    }
});
function start(f, key) {
    return f(key, {});
}
function useData(fetcher, key) {
    return start(fetcher, key);
}
function load(arg, ctx) {
    return Promise.resolve(props.base);
}
async function main() {
    console.log(await useData(load, "x"));
    state = "bad";
    try {
        console.log(await useData(load, "bad"));
    } catch (e) {
        console.log("caught", e.message);
    }
}
main();
