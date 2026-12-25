class B {
    first() {
        return 1;
    }
}
class D extends B {
    other() {
        throw new RangeError("d");
    }
}
const b = new D();
const x = b;
try {
    x.other();
} catch (e) {
    console.log(e.message);
}
