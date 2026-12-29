// The class of a value in an array: what is read back has the static members.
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
const list = [
    o.constructor
];
console.log(list[0].made, list[0].twice([
    1,
    2
]));
