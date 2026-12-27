function text(o) {
    const r = o;
    r.x = String(r.x);
    return r;
}
function ok(t) {
    return typeof t.x === "string";
}
// What the object holds beside the fields of the type, and values that no write changes.
const list = [1, 2];
const word = list.length > 1 ? "a" : "b";
const either = list.length > 1 ? 1 : "q";
console.log(ok(text({ x: 1, z: "a", when: new Date(0), re: /a/, m: new Map([[1, 2]]) })));
console.log(ok(text({ x: 1, z: "a", list, word, either })), list.length);
console.log(ok(text(list.length > 1 ? { x: 1, z: "a", more: 1 } : { x: 2, z: "b", more: 2 })));
// Copies.
const source = { x: 1, z: "a", m: { deep: 1 } };
console.log(ok(text({ ...source })), source.x);
const clone = structuredClone(source);
clone.x = "s";
console.log(clone.x, source.x);
// Constructors, guards, defaults, patterns, interfaces.
class Reader {
    text;
    constructor(o) {
        const r = o;
        r.x = `${r.x}!`;
        this.text = `${r.x}`;
    }
}
console.log(new Reader({ x: 1, z: "a", q: 1 }).text);
function guarded(o) {
    if (typeof o !== "object" || o === null) {
        throw new Error("no object");
    }
    const r = o;
    r.x = "s";
    return r;
}
console.log(ok(guarded({ x: 1, z: "a", q: 1 })));
function orOther(o) {
    const r = (o ?? { x: 1, z: "other", q: 1 });
    r.x = "s";
    return r;
}
console.log(ok(orOther({ x: 1, z: "a", q: 1 })), orOther().z);
function member({ o }) {
    const r = o;
    r.x = "s";
    return r;
}
console.log(ok(member({ o: { x: 1, z: "a", q: 1 } })));
class Door {
    open(o) {
        const r = o;
        r.x = "s";
        return r;
    }
}
const opener = new Door();
console.log(ok(opener.open({ x: 1, z: "a", more: 1 })));
const read = { x: 1, z: "before", q: 1 };
if (read.x > 0) {
    console.log(read.z);
}
console.log(ok(text(read)));
// Named again, but only for a field that no write to the type names.
const settings = { x: 1, z: "a", port: 80 };
console.log(ok(text(settings)), settings.port, settings.z);
