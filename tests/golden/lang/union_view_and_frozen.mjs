"use strict";
function make() {
    let v = null;
    const wide = {
        get state() { return v === null ? "pending" : "ready"; },
        get value() { return v; },
        match(ready, pending) { return v === null ? pending() : ready(v); },
    };
    return [wide, () => { v = "x"; }];
}
function lock(p) { return Object.freeze(p); }
function main() {
    const [wide, set] = make();
    const s = wide;
    console.log(s.state);
    set();
    console.log(s.state === "ready" ? s.value : "none");
    const p = { x: 1, y: 2 };
    p.x = 3;
    const q = lock(p);
    try {
        q.y = 5;
    }
    catch (e) {
        console.log(e instanceof TypeError);
    }
    console.log(p.x, p.y);
}
main();
