class Big {
    m = { n: 1, k: 2 };
    z = "z";
    q = 1;
}
const b = new Big();
const t = b;
t.z = "y";
if (t.m)
    t.m.n = 3;
console.log(JSON.stringify(b));
// Runs for no object that can't hold it.
function clear(x) {
    x.m = null;
}
const own = { m: { n: 1 }, z: "own" };
clear(own);
console.log(JSON.stringify(own));
// Nothing but the cast's variable sees the object: whatever is written is read back.
function alone() {
    const o = { x: 1, n: 1, z: 1 };
    const u = o;
    const c = u;
    c.x = "a";
    c.n = null;
    console.log(c.x, c.n);
}
function made() {
    const c = { x: 1, n: 1, z: 2 };
    c.x = "b";
    console.log(c.x);
}
// Seen again by its name, by a closure, and by the next turn of a loop.
function named() {
    const o = { x: 1, n: 1, z: 1 };
    const c = o;
    c.n = 5;
    c.x = 6;
    console.log(JSON.stringify(o));
}
function captured() {
    const o = { x: 1, n: 1, z: 1 };
    const read = () => o.n;
    const c = o;
    c.n = 7;
    console.log(read());
}
function looped() {
    const o = { x: 1, n: 1, z: 1 };
    for (let i = 0; i < 3; i++) {
        const c = o;
        console.log(c.n);
        c.n = 9 + i;
    }
}
alone();
made();
named();
captured();
looped();
function replace(v) {
    v.hello = () => "own";
}
const lit = { hello: () => "literal", n: 1 };
replace(lit);
console.log(lit.hello());
