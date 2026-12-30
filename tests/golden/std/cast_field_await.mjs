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
class Draw {
    geometry;
    constructor(geometry){
        this.geometry = geometry;
    }
}
async function replace(d) {
    await Promise.resolve(0);
    d.geometry = new Rect(3, 4);
    return d;
}
async function run() {
    const d = new Draw(new Rect(1, 2));
    const kept = d.geometry;
    const w = d.geometry.width;
    const changed = await replace(d);
    console.log(w, changed.geometry.height, kept.height);
}
await run();
