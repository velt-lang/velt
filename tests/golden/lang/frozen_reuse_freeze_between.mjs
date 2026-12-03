// Node twin of frozen_reuse_freeze_between.velt (#3513): prints frozen_reuse_freeze_between.out.
"use strict";
function set(o, v) {
    o.a = v;
    o.b = v;
}
function f(o, fz) {
    o.a = 1;
    if (fz) {
        Object.freeze(o);
    }
    o.b = 2;
    console.log("wrote b", o.b);
}
const o = { a: 0, b: 0 };
set(o, 3);
f(o, false);
f(o, true);
