// The Node twin of tests/golden/lang/ctor_unset_read_map.velt: its .out is what Node 22 prints;
// its stderr ends with the .stderr line.
class C {
    m;
    constructor() {
        this.count();
        this.m = new Map();
    }
    count() {
        console.log(this.m.size);
    }
}
console.log("start");
new C();
console.log("not reached");
