// The Node twin of tests/golden/lang/ctor_unset_read_call.velt: its .out is what Node 22 prints;
// its stderr ends with the .stderr line.
class C {
    f;
    constructor() {
        this.call();
        this.f = () => 1;
    }
    call() {
        console.log(this.f());
    }
}
console.log("start");
new C();
console.log("not reached");
