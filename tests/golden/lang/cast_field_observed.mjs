class Tile {
    width;
    height;
    constructor(width, height){
        this.width = width;
        this.height = height;
    }
    value() {
        return this.width;
    }
    get measured() {
        return this.height;
    }
}
class Draw {
    geometry;
    constructor(geometry){
        this.geometry = geometry;
    }
}
class Special extends Tile {
    change;
    constructor(change){
        super(30, 31), this.change = change;
    }
    get measured() {
        this.change();
        return this.height;
    }
}
function main() {
    const d = new Draw(new Tile(1, 2));
    d.geometry = new Special(()=>{
        d.geometry = new Tile(3, 4);
    });
    console.log(d.geometry.width, d.geometry.measured, d.geometry.height);
    const proxy = new Proxy(new Tile(5, 6), {
        get (target, name, _receiver) {
            if (name === "width") {
                d.geometry = new Tile(7, 8);
                return target.width;
            }
            return target.height;
        }
    });
    d.geometry = proxy;
    console.log(d.geometry.width, d.geometry.height);
}
main();
