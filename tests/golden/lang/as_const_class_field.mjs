class Disc {
    kind = "circle";
    area() {
        return 3;
    }
}
class Box {
    kind = "square";
    level = 2;
    side;
    constructor(side) {
        this.side = side;
    }
    area() {
        return this.side * this.side;
    }
}
class Small extends Box {
    small = true;
}
const shapes = [new Disc(), new Box(2), new Small(3)];
for (const s of shapes) {
    console.log(s.kind, s.kind === "square" ? s.side : "round", s.area());
}
console.log(new Disc().kind.length, new Small(1).kind + new Small(1).level);
class Add {
    type = "add";
    n;
    constructor(n) {
        this.n = n;
    }
    twice() {
        return this.n * 2;
    }
}
class Clear {
    type = "clear";
}
function run(s, a) {
    switch (a.type) {
        case "add":
            return s + a.n;
        case "clear":
            return 0;
    }
}
function twice(a) {
    return a.type === "add" ? a.twice() : a.type;
}
console.log(run(1, new Add(2)), run(5, new Clear()), twice(new Add(4)), twice(new Clear()));
function text(s) {
    return s.kind + (s.kind === "s" ? s.w : "");
}
console.log(text({ kind: "s", w: 1 }), text({ kind: "t" }));
function joined(o, c) {
    return o.k + (c ? "1" : "2") + (o.n + (c ? "3" : "4"));
}
console.log(joined({ n: null }, true), joined({ k: "b", n: "x" }, false));
