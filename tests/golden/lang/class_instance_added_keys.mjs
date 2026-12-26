// Node twin of class_instance_added_keys.velt: prints its .out.

const KEY = Symbol("handlers");
const OTHER = Symbol("handlers");
class El {
    tag = "div";
    children = [];
}
class Input extends El {
    value = "v";
    shout() {
        return this.value + "!";
    }
}
function on(el, name, f) {
    const slots = el;
    let handlers = slots[KEY];
    if (!handlers) {
        handlers = new Map();
        slots[KEY] = handlers;
    }
    handlers.set(name, f);
}
function fire(el, name, n) {
    el[KEY]?.get(name)?.(n);
}
const titleOf = (el)=>el.title;
let sum = 0;
const root = new El();
for(let i = 0; i < 3; i++){
    const child = i === 1 ? new Input() : new El();
    root.children.push(child);
    on(child, "click", (n)=>{
        sum += n * (i + 1);
    });
}
for (const child of root.children){
    fire(child, "click", 10);
    fire(child, "other", 1000);
}
fire(root, "click", 1000);
console.log(sum);
const a = new El();
const i = new Input();
for (const el of [
    a,
    i
]){
    const slots = el;
    slots[OTHER] = 7;
    slots.title = el.tag + "-title";
}
console.log(i[OTHER], i[KEY] === undefined);
console.log(titleOf(i), i.shout(), OTHER in i, KEY in i);
console.log(titleOf(a), titleOf(new El()), a instanceof El);
console.log(Object.keys(a), Object.keys(i), Object.entries(a), JSON.stringify([
    a,
    i
]));
console.log("title" in a, "nope" in a, "title" in new El());
for(const k in i){
    console.log(k);
}
const { ...rest } = i;
const copy = rest;
console.log(Object.keys(rest), copy.title, copy[OTHER]);
delete a.title;
console.log(titleOf(a), Object.keys(a), "title" in a);
class Box {
    held;
    #reads = 0;
    constructor(held){
        this.held = held;
    }
    get value() {
        this.#reads++;
        return this.held;
    }
    get reads() {
        return this.#reads;
    }
}
const numbers = new Box(3);
const words = new Box("s");
numbers.note = "n";
words.note = "w";
console.log(numbers.note, numbers.value, numbers.reads);
console.log(words.note, words.value, words.reads, words);
class Failure extends Error {
    code = 1;
}
class Registry extends Map {
    label = "r";
}
const failure = new Failure("broken");
failure.hint = "try again";
console.log(failure.hint, failure.message, failure.code);
console.log(Object.keys(failure), failure instanceof Failure, String(failure));
const registry = new Registry();
registry.set("a", 1);
registry.hint = "h";
registry.set("b", 2);
console.log(registry.hint, registry.size, registry.label);
console.log([
    ...registry.keys()
], registry.get("b"));
