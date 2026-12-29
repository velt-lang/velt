// The class of a value compared in a generic function, which also gives it back.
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
function same(a, b) {
    return a === b ? a : null;
}
const k = same(o.constructor, new Shape(2).constructor);
console.log(k.made, k.twice([
    1,
    2
]));
