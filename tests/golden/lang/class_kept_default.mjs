// A class that is only named as the default of a parameter: the static members are there where the
// function is called through a value, without that argument.
class Shape {
    static made = 3;
    static twice(n) {
        return n * 2;
    }
}
const o = new Shape();
console.log(o.constructor === Shape);
function choose(k = Shape) {
    return k.twice(k.made);
}
const f = choose;
console.log(f());
