// A static member called on the class of a value, beside a comparison.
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
console.log(o.constructor.made, o.constructor.twice([
    1,
    2
]));
