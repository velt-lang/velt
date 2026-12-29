// typeof of the class of a value, and the class where that says it is a function.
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
console.log(typeof o.constructor);
const k = o.constructor;
if (typeof k === "function") {
    console.log(k.made, k.twice([
        1,
        2
    ]));
}
