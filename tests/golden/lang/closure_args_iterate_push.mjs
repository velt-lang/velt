// The Node twin of tests/golden/lang/closure_args_iterate_push.velt (the same program without its
// types).
"use strict";
// One closure walks an object's array while it calls a function that makes the other closure,
// given to the same call, push to that array (#4967): the walk sees the new elements as JS's
// array iterator does, and nothing is read through a stale buffer.
class Bag {
    items = [1, 2];
}
function both(walk, add) {
    return walk(add);
}
function main() {
    const bag = new Bag();
    const seen = both((during) => {
        const out = [];
        for (const x of bag.items) {
            out.push(x);
            during();
        }
        return out.join(",");
    }, () => {
        if (bag.items.length < 6) {
            bag.items.push(bag.items.length + 1);
        }
    });
    console.log(seen, bag.items.length);
    // An array captured itself: one closure sums it, the other grows it.
    const xs = [10, 20];
    const sum = both((during) => {
        let s = 0;
        for (let i = 0; i < xs.length; i++) {
            s += xs[i];
            during();
        }
        return `${s}`;
    }, () => {
        if (xs.length < 4) {
            xs.push(xs.length * 100);
        }
    });
    console.log(sum, xs);
}
main();
