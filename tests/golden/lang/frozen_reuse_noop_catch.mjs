// Node twin of frozen_reuse_noop_catch.velt (#3513): prints frozen_reuse_noop_catch.out.
"use strict";
// A write of a frozen array that writes nothing (`copyWithin(0, 0, 0)`: the hook returns), then
// writes that throw, each caught by a `try` of the same function (#3513, velt_opt
// frozen_reuse.rs): the first test's error path reaches the later writes, so they keep their
// own error branches.
function f(xs, tag) {
    try {
        xs.copyWithin(0, 0, 0);
        xs[0] = 7;
    }
    catch (e) {
        console.log(tag, "caught", e.message);
    }
    try {
        xs.unshift(1);
    }
    catch (e) {
        console.log(tag, "caught 2", e.message);
    }
    console.log(tag, xs.length);
}
const a = [5];
const b = [5];
if (Math.random() < 2) {
    Object.freeze(a);
}
f(b, "b");
f(a, "a");
