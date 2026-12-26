function isV(x) {
    return x !== null && x !== undefined && typeof x !== "boolean";
}
function v(x) {
    if (!isV(x)) return "no";
    if (typeof x === "string") return "s" + x.length;
    if (typeof x === "number") return "n" + x.toFixed(1);
    if (Array.isArray(x)) return "l" + x.join("/");
    if (typeof x === "function") return "f" + x();
    return "o" + x.deep;
}
console.log(v("abc"), v(4), v([
    "a",
    "b"
]), v(()=>"called"), v({
    deep: true
}), v(true));
function tsw(x) {
    if (!isV(x)) return "no";
    switch(typeof x){
        case "string":
            return x.toUpperCase();
        case "number":
            return (x + 1).toString();
        case "function":
            return x();
        default:
            return Array.isArray(x) ? "arr" + x.length : "obj" + x.deep;
    }
}
console.log(tsw("abc"), tsw(4), tsw([
    "a",
    "b"
]), tsw(()=>"called"), tsw({
    deep: true
}), tsw(null));
function isL(x) {
    return x === "on" || x === "off" || x === "auto";
}
function l(x) {
    if (!isL(x)) return "no";
    if (x === "on") return "ON";
    const rest = x;
    return rest + (x === "off" ? 0 : 1);
}
console.log(l("on"), l("off"), l("auto"), l("x"));
class Shape {
    name;
    constructor(name){
        this.name = name;
    }
}
class Sq extends Shape {
    w;
    constructor(w){
        super("sq"), this.w = w;
    }
}
class Other {
    z = 3;
}
function isS(x) {
    return x === null || x instanceof Shape || x instanceof Other;
}
function s(x) {
    if (!isS(x)) return "no";
    if (x instanceof Sq) return x.name + x.w;
    if (x instanceof Shape) return x.name;
    return x === null ? "null" : "z" + x.z;
}
console.log(s(new Sq(2)), s(new Shape("sh")), s(new Other()), s(null), s({}));
