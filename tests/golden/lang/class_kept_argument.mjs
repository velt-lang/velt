// The class of a value passed to a function, which reads the static members.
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
function show(k) {
    console.log(k.made, k.twice([
        1,
        2
    ]));
}
show(o.constructor);
