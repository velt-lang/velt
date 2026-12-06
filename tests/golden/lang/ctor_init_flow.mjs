// The Node twin of tests/golden/lang/ctor_init_flow.velt; its .out is what Node 22 prints.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function two(a, b) {
    return b;
}
class Loops {
    a;
    b;
    c;
    d;
    constructor(n) {
        while (true) {
            this.a = new Box(1);
            break;
        }
        for (;;) {
            this.b = new Box(2);
            break;
        }
        let i = 0;
        do {
            this.c = new Box(3);
            i++;
        } while (i < n);
        outer: while (true) {
            while (true) {
                this.d = new Box(4);
                break outer;
            }
        }
        console.log("loops", this.a.v, this.b.v, this.c.v, this.d.v);
    }
}
class Switch {
    box;
    constructor(k) {
        switch (k) {
            case 1:
                this.box = new Box(5);
                break;
            default:
                this.box = new Box(6);
        }
        console.log("switch", this.box.v);
    }
}
class SwitchThrow {
    box;
    constructor(k) {
        switch (k) {
            case 1:
                this.box = new Box(7);
                break;
            default:
                throw new Error(`k ${k}`);
        }
        console.log("switch throw", this.box.v);
    }
}
class Exprs {
    a;
    b;
    c;
    d;
    constructor(f) {
        [this.a, this.b] = [new Box(8), new Box(9)];
        f ? (this.c = new Box(10)) : (this.c = new Box(11));
        two((this.d = new Box(12)), this.d);
        console.log("exprs", this.a.v, this.b.v, this.c.v, this.d.v);
    }
}
class Later {
    box;
    n;
    constructor() {
        console.log("later", this.box === undefined);
        this.box = new Box(13);
    }
}
new Loops(2);
new Switch(1);
new Switch(2);
new SwitchThrow(1);
try {
    new SwitchThrow(2);
}
catch (e) {
    console.log("caught", e.message);
}
new Exprs(true);
new Exprs(false);
const l = new Later();
console.log("later after", l.box.v, l.n === undefined);
