class Shape {
    sides = 4;
    get area() {
        return this.sides * 2;
    }
}
const tag = Symbol("tag");
class Tagged {
    get [tag]() {
        return 1;
    }
}
class Square extends Shape {
}
const literal = {
    n: 1,
    get twice () {
        return this.n * 2;
    }
};
const text = (e)=>e instanceof TypeError ? e.message : "no TypeError";
function written(o, key) {
    console.log(key, Reflect.set(o, key, 7));
    try {
        o[key] = 8;
        console.log("written", o[key]);
    } catch (e) {
        console.log(text(e));
    }
}
written(new Shape(), "area");
written(new Shape(), "sides");
written(literal, "twice");
written(literal, "n");
written(new Proxy(new Shape(), {}), "area");
written(new Proxy(new Shape(), {}), "sides");
written(new Proxy(literal, {}), "twice");
written(new Proxy(new Shape(), {
    set (target, key, value) {
        return Reflect.set(target, key, value);
    }
}), "area");
written(new Square(), "area");
function tagged(o) {
    try {
        o[tag] = 2;
    } catch (e) {
        console.log(text(e));
    }
}
console.log(Reflect.set(new Tagged(), tag, 1));
tagged(new Tagged());
tagged(new Proxy(new Tagged(), {}));
