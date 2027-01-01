"use strict";
// An arrow that a callback returns, alone or in a literal, takes its parameters from what the call is
// expected to give, as TypeScript has it.
function run(f) {
    return f();
}
function pick(arms, first) {
    return first ? arms.a() : arms.b();
}
function maybe(f, go) {
    return go ? f() : undefined;
}
function all(steps, x) {
    return steps.reduce((v, s) => s(v), x);
}
function called(f) {
    return f("ann");
}
function first(steps) {
    return steps?.[0]?.(4) ?? -1;
}
console.log(all(run(() => [(x) => x + 1, (x) => x * 3]), 2));
console.log(called(run(() => (s) => s.toUpperCase())));
console.log(all(pick({ a: () => [(x) => x + 1], b: () => [(x) => x - 1] }, true), 5));
console.log(called(pick({ a: () => (s) => s + "!", b: () => (s) => s + "?" }, false)));
console.log(first(maybe(() => [(x) => x / 2], true)), first(maybe(() => [(x) => x / 2], false)));
const steps = run(() => {
    const by = 10;
    return [(x) => x * by, (x) => x + by];
});
console.log(all(steps, 1));
const chosen = run(() => (steps.length > 1 ? (s) => s.repeat(2) : (s) => s));
console.log(chosen("ab"));
const thrown = run(() => (x) => {
    if (x < 0)
        throw new RangeError("below zero");
    return x;
});
console.log(thrown(3));
try {
    thrown(-1);
}
catch (e) {
    console.log(e.message);
}
const pair = run(() => [(x) => x + 0.5, (s) => s + s]);
console.log(pair[0](1), pair[1]("z"));
const curried = run(() => (a) => (b) => a * 10 + b);
console.log(curried(4)(2));
