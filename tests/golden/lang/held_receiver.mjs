class Scene {
    name;
    drawn = [];
    constructor(name){
        this.name = name;
    }
    text(s, x) {
        if (x < 0) {
            throw new RangeError(`${this.name}: ${x}`);
        }
        this.drawn.push(`${s}@${x}`);
        return `${this.name}:${this.drawn.length}`;
    }
    after(f, s) {
        f();
        churn();
        this.drawn.push(s);
        return `${this.name}:${this.drawn.join(",")}`;
    }
    leave(v, s) {
        v.shown = new Scene("next");
        churn();
        this.drawn.push(s);
        return `${this.name}:${this.drawn.join(",")}`;
    }
    async later(s) {
        await Promise.resolve();
        churn();
        this.drawn.push(s);
        return `${this.name}:${this.drawn.join(",")}`;
    }
}
class View {
    scene;
    rows;
    shown;
    inner = null;
    constructor(scene, rows){
        this.scene = scene;
        this.rows = rows;
        this.shown = new Scene("shown");
    }
    paint() {
        let last = "";
        for(let i = 0; i < this.rows.length; i++){
            last = this.scene.text(this.rows[i], i);
        }
        return last;
    }
    swap(s) {
        this.shown = new Scene("swapped");
        churn();
        return s;
    }
    async paintLater() {
        const one = await this.scene.later("a");
        const two = await this.shown.later("b");
        return `${one} ${two}`;
    }
}
class Twice {
    scene;
    log;
    constructor(){
        this.scene = new Scene("first");
        this.log = this.scene.text(this.again("x"), 1);
        this.scene = new Scene("second");
        this.log += this.scene.text("y", (this.scene = new Scene("third")) === null ? 0 : 2);
        churn();
        this.log += this.scene.text("z", 3);
    }
    again(s) {
        churn();
        return s;
    }
}
const kept = [];
function churn() {
    for(let i = 0; i < 20; i++){
        const s = new Scene(`other${i}`);
        s.drawn.push("other");
        kept.push(s);
    }
    kept.length = 0;
}
function make(name) {
    return new View(new Scene(name), [
        "a",
        "b",
        "c"
    ]);
}
const view = make("scene");
console.log(view.paint(), view.scene.drawn);
function leaves(v, same) {
    return v.shown.leave(same, "x");
}
const sameView = view;
console.log(leaves(view, sameView), view.shown.name);
const other = make("other");
function replaces(v, same) {
    return v.shown.after(()=>{
        same.shown = new Scene("new");
    }, "x");
}
const sameOther = other;
console.log(replaces(other, sameOther), other.shown.name);
const third = make("third");
console.log(third.shown.text(third.swap("x"), 1), third.shown.name);
const outer = make("outer");
outer.inner = make("inner");
function inside(v) {
    const i = v.inner;
    return i === null ? "none" : i.scene.after(()=>{
        v.inner = null;
    }, "x");
}
function through(v) {
    return v.inner.scene.after(()=>{
        v.inner = null;
    }, "y");
}
console.log(inside(outer), outer.inner === null);
outer.inner = make("inner2");
console.log(through(outer), outer.inner === null);
function moved(v, next) {
    return v.scene.text((v = next).rows[0], 1) + v.scene.name;
}
console.log(moved(make("gone"), make("next")));
let current = make("current");
function drop() {
    return current.scene.after(()=>{
        current = null;
    }, "x");
}
console.log(drop(), current === null);
function lent(v) {
    return v.scene.after(()=>{
        current = null;
    }, "x");
}
current = make("lent");
console.log(lent(current), current === null);
const views = [
    make("v0"),
    make("v1"),
    make("v2")
];
for (const v of views.slice()){
    console.log(v.scene.after(()=>views.shift(), "x"), views.length);
}
const more = [
    make("m0")
];
console.log(more[0].scene.after(()=>more.length = 0, "x"), more.length);
try {
    console.log(view.scene.text("bad", -1));
} catch (e) {
    console.log(e.message, view.scene.drawn.length);
}
console.log(new Twice().log);
const waiting = make("waiting");
const both = waiting.paintLater();
waiting.shown = new Scene("replaced");
churn();
console.log(await both);
class Shelf {
    scene;
    shown = new Scene("shelf");
    constructor(scene){
        this.scene = scene;
    }
    put(f, s) {
        f();
        churn();
        this.scene.drawn.push(s);
        return `${this.scene.name}:${this.scene.drawn.join(",")}`;
    }
}
const shelf = new Shelf(new Scene("constant"));
let turning = new Shelf(new Scene("before"));
function onShelf() {
    const scene = shelf.scene;
    const a = shelf.put(()=>churn(), text("p"));
    const b = shelf.shown.after(()=>shelf.shown = new Scene("put"), "q");
    return `${a} ${b} ${scene.name} ${shelf.shown.name}`;
}
function text(s) {
    churn();
    return s;
}
function turns() {
    const scene = turning.scene;
    const a = turning.put(()=>turning = new Shelf(new Scene("after")), text("r"));
    churn();
    const b = turning.scene.after(()=>turning = new Shelf(new Scene("last")), "s");
    return `${a} ${b} ${scene.name} ${turning.scene.name}`;
}
console.log(onShelf());
console.log(turns());
