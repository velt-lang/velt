class Item {
    id = 1;
}
function boom(n) {
    if (n > 1) {
        throw new RangeError("too many: " + n);
    }
    return "n" + n;
}
const call = boom;
function plain() {
    const parts = [
        "a",
        [
            "b"
        ],
        true
    ];
    return parts;
}
function calls(n) {
    const parts = [
        call(n),
        "x"
    ];
    return parts;
}
async function later(n) {
    await Promise.resolve();
    return call(n);
}
function given(from) {
    return from;
}
async function show(name, slots) {
    console.log(name, slots.plain());
    for (const n of [
        1,
        2
    ]){
        try {
            console.log(name, slots.calls(n));
        } catch (e) {
            console.log(name, "caught", e.message);
        }
        try {
            console.log(name, await slots.later(n));
        } catch (e) {
            console.log(name, "caught later", e.message);
        }
    }
}
async function main() {
    const held = {
        plain,
        calls,
        later
    };
    await show("cast", held);
    await show("given", given(held));
    const one = calls;
    const direct = one;
    try {
        console.log("direct", direct(1), direct(2));
    } catch (e) {
        console.log("direct caught", e.message);
    }
    const again = given(held);
    await show("again", again);
    const proxy = new Proxy({}, {
        get: (_, key)=>held[key]
    });
    await show("proxy", proxy);
    await show("given proxy", given(proxy));
}
await main();
