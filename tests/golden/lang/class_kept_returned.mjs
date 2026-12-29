// The class of a value that a function gives back: the caller reads the static members.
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
function classOf(v) {
    return v.constructor;
}
const k = classOf(o);
console.log(k.made, k.twice([
    1,
    2
]));
