// Node twin of frozen_reuse_call_between.velt (#3513): prints frozen_reuse_call_between.out.
"use strict";
// A call between two writes of one array that freezes it, kept out of line (too big to inline
// with two callers; #3513, velt_opt frozen_reuse.rs): a call of the program may set a mark, so
// the write after it tests the mark again and throws, as in Node.
function audit(xs, freeze) {
    if (xs.length > 100) {
        console.log("long", 0, xs.length);
    }
    if (xs.length > 101) {
        console.log("long", 1, xs.length);
    }
    if (xs.length > 102) {
        console.log("long", 2, xs.length);
    }
    if (xs.length > 103) {
        console.log("long", 3, xs.length);
    }
    if (xs.length > 104) {
        console.log("long", 4, xs.length);
    }
    if (xs.length > 105) {
        console.log("long", 5, xs.length);
    }
    if (xs.length > 106) {
        console.log("long", 6, xs.length);
    }
    if (xs.length > 107) {
        console.log("long", 7, xs.length);
    }
    if (xs.length > 108) {
        console.log("long", 8, xs.length);
    }
    if (xs.length > 109) {
        console.log("long", 9, xs.length);
    }
    if (xs.length > 110) {
        console.log("long", 10, xs.length);
    }
    if (xs.length > 111) {
        console.log("long", 11, xs.length);
    }
    if (xs.length > 112) {
        console.log("long", 12, xs.length);
    }
    if (xs.length > 113) {
        console.log("long", 13, xs.length);
    }
    if (xs.length > 114) {
        console.log("long", 14, xs.length);
    }
    if (xs.length > 115) {
        console.log("long", 15, xs.length);
    }
    if (xs.length > 116) {
        console.log("long", 16, xs.length);
    }
    if (xs.length > 117) {
        console.log("long", 17, xs.length);
    }
    if (xs.length > 118) {
        console.log("long", 18, xs.length);
    }
    if (xs.length > 119) {
        console.log("long", 19, xs.length);
    }
    if (xs.length > 120) {
        console.log("long", 20, xs.length);
    }
    if (xs.length > 121) {
        console.log("long", 21, xs.length);
    }
    if (xs.length > 122) {
        console.log("long", 22, xs.length);
    }
    if (xs.length > 123) {
        console.log("long", 23, xs.length);
    }
    if (xs.length > 124) {
        console.log("long", 24, xs.length);
    }
    if (xs.length > 125) {
        console.log("long", 25, xs.length);
    }
    if (xs.length > 126) {
        console.log("long", 26, xs.length);
    }
    if (xs.length > 127) {
        console.log("long", 27, xs.length);
    }
    if (xs.length > 128) {
        console.log("long", 28, xs.length);
    }
    if (xs.length > 129) {
        console.log("long", 29, xs.length);
    }
    if (xs.length > 130) {
        console.log("long", 30, xs.length);
    }
    if (xs.length > 131) {
        console.log("long", 31, xs.length);
    }
    if (xs.length > 132) {
        console.log("long", 32, xs.length);
    }
    if (xs.length > 133) {
        console.log("long", 33, xs.length);
    }
    if (xs.length > 134) {
        console.log("long", 34, xs.length);
    }
    if (xs.length > 135) {
        console.log("long", 35, xs.length);
    }
    if (xs.length > 136) {
        console.log("long", 36, xs.length);
    }
    if (xs.length > 137) {
        console.log("long", 37, xs.length);
    }
    if (xs.length > 138) {
        console.log("long", 38, xs.length);
    }
    if (xs.length > 139) {
        console.log("long", 39, xs.length);
    }
    if (freeze) {
        Object.freeze(xs);
    }
}
function f(xs, freeze) {
    xs[0] = 1;
    audit(xs, freeze);
    try {
        xs[0] = 2;
        console.log("wrote", xs[0]);
    }
    catch (e) {
        console.log("caught", e.message);
    }
}
audit([1, 2, 3], false);
f([0], false);
f([0], true);
f([0], false);
