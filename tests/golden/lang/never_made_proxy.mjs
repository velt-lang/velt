// Node twin of never_made_proxy.velt.
class Square {
    s = 2;
    area() {
        return this.s * this.s;
    }
    name() {
        return "square";
    }
}
const lit = {
    area: ()=>1,
    name: ()=>"literal"
};
const shapes = [
    new Square(),
    lit
];
for (const s of shapes){
    const n = s;
    console.log(n.name(), n.area(), n === s);
}
class Ring {
    kind = "ring";
    r = 3;
    grow(k) {
        this.r *= k;
        return this.r;
    }
}
const round = [
    {
        kind: "disc",
        r: 1,
        grow (k) {
            this.r += k;
            return this.r;
        }
    },
    new Ring()
];
for (const r of round){
    console.log(r.kind, r.grow(2), r.grow(2));
}
const o = {
    f: (x)=>x + 1
};
const never = Number(process.argv.length) > 100;
function call() {
    try {
        if (never) {
            throw new RangeError("r");
        }
        o.other(1);
    } catch (e) {
        return e.message;
    }
    return "";
}
console.log(call());
var Color = /*#__PURE__*/ function(Color) {
    Color[Color["Red"] = 0] = "Red";
    Color[Color["Green"] = 1] = "Green";
    return Color;
}(Color || {});
var Dir = /*#__PURE__*/ function(Dir) {
    Dir["Up"] = "up";
    Dir["Down"] = "down";
    return Dir;
}(Dir || {});
class Paint {
    c = 1;
    d = "down";
    either = 1;
    t = [
        0,
        1
    ];
}
const paint = new Paint();
paint.c = 0;
paint.d = "up";
paint.either = "x";
console.log(paint.c, paint.d, paint.either, paint.t[1]);
class Source {
    listen(_type, o) {
        return o === undefined ? "none" : typeof o;
    }
}
const source = new Source();
console.log(source.listen("a"), new Source().listen("a", true));
const limits = {
    cpu: 1,
    mem: 2
};
console.log(JSON.stringify({
    limits
}));
function wrap(t) {
    return new Proxy(t, {
        get: (o, k)=>o[k]
    });
}
function neverMade(x) {
    wrap(x);
    wrap(x);
    wrap(x);
    wrap(x);
}
if (performance.now() < 0) {
    neverMade(null);
}
