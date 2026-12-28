// The class of a value compared by a function, which reads a static member where it is the one.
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
function isIt(k, other) {
    return k === other ? k.made : 0;
}
console.log(isIt(o.constructor, new Shape(2).constructor), isIt(o.constructor, 1));
