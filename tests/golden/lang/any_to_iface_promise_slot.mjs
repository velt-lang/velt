"use strict";
function make(load) {
    const done = load().then((v) => {
        console.log("loaded", v);
    });
    return { run: () => done };
}
async function main() {
    const plain = { refresh: () => Promise.resolve(1) };
    console.log(await plain.refresh());
    const written = {
        async refresh() {
            return 2;
        },
    };
    console.log(await written.refresh());
    const held = make(async () => "x");
    await held.run();
    const rejects = {
        async run() {
            throw new RangeError("no");
        },
    };
    try {
        await rejects.run();
    }
    catch (e) {
        console.log("caught", String(e));
    }
}
main().then(() => console.log("end"));
