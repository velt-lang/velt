// A class that is only named by the initializer a subclass gives an inherited field.
class Shape {
    static made = 3;
    static twice(n) {
        return n * 2;
    }
}
const o = new Shape();
console.log(o.constructor === Shape);
class Base {
    k = 1;
}
class Child extends Base {
    k = Shape;
}
const c = new Child();
console.log(c.k.twice(c.k.made), new Base().k);
