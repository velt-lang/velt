// The class of a value, used as a key of a map: what is read back has the static members.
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
const seen = new Map();
seen.set(o.constructor, "shape");
for (const [k, v] of seen){
    console.log(v, k.made, k.twice([
        1,
        2
    ]));
}
