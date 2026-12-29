// The class of an object of a known type, held as an `any` and beside a comparison.
class Shape {
    static made = 3;
}
const o = new Shape();
console.log(o.constructor === Shape);
const s = new Shape();
const c = s.constructor;
console.log(c.made);
