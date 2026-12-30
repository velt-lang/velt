class Rect {
    width;
    height;
    constructor(width, height){
        this.width = width;
        this.height = height;
    }
    area() {
        return this.width * this.height;
    }
}
class Point {
    area() {
        return 1;
    }
}
class Draw {
    geometry;
    constructor(geometry){
        this.geometry = geometry;
    }
    set next(p) {
        this.geometry = p;
    }
    get changed() {
        this.geometry = new Rect(8, 9);
        return 0;
    }
}
function width(d) {
    if (!(d.geometry instanceof Rect)) {
        throw new TypeError('type assertion failed: the value is not of type `Rect`');
    }
    return d.geometry.width;
}
function height(d) {
    return d.geometry.height;
}
function replace(d, p) {
    d.geometry = p;
}
function around(d, change) {
    const saved = d.geometry;
    const w = d.geometry.width;
    change();
    console.log(w, d.geometry.height, saved.height);
}
function main() {
    const commands = [
        new Draw(new Rect(2, 3)),
        new Draw(new Rect(4, 5))
    ];
    for (const command of commands){
        const d = command;
        console.log(d.geometry.width * d.geometry.height);
    }
    const d = new Draw(new Rect(1, 2));
    let w = width(d);
    d.geometry = new Rect(3, 4);
    console.log(w, height(d));
    w = width(d);
    replace(d, new Rect(5, 6));
    console.log(w, height(d));
    w = width(d);
    d.next = new Rect(7, 8);
    console.log(w, height(d));
    console.log(width(d) + d.changed + height(d));
    const other = d;
    w = width(d);
    other.geometry = new Rect(10, 11);
    console.log(w, height(d));
    around(d, ()=>{
        other.geometry = new Rect(12, 13);
    });
    let owner = new Draw(new Rect(14, 15));
    const held = owner.geometry;
    owner = new Draw(new Rect(16, 17));
    console.log(held.height, height(owner));
    const wrong = new Draw(new Point());
    try {
        console.log(width(wrong));
    } catch (e) {
        console.log(e.message, wrong.geometry.area());
    }
}
main();
