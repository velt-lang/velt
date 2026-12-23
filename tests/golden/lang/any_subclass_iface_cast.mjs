class Base {
    id = 0;
}
class Sq extends Base {
    s;
    constructor(s){
        super(), this.s = s;
    }
    area() {
        return this.s * this.s;
    }
}
class Big extends Sq {
    area() {
        return 100 + super.area();
    }
}
class Holder extends Base {
    v;
    constructor(v){
        super(), this.v = v;
    }
    area() {
        return -1;
    }
    get() {
        return this.v;
    }
}
const all = [
    new Sq(3),
    new Big(2),
    new Holder("h"),
    new Holder(4),
    new Base()
];
for (const b of all){
    const x = b;
    if (x.id !== undefined && b !== all[4]) {
        const sh = x;
        console.log(sh.area(), sh === x, sh instanceof Base);
    } else {
        console.log("no area", x.id);
    }
}
const h = all[2];
console.log(h.get());
const u = all[3];
const g = u;
console.log(g.get() + 1);
function areas(xs) {
    return xs.slice(0, 4).map((x)=>x.area());
}
console.log(areas(all));
