let shape = { kind: "a", x: 1 };
let mode = "on";
let value = 1;
let current = null;
const table = { on: 1, off: 0 };
function byKind() {
    switch (shape.kind) {
        case "a":
            return "x" + shape.x;
        case "b":
            return shape.y;
        default:
            return shape.y + shape.z;
    }
}
function byType() {
    switch (typeof value) {
        case "string":
            return value.toUpperCase();
        case "number":
            return value.toFixed(1);
        default:
            return value ? "yes" : "no";
    }
}
function byValue() {
    switch (mode) {
        case "on":
        case "off": {
            const m = mode;
            return m + mode.length;
        }
        default:
            return (mode + 1).toFixed();
    }
}
console.log(byKind(), byType(), byValue());
shape = { kind: "b", y: "yy" };
value = "s";
mode = 5;
console.log(byKind(), byType(), byValue());
shape = { kind: "c", y: "q", z: 2 };
value = true;
mode = "on";
console.log(byKind(), byType(), byValue());
// After an assignment.
function step() {
    if (typeof mode === "number") {
        mode = mode + 1;
        return mode;
    }
    const r = table[mode];
    mode = mode === "on" ? "off" : 7;
    return r;
}
console.log(step(), step(), step());
function assigned(n) {
    current = n;
    const a = current + 1;
    current = "abc";
    return a + current.length;
}
function branches(b) {
    current = b ? 1 : "one";
    return typeof current === "string" ? current : current.toFixed(2);
}
console.log(assigned(3), branches(true), branches(false));
// Several members.
function text(s) {
    return s.kind + s.y;
}
function several() {
    if (shape.kind === "a") {
        return "-";
    }
    const s = shape;
    const v = typeof value === "number" ? "n" : value;
    return text(shape) + (s.kind === "c" ? s.z : 0) + typeof v;
}
console.log(several());
let state = null;
let list = [1];
function finish() {
    state = { kind: "done", at: 9, v: "w" };
    list = ["p", "q"];
}
async function load() {
    state = { kind: "loading", at: 1 };
    list = [2];
    await Promise.resolve(0);
    finish();
    const copy = state;
    return state.kind + state.at + copy.kind + list.length;
}
console.log(await load());
export {};
