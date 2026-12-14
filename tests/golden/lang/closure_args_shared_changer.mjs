// The Node twin of tests/golden/lang/closure_args_shared_changer.velt (the same program without its
// types).
"use strict";
// Two closures given to one call capture the same object, and one changes the inside of it (a
// signal whose `get()` records the read, #4967): the object is shared by both, as JS shares it.
// The callee keeps the second closure and calls both.
class Sig {
    #v;
    reads = 0;
    constructor(v) {
        this.#v = v;
    }
    get() {
        this.reads += 1;
        return this.#v;
    }
    set(v) {
        this.#v = v;
    }
}
class Node {
    tag;
    constructor(tag) {
        this.tag = tag;
    }
}
class Ui {
    root;
    title;
    constructor(view, title) {
        this.root = view();
        this.title = title;
    }
}
function show(c) {
    return new Node(`${c.get()}`);
}
function main() {
    const count = new Sig(5);
    const ui = new Ui(() => show(count), () => `Count: ${count.get()}`);
    count.set(6);
    console.log(ui.root.tag, ui.title(), count.reads);
    // Both closures change the object; the callee calls one, then the other.
    const twice = (a, b) => a() * 10 + b();
    console.log(twice(() => count.get(), () => count.get() + 1), count.reads);
}
main();
