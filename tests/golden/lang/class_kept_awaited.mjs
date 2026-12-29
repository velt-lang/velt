// The class of a value that a promise gives.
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
async function later(v) {
    await null;
    return v.constructor;
}
const k = await later(o);
console.log(k.made, k.twice([
    1,
    2
]));
