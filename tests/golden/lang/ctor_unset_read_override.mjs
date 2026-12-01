// The Node twin of tests/golden/lang/ctor_unset_read_override.velt: its .out is what Node 22 prints;
// its stderr ends with the .stderr line.
class Box {
    v = [1];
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
    box = new Box();
    constructor() {
        super();
    }
    hook() {
        console.log(this.box.v.length);
    }
}
console.log("start");
new Sub();
console.log("not reached");
