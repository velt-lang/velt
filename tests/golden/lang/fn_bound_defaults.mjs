// Node twin of fn_bound_defaults.velt: prints its .out.

function call(f) {
    return f(1);
}
console.log(call((x, by = 10)=>x + by));
const scale = (x, by = 3, unit = "px")=>x * by + unit;
console.log(call(scale));
const twice = (x)=>x * 2;
console.log(call(twice), call((x, by)=>x + (by ?? 5)));
let made = 0;
function next() {
    return ++made;
}
const counted = (x, id = next())=>`${x}#${id}`;
console.log(call(counted), call(counted), made);
function same(f) {
    console.log(f("in"));
    return f;
}
console.log(same((s, n = 2)=>s.repeat(n))("ab", 3));
function both(a, b) {
    return [
        a(1),
        b(2)
    ];
}
console.log(both((x, by = 1)=>x + by, (x, by = 7)=>x * by));
function tagged(f) {
    return f.tag + f(4);
}
console.log(tagged(Object.assign((n)=>n + 1, {
    tag: "t"
})));
function maybe(f) {
    return f() + f(1);
}
console.log(maybe((a)=>`<${a}>`));
function empty(t, u) {
    return [
        t(),
        u(1)
    ];
}
console.log(empty(()=>1, (n)=>n + 1));
class Queue {
    items;
    constructor(items){
        this.items = items;
    }
    run() {
        return this.items.map((f)=>f());
    }
}
console.log(new Queue([
    ()=>1,
    ()=>2
]).run());
