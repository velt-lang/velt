class Missing extends Error {
    key;
    constructor(key){
        super("no " + key);
        this.key = key;
    }
}
function find(key) {
    if (key === "") {
        throw new Missing("key");
    }
    if (key.length > 3) {
        throw new RangeError("too long: " + key);
    }
    return key.length;
}
const lookup = find;
async function show(name, key, load) {
    if (load === null) {
        console.log(name, "nothing");
        return;
    }
    try {
        console.log(name, "loaded", await load(key));
    } catch (e) {
        console.log(name, e instanceof Missing ? "missing " + e.key : e.name, e.message);
    }
}
async function use(fetch, wanted) {
    await show("arrow", wanted ?? "", (key)=>fetch(key));
    await show("chosen", "", wanted === null ? null : ()=>fetch(wanted));
}
async function main() {
    const fetch = async (key)=>lookup(key);
    await use(fetch, "abc");
    await use(fetch, "abcd");
    await use(fetch, null);
    const own = fetch("abcde");
    try {
        await own;
    } catch (e) {
        console.log("own", e.message);
    }
    try {
        lookup("");
    } catch (e) {
        console.log("direct", e.message);
    }
}
await main();
