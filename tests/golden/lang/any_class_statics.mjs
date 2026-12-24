class Shape {
    size;
    static kind = "shape";
    static made = 0;
    static VERSION = "1.0";
    static area = (x)=>x * 2;
    static all = [];
    static #hidden = 7;
    constructor(size = 0){
        this.size = size;
    }
    static create(size) {
        Shape.made++;
        return new Shape(size);
    }
    static describe() {
        return this.kind + Shape.#hidden;
    }
    static join(first, sep = "-", ...rest) {
        return first + sep + rest.join();
    }
    static fail(what) {
        throw new Error("no " + what);
    }
    static async load(name) {
        await null;
        return "loaded " + name;
    }
    static id(x) {
        return x;
    }
}
class Circle extends Shape {
    static kind = "circle";
    static create(size) {
        Shape.made++;
        return new Circle(size * 10);
    }
}
const k = Shape;
console.log(k.create(3).size, k.kind, k.made, k.VERSION, k.name);
console.log(k.describe(), k.join("a"), k.join("a", "+", 1, 2), k.area(4), k.id("same"));
k.made = 40;
k.create(1);
console.log(Shape.made, k.made);
k.all.push("pushed");
k.area = (x)=>x + 100;
console.log(Shape.all, Shape.area(1), k.area(2));
k.all = [
    "new"
];
console.log(Shape.all.join());
try {
    k.fail("luck");
} catch (e) {
    console.log(e.message);
}
try {
    k.missing();
} catch (e) {
    console.log(e.message);
}
const key = "ki" + "nd";
console.log(k[key], "create" in k, "kind" in k, "nope" in k, k.nope, typeof k.create);
console.log(Object.keys(k).join(), k.create === k.create, k === Shape);
const { VERSION, join } = k;
console.log(VERSION, join("b"));
const c = Circle;
console.log(c.create(2).size, c.kind, c.made, c.join("c"), Object.keys(c).join());
const registry = {
    Shape,
    Circle
};
for(const name in registry){
    const cls = registry[name];
    console.log(name, cls.create(1).size, new cls(6).size, cls.kind);
}
const x = new Circle(1);
console.log(x.constructor.create(3).size, x.constructor.VERSION);
k.extra = "added";
console.log(k.extra, Object.keys(k).join());
k.load("late").then((s)=>console.log(s));
