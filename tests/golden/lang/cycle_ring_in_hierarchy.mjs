class Shape {
    name;
    parent = null;
    constructor(name){
        this.name = name;
    }
    area() {
        return 0;
    }
}
class Sq extends Shape {
    side;
    tag = [];
    constructor(name, side){
        super(name), this.side = side;
        this.tag.push(name + "!");
    }
    area() {
        return this.side * this.side;
    }
}
class Group extends Shape {
    kids = [];
    add(s) {
        s.parent = this;
        this.kids.push(s);
    }
    area() {
        let n = 0;
        for (const k of this.kids)n += k.area();
        return n;
    }
}
function make(i) {
    const g = new Group("g" + i);
    g.add(new Sq("a" + i, 2));
    const inner = new Group("i" + i);
    inner.add(new Sq("b" + i, 3));
    g.add(inner);
    return g.area();
}
class Keep extends Group {
    extra = null;
}
function main() {
    const keep = new Keep("keep");
    keep.add(new Sq("k", 4));
    keep.extra = new Sq("x", 5);
    keep.extra.parent = keep;
    let sum = 0;
    for(let i = 0; i < 30000; i++)sum += make(i);
    console.log(sum, keep.area(), keep.extra.tag[0], keep.kids[0].parent === keep, keep.kids[0].name);
}
main();
