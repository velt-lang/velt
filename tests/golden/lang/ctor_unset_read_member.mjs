// The Node twin of tests/golden/lang/ctor_unset_read_member.velt: its .out is what Node 22 prints;
// its stderr ends with the .stderr line.
class Box {
    v = [1];
}
class C {
    box;
    constructor() {
        this.a();
        this.box = new Box();
    }
    a() {
        this.b();
    }
    b() {
        console.log(this.box.v.length);
    }
}
console.log("start");
new C();
console.log("not reached");
