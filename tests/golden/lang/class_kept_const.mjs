// The class of a value kept in a constant, compared first and read then.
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
const k = o.constructor;
if (k === Shape) {
    console.log(k.made, k.twice([
        1,
        2
    ]));
}
