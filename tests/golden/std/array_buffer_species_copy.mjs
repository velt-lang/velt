// `slice` of an `ArrayBuffer` of a class that extends it makes its result with the class's own
// constructor, as in Node (#3817): `new C(length)`, with the bytes copied to its start. The
// result is of the class and keeps its methods; what the constructor throws passes to the caller.
// A plain `ArrayBuffer` in the same program is not affected.
class Buf extends ArrayBuffer {
    constructor(n) {
        console.log("Buf", n);
        super(n);
    }
    tag() {
        return "buf" + this.byteLength;
    }
}
const b = new Buf(4);
new Uint8Array(b).set([1, 2, 3, 4]);
const s = b.slice(1);
console.log(s instanceof Buf, s.byteLength, s.tag(), new Uint8Array(s).join());
const e = b.slice(3, 1);
console.log(e instanceof Buf, e.byteLength);
new Uint8Array(s)[0] = 9;
console.log(new Uint8Array(b).join(), new Uint8Array(b.slice(-2)).join());
class Wide extends ArrayBuffer {
    constructor(n) {
        super(n + 2);
    }
}
const w = new Wide(2).slice(0, 2);
console.log(w instanceof Wide, w.byteLength, new Uint8Array(w).join());
class Thrower extends ArrayBuffer {
    constructor(n) {
        if (n < 8) {
            throw new Error("too few " + n);
        }
        super(n);
    }
}
try {
    console.log(new Thrower(8).slice(2).byteLength);
}
catch (err) {
    console.log("caught", err.message);
}
const plain = new ArrayBuffer(3).slice(1);
console.log(plain instanceof Buf, plain.byteLength);
