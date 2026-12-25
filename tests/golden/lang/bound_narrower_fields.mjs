// The Node twin of bound_narrower_fields.velt: the same program without types.
function kind(a) {
    return a.type;
}
const undo = {
    type: "undo"
};
const some = [
    undo,
    {
        type: "add",
        text: "long enough to be allocated"
    }
];
console.log(kind(undo), some.map((a)=>kind(a)));
function key(t) {
    return `${t.id}`;
}
class Account {
    id = 5;
    owner = "o";
}
const user = {
    id: 1,
    name: "a"
};
console.log(key(user), key({
    id: "text"
}), key(new Account()));
function either(t) {
    return `${t.v}/${t.w}`;
}
const text = {
    v: "some text"
};
const both = {
    v: null,
    w: "w"
};
const maybe = {
    v: 2
};
console.log(either(text), either(both), either(maybe));
class Animal {
    name;
    constructor(name){
        this.name = name;
    }
    hi() {
        return "hi " + this.name;
    }
}
class Dog extends Animal {
    hi() {
        return super.hi() + ", woof";
    }
}
function greet(t) {
    return t.pet.hi();
}
function held(t) {
    return `${typeof t.data} ${typeof t.more}`;
}
const home = {
    pet: new Dog("rex"),
    rooms: 2
};
const nested = {
    data: {
        x: 1
    }
};
console.log(greet(home), held(nested), held({
    data: "s"
}));
class Bus {
    handlers = new Map();
    on(type, h) {
        const list = this.handlers.get(type) ?? [];
        list.push(h);
        this.handlers.set(type, list);
    }
    emit(e) {
        for (const h of this.handlers.get(e.type) ?? []){
            h(e);
        }
        return e.at.getTime();
    }
}
const bus = new Bus();
bus.on("click", (e)=>{
    if (e.type === "click") {
        console.log("x", e.x);
    }
});
bus.on("key", (e)=>console.log(e.type));
console.log(bus.emit({
    type: "click",
    x: 3,
    at: new Date(5)
}), bus.emit({
    type: "key",
    code: "a code to allocate",
    at: new Date(6)
}), bus.emit({
    type: "none",
    at: new Date(7)
}));
function createStore(reduce, init) {
    let state = init;
    const log = [];
    return {
        dispatch (a) {
            log.push(a.type);
            state = reduce(state, a);
        },
        get: ()=>state,
        log
    };
}
const store = createStore((s, a)=>a.type === "inc" ? s + a.by : 0, 1);
store.dispatch({
    type: "inc",
    by: 4
});
console.log(store.get());
store.dispatch({
    type: "reset"
});
console.log(store.get(), store.log);
function step(a, log) {
    log.push(a.type + a.n);
    if (a.type === "add") {
        log.push("is add");
    }
    switch(a.type){
        case "undo":
            log.push("undone");
            break;
        default:
            log.push("other");
    }
    return a;
}
const steps = [];
const add = {
    type: "add",
    text: "some long text value",
    n: 2
};
const added = step(add, steps);
step({
    type: "undo",
    n: 5
}, steps);
console.log(added.text, steps);
