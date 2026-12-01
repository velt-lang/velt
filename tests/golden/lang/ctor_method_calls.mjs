// The Node twin of tests/golden/lang/ctor_method_calls.velt; its .out is what Node 22 prints.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class C {
    n;
    box;
    constructor() {
        this.n = 1;
        this.log();
        this.box = new Box(2);
        this.show();
    }
    log() {
        console.log("n", this.n);
    }
    show() {
        console.log("box", this.box.v);
    }
}
class Base {
    constructor() {
        this.hook();
    }
    hook() {
        console.log("base hook");
    }
}
class Sub extends Base {
    box = new Box(3);
    constructor() {
        super();
        this.hook();
    }
    hook() {
        console.log("sub hook");
    }
}
new C();
new Sub();
