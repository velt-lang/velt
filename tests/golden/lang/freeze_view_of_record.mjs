function parsed(text) {
    return JSON.parse(text);
}
function tried(f) {
    try {
        f();
        return "went";
    } catch (e) {
        return e.message;
    }
}
const first = parsed('{"x":1,"extra":"a"}');
const seen = first;
first.extra = 3;
console.log(seen.x, first.extra);
const p = parsed('{"x":1,"extra":"b"}');
const any = p;
any.more = 1;
Object.freeze(p);
console.log(Object.isFrozen(p), Object.isFrozen(seen));
console.log(tried(()=>{
    any.x = 9;
}));
console.log(tried(()=>{
    any.extra = 9;
}));
console.log(tried(()=>{
    any.late = 9;
}));
console.log(tried(()=>{
    p.y = 9;
}));
console.log(p.x, JSON.stringify(p));
const h = parsed('{"at":{"x":5,"z":6},"name":"n"}');
Object.freeze(h.at);
console.log(tried(()=>{
    h.at.x = 7;
}), tried(()=>{
    h.name = "m";
}), h.at.x, h.name, Object.isFrozen(h.at));
function count() {
    const o = parsed('{"x":1,"b":2,"c":3}');
    let n = 0;
    for(const k in o){
        n++;
        if (k === "x") {
            delete o.c;
        }
    }
    return n;
}
console.log(count());
