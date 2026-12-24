class A {
    height = 1;
}
class B extends A {
    z = 3;
}
const made = new Proxy({
    a: 1
}, {});
function set(s) {
    s.width = 2;
}
function spread(s) {
    return {
        ...s
    };
}
const xs = [
    new A(),
    new B()
];
let total = made.a;
for (const x of xs){
    const r = spread(x);
    set(r);
    total += (r.height ?? 0) + (r.width ?? 0);
}
console.log(total);
