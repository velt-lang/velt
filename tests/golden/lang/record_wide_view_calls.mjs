function show(obj) {
    return Object.entries(obj).map(([k, v])=>`${k}=${String(v)}`).join(" ");
}
function inLoop(obj, m) {
    let s = "";
    for(const k in obj){
        m["content"] = "new";
        s += String(obj[k]);
    }
    return s;
}
function write(m) {
    m["content"] = "written";
}
function inCallee(obj, m) {
    write(m);
    return String(obj["content"]);
}
const shared = {
    name: "a",
    content: "b"
};
class Writer {
    done = shared["content"] = "by the field";
}
function inInit(obj) {
    const w = new Writer();
    return String(w.done) + ", " + String(obj["content"]);
}
class Holder {
    #r;
    constructor(r){
        this.#r = r;
    }
    put(v) {
        this.#r["content"] = v;
    }
}
function held(obj, h, list, byName) {
    let s = "";
    h.put("held");
    s += String(obj["content"]);
    for (const r of list)r["content"] = "listed";
    s += " " + String(obj["content"]);
    for (const [, r] of byName)r["content"] = "mapped";
    return s + " " + String(obj["content"]);
}
function after(obj, before) {
    before();
    return show(obj);
}
let shown = null;
const hooks = {
    before: ()=>{}
};
function hooked(obj) {
    hooks.before();
    return Object.keys(obj).join(",");
}
let bumped = null;
function bump() {
    bumped.name = "bumped";
}
function reassigned(obj, n, cb) {
    if (n > 0) cb = bump;
    cb();
    return String(obj["name"]);
}
function run(f) {
    f();
}
function captured(obj, cb) {
    run(()=>{
        cb = bump;
    });
    cb();
    return String(obj["name"]);
}
class Json {
    r;
    constructor(r){
        this.r = r;
    }
    toJSON() {
        this.r["content"] = "by toJSON";
        return "json";
    }
}
function serialized(obj, j) {
    return JSON.stringify([
        j
    ]) + String(obj["content"]);
}
let seen = null;
function same(obj) {
    return obj === seen;
}
let last = null;
function remember(obj) {
    const s = obj === last;
    last = obj;
    return s;
}
function main() {
    const a = {
        name: "a",
        content: "b"
    };
    console.log(inLoop(a, a), inCallee(a, a), a.content);
    console.log(inInit(shared));
    console.log(held(a, new Holder(a), [
        a
    ], new Map([
        [
            "k",
            a
        ]
    ])));
    const m = {
        name: "a"
    };
    console.log(after(m, ()=>{
        m.name = "b";
    }));
    shown = m;
    console.log(after(m, ()=>{
        shown.name = "c";
    }));
    hooks.before = ()=>{
        shown.extra = "x";
    };
    console.log(hooked(m));
    bumped = m;
    console.log(reassigned(m, 0, ()=>{}), reassigned(m, 1, ()=>{}), m.name);
    m.name = "a";
    console.log(captured(m, ()=>{}), m.name);
    console.log(serialized(m, new Json(m)));
    seen = m;
    console.log(same(m), same({
        ...m
    }));
    console.log(remember(m), remember(m));
    shown.name = "later";
    console.log(last?.["name"], show(m));
}
main();
