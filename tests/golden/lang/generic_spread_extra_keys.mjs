const at = { id: "a", title: "t" };
// A generic function: a named type, one written in place, one inferred.
function named(value, a) {
    const g = { ...a, value };
    return Object.keys(g).join();
}
function written(value) {
    const g = { ...at, value };
    return Object.keys(g).join();
}
function inferred(value, a) {
    return { ...a, value };
}
console.log(named(1, at), named("s", at), written([1]));
console.log(inferred(1, at), inferred("s", at));
// What is left of such an object, and a spread of it.
function rest(value, a) {
    const g = { ...a, value };
    const { id, ...others } = g;
    return id + ":" + Object.keys(others).join() + ":" + JSON.stringify({ ...g, last: true });
}
console.log(rest(1, at), rest("s", at));
function given(value, a) {
    return { ...a, value };
}
const p = given(2, at);
console.log(Object.keys(p).join(), p);
// The key overwrites none of the type's own, and an object without more keys has none.
const wide = { id: "w", value: "not this", extra: [1] };
console.log(named(3, wide), inferred(3, wide), inferred(4, { id: "plain" }));
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
    wrap(a) {
        return [{ ...a, in: { a: this.v } }, { ...a, in: { a: this.v }, more: this.v }];
    }
}
console.log(new Box(1).wrap(at), new Box("s").wrap(at)[1]);
