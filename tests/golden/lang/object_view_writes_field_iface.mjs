class Sq {
    side;
    constructor(side){
        this.side = side;
    }
    get area() {
        return this.side * this.side;
    }
    name() {
        return "sq" + this.side;
    }
}
function flat(area) {
    return {
        area,
        name: ()=>"flat" + area
    };
}
function box(v) {
    return {
        get: ()=>v
    };
}
const h = {
    id: 1,
    shape: flat(3),
    none: null,
    either: "e"
};
const p = h;
console.log(p.shape.name(), p.alt, p.none, p.either);
const two = new Sq(2);
p.shape = two;
p.alt = flat(5);
p.none = two;
p.either = flat(6);
console.log(h.shape.area, h.shape === two, h.alt?.name(), h.none === h.shape);
console.log(typeof h.either === "string" ? h.either : h.either.name());
p.alt = undefined;
p.none = null;
p.either = "again";
console.log(h.alt, h.none, h.either, Object.keys(h).join());
h.shape = new Sq(4);
console.log(p.shape.area, p.shape instanceof Sq, p.shape === h.shape);
class Cell {
    held;
    extra = "x";
    constructor(held){
        this.held = held;
    }
    read() {
        return this.held.get();
    }
}
const cell = new Cell(box(1));
const seen = cell;
seen.held = box(41);
console.log(cell.read(), seen.held === cell.held);
function keep() {
    const o = {
        id: 2,
        shape: flat(7),
        none: null,
        either: ""
    };
    const v = o;
    v.shape = new Sq(8);
    v.shape = new Sq(9);
    return o.shape;
}
console.log(keep().name());
const log = [];
function at() {
    log.push("object");
    return h;
}
function value() {
    log.push("value " + h.shape.name());
    return flat(1);
}
at().shape = value();
console.log(log.join(), h.shape.name());
