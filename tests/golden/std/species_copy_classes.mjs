// The classes a typed array's `slice`, `map`, `filter` and `subarray` make their copy with
// (#3817), as in Node:
// - a subclass of a subclass: the deepest class of the receiver, its constructor calling its
//   base's (`B`, then `A`), its `who()` override kept;
// - an abstract class between the built-in class and the receiver's: the receiver's class (an
//   abstract class has no objects of its own, and gets no warning);
// - a `protected` or `private` constructor: called, as JavaScript calls it;
// - a constructor that throws: the error passes to the caller of the method, and the program
//   goes on.
class A extends Int32Array {
    constructor(n) {
        console.log("A", n);
        super(n);
    }
    who() {
        return "A";
    }
}
class B extends A {
    constructor(n) {
        console.log("B", n);
        super(n);
    }
    who() {
        return "B";
    }
}
class C extends B {
}
const c = new C(3);
c[0] = 4;
const cs = c.slice(0, 2);
console.log(cs instanceof C, cs.who(), cs.join());
const bm = new B(2).map((x) => x + 1);
const af = new A(2).filter((x) => x == 0);
console.log(bm.who(), af.who());
class Shape extends Int32Array {
}
class Square extends Shape {
    sides() {
        return 4;
    }
}
const sq = new Square(4);
const half = sq.subarray(2);
const sl = sq.slice(1);
console.log(half instanceof Square, half.sides(), half.length, sl.sides());
class Guarded extends Uint8Array {
    constructor(n) {
        console.log("Guarded", n);
        super(n);
    }
    static make(n) {
        return new Guarded(n);
    }
}
class Hidden extends Float32Array {
    constructor(n) {
        console.log("Hidden", n);
        super(n);
    }
    static make(n) {
        return new Hidden(n);
    }
}
console.log(Guarded.make(3).slice(1) instanceof Guarded, Hidden.make(2).map((x) => x) instanceof Hidden);
class Picky extends Int32Array {
    constructor(n) {
        if (n < 2) {
            throw new Error("too few: " + n);
        }
        super(n);
    }
}
const p = new Picky(4);
try {
    console.log(p.slice(0, 1).length);
}
catch (e) {
    console.log("caught", e.message);
}
try {
    console.log(p.filter((x) => x > 5).length);
}
catch (e) {
    console.log("caught", e.message);
}
try {
    console.log(p.map((x) => x + 1).length, p.slice(1).length);
}
catch (e) {
    console.log("caught", e.message);
}
console.log("after");
