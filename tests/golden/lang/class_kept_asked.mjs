// Questions about the class of a value: its keys, in, hasOwn.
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
console.log("made" in o.constructor, Object.hasOwn(o.constructor, "twice"), Object.keys(o.constructor).join());
