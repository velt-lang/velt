// The class of a value taken out of it by a pattern, beside a comparison.
class Shape {
    static made = 3;
}
const o = new Shape();
console.log(o.constructor === Shape);
const { constructor } = o;
console.log(constructor.made);
