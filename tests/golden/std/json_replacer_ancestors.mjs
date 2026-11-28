// `JSON.stringify(value, replacer)` where the replacer returns, for a member, a new value that
// holds one of the member's ancestors (#3943): a class instance that can hold itself only through
// an array or a record is on the walk's visit stack too, so meeting it again is Node's
// circular-structure `TypeError`, after the same replacer calls as in Node, also for a value
// whose own members are replaced with it (`other`). An ancestor the replacer replaces is
// written. The Node twin is json_replacer_ancestors.mjs.
class Tree {
    name;
    kids = [];
    constructor(name) {
        this.name = name;
    }
}
class Dir {
    name;
    subs = {};
    constructor(name) {
        this.name = name;
    }
}
function attempt(label, f) {
    try {
        console.log(label, f());
    }
    catch (e) {
        console.log(label, e.name + ": " + e.message.split("\n")[0]);
    }
}
const root = new Tree("root");
const kid = new Tree("kid");
const leaf = new Tree("leaf");
root.kids.push(kid);
kid.kids.push(leaf);
let seen = [];
attempt("root", () => JSON.stringify(root, (k, v) => {
    seen.push(k);
    return k === "kids" ? { up: root } : v;
}));
console.log(seen.join(","));
seen = [];
let kids = 0;
attempt("grandparent", () => JSON.stringify(root, (k, v) => {
    seen.push(k);
    if (k === "kids") {
        kids++;
    }
    return k === "kids" && kids === 3 ? { up: root } : v;
}));
console.log(seen.join(","));
seen = [];
kids = 0;
attempt("parent in an array", () => JSON.stringify(root, (k, v) => {
    seen.push(k);
    if (k === "kids") {
        kids++;
    }
    return k === "kids" && kids === 3 ? [1, kid] : v;
}));
console.log(seen.join(","));
seen = [];
attempt("replaced", () => JSON.stringify(root, (k, v) => {
    seen.push(k);
    return k === "kids" ? { up: root } : k === "up" ? "the root" : v;
}));
console.log(seen.join(","));
seen = [];
const other = new Tree("other");
attempt("its own member", () => JSON.stringify(root, (k, v) => (k === "kids" ? { up: other } : v)));
const top = new Dir("top");
top.subs["a"] = new Dir("a");
attempt("record", () => JSON.stringify(top, (k, v) => (k === "subs" ? { back: [top] } : v)));
attempt("after", () => JSON.stringify(root, (k, v) => v));
