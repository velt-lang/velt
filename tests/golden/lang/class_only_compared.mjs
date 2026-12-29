// Classes that are only compared: each has one object, whatever it has as static members.
class Shape {
    n;
    static made = 3;
    static from(xs) {
        return new Shape(xs.length);
    }
    constructor(n){
        this.n = n;
    }
}
class Square extends Shape {
    static sides = 4;
}
function kind(v) {
    if (v.constructor === Square) {
        return "square";
    }
    return v.constructor !== Shape ? "other" : "shape";
}
const s = Shape.from([
    1,
    2
]);
const q = new Square(1);
console.log(kind(s), kind(q), kind([
    1
]), kind({
    a: 1
}), kind("s"));
console.log(s.constructor === q.constructor, s.constructor === new Shape(1).constructor);
console.log(q.constructor.name, Square.sides, Shape.made, s.n);
