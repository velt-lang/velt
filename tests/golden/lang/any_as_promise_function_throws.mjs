// Node twin of any_as_promise_function_throws.velt.
async function load(k) {
    if (k == "") {
        throw new TypeError("empty");
    }
    return k.length;
}
function atCall(k) {
    throw new TypeError("sync " + k);
}
async function use(f, k) {
    try {
        return await f(k);
    } catch (e) {
        console.log(e.message, e instanceof TypeError);
        return -1;
    }
}
async function main() {
    const held = load;
    const f = held;
    console.log(await f("abc"), await use(f, ""));
    const other = atCall;
    console.log(await use(other, "k"), await use(other, "l"));
}
main();
