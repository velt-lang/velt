// Node twin of frozen_reuse_loop_closure.velt (#3513): prints frozen_reuse_loop_closure.out.
"use strict";
// A loop of `push` whose second iteration freezes the array through a closure (#3513, velt_opt
// frozen_tests.rs and frozen_reuse.rs): a call through a function value may freeze, so the
// tests stay in the loop, and the push after the freeze ends the program with Node's
// `TypeError`.
function f(xs, fz) {
    xs.push(0);
    for (let i = 0; i < 4; i++) {
        xs.push(i);
        console.log("pushed", i);
        if (i === 1) {
            fz();
        }
    }
}
const a = [];
f(a, () => {
    Object.freeze(a);
});
