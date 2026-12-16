// The Node twin of tests/golden/lang/closure_args_async_interleave.velt (the same program without its
// types).
"use strict";
// Two async closures given to one call capture the same object; the callee runs them at once
// (`Promise.all`), so they interleave at their awaits: one walks the object's array, awaiting
// after each element, while the other pushes to it (#4967). The order is JS's.
class Log {
    items = ["a"];
}
async function both(walk, add) {
    const [seen, _] = await Promise.all([walk(), add()]);
    return seen;
}
async function main() {
    const log = new Log();
    const seen = await both(async () => {
        const out = [];
        for (const x of log.items) {
            out.push(x);
            await Promise.resolve(0);
        }
        return out.join("");
    }, async () => {
        await Promise.resolve(0);
        log.items.push("b");
        await Promise.resolve(0);
        log.items.push("c");
    });
    console.log(seen, log.items.join(""));
}
main();
