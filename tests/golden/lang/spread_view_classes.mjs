class C {
    height = 2;
    area() {
        return this.height;
    }
}
class D {
    height = 3;
    #p = 1;
    area() {
        return this.height + this.#p;
    }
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
const shapes = [
    new C(),
    new D()
];
for (const s of shapes){
    const r = spread(s);
    set(r);
    console.log(JSON.stringify(r), Object.keys(r).join(), r.height, s.area(), made.a);
}
