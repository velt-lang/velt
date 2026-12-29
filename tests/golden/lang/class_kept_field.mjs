// The class of a value in a field of an object: what is read back has the static members.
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
class Row {
    of;
    constructor(of){
        this.of = of;
    }
}
const row = new Row(o.constructor);
console.log(row.of.made, row.of.twice([
    1,
    2
]));
