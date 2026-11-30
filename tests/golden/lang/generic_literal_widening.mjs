// The Node twin of tests/golden/lang/generic_literal_widening.velt; its .out is what Node 22 prints.
"use strict";
// check: no leaks
// A type parameter offered an integer literal and a value of a type that converts to `number`
// implicitly (`u8`, `i32`, `i8`), or a function that doesn't give it as its result (#4096): the
// literal fixes `number` first, as before, so the arithmetic is Node's, and `(v: T) => void` or
// `() => T[]` leave the parameter to the literal. An `i64` arrow takes any integer literal that
// fits (`128`, `1000`). Node's output: the TypeScript twin is generic_literal_widening.mjs.
function pick(fn, d) { return fn(); }
function on(handler, init) { handler(init); return init; }
function arr(fn, d) { return d; }
function computed(fn, initial) { return initial; }
function main() {
    const u = 200;
    const s = 2000000000;
    const i8v = 100;
    const a = pick(() => u, 0);
    console.log(a + 100, a * 2);
    const b = pick(() => s, 0);
    console.log(b + s, b * 3);
    const d = pick(() => i8v, 1);
    console.log(d + 100);
    const t = on(() => console.log("h"), 5);
    console.log(t / 2);
    const w = arr(() => [], 0);
    console.log(w / 2);
    const x = 3;
    const c1 = computed(() => x * 2, 128);
    const c2 = computed(() => x * 2, 1000);
    const c3 = computed(() => x, 0);
    console.log(c1, c2, c3);
    const t2 = on(() => x, 5);
    console.log(t2 / 2);
}
main();
