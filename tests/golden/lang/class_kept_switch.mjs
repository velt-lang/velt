// A switch over the class of a value, then its static members.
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
switch(o.constructor){
    case Map:
        console.log("map");
        break;
    case Shape:
        console.log("shape");
        break;
}
const k = o.constructor;
switch(k){
    case Shape:
        console.log(k.made, k.twice([
            1,
            2
        ]));
        break;
}
