// A static field written through the class of a value, beside a comparison.
class Shape {
    n;
    static made = 3;
    static twice(xs) {
        return xs.length * 2;
    }
    constructor(n){
        this.n = n;
    }
}
const o = new Shape(1);
console.log(o.constructor === Shape);
o.constructor.made = 7;
console.log(Shape.made);
