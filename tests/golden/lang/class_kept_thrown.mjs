// The class of a value that is thrown and caught.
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
try {
    throw o.constructor;
} catch (k) {
    console.log(k.made, k.twice([
        1,
        2
    ]));
}
