// A class that is only named by a field's initializer, and one by a method's default.
class Shape {
    static made = 3;
    static twice(n) {
        return n * 2;
    }
}
const o = new Shape();
console.log(o.constructor === Shape);
class Other {
    static made = 5;
}
class Row {
    k = Shape;
    get(k = Other) {
        return k.made;
    }
}
const row = new Row();
console.log(row.k.twice(row.k.made), row.get());
