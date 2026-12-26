// check: no leaks
// A default that uses a variable around its arrow, for a parameter that may be `null`, where a call
// leaves it out: of an arrow in a variable, in an object literal and given to a function.
function f(k) {
    const a = (x = k) => x;
    return [a(), a(null), a(5), a(undefined)];
}
console.log(f(null), f(2));
function table(k) {
    const t = { show: (x = k) => x ?? "none" };
    return t.show() + " " + t.show("given") + " " + t.show(null);
}
console.log(table(null), table("k"));
export {};
