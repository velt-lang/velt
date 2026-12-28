// The class of a value that only a default and a field's initializer read.
class Shape {
    static made = 3;
}
const o = new Shape();
console.log(o.constructor === Shape);
function choose(k = o.constructor) {
    return k.made;
}
class Base {
    k = 1;
}
class Child extends Base {
    k = o.constructor;
}
const f = choose;
console.log(f(), new Child().k.made);
