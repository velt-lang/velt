// Node twin of proxy_enum_fields.velt.
var Color = /*#__PURE__*/ function(Color) {
    Color[Color["Red"] = 0] = "Red";
    Color[Color["Green"] = 1] = "Green";
    Color[Color["Blue"] = 7] = "Blue";
    return Color;
}(Color || {});
var Dir = /*#__PURE__*/ function(Dir) {
    Dir["Up"] = "up";
    Dir["Down"] = "down";
    return Dir;
}(Dir || {});
const log = [];
const target = {
    c: 0,
    d: "up",
    either: 7,
    way: "down"
};
const p = new Proxy(target, {
    get: (o, k)=>o[k],
    set: (o, k, v)=>{
        log.push(`${k}=${v}:${typeof v}`);
        o[k] = v;
        return true;
    }
});
console.log(p.c === 0, p.d === "up", p.either === 7, p.way === "down", p.maybe);
p.c = 1;
p.d = "down";
p.either = 0;
p.way = 4;
p.maybe = "up";
console.log(log.join(" "));
console.log(p.c, p.d, p.either, p.way, p.maybe);
p.either = "text";
p.way = null;
console.log(p.either, p.way, target.either, target.c);
switch(p.c){
    case 1:
        console.log("green");
        break;
    default:
        console.log("other", p.c);
}
