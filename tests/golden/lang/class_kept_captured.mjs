// The class of a value that a function captures.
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
const get = ()=>o.constructor;
console.log(get().made, get().twice([
    1,
    2
]));
