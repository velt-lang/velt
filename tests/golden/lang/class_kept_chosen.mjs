// One of two values' classes, chosen by a condition and by ??: compared, and read.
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
const p = new Map();
console.log((o.constructor ?? null) === Shape, (o ? o.constructor : p.constructor) === Shape);
const k = o ? o.constructor : p.constructor;
console.log(k.made, k.twice([
    1,
    2
]));
