// The class of a value in a set: what is read back has the static members.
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
const seen = new Set();
seen.add(o.constructor);
for (const k of seen){
    console.log(k.made, k.twice([
        1,
        2
    ]));
}
