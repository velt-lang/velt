class Point {
    x = 1;
}
class Shapes {
    make = ()=>new Point();
    maybe = ()=>new Point();
    rest = (a, ...r)=>a + r.length;
    static shared = ()=>new Point();
}
const constant = ()=>new Point();
let changed = ()=>new Point();
function total() {
    return constant().x + Shapes.shared().x + changed().x;
}
const s = new Shapes();
console.log(s.make().x, s.maybe !== null ? s.maybe().x : 0, s.rest(1, 2, 3));
const many = [];
for(let i = 0; i < 3; i++){
    many.push(new Shapes());
}
console.log(many.map((m)=>m.rest(m.make().x)));
console.log(total());
changed = constant;
console.log(total(), changed === constant);
