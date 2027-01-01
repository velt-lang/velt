class A {
    a = 1;
    get b() {
        return 2;
    }
    get sum() {
        return this.a + 10;
    }
    method() {
        return 3;
    }
}
class B extends A {
    c = 4;
    get b() {
        return 20;
    }
}
console.log(JSON.stringify(new A(), [
    "a",
    "b"
]), JSON.stringify(new A(), [
    "b",
    "a",
    "method",
    "none"
]));
console.log(JSON.stringify(new A()), JSON.stringify(new B(), [
    "c",
    "b",
    "sum"
]));
const x = new A();
console.log(JSON.stringify(x, [
    "b",
    "a"
]), JSON.stringify({
    x
}, [
    "x",
    "b"
]), JSON.stringify([
    x
], [
    "b"
]));
const held = new B();
console.log(JSON.stringify({
    held,
    n: 1
}, [
    "held",
    "sum",
    "c"
]), JSON.stringify([
    held
], [
    "b"
], 1));
const o = {
    a: 1,
    get c () {
        return 3;
    }
};
console.log(JSON.stringify(o, [
    "c"
]), JSON.stringify(o));
class Nested {
    inner = new A();
    get again() {
        return new A();
    }
}
console.log(JSON.stringify(new Nested(), [
    "again",
    "inner",
    "b"
]));
class Bad {
    get b() {
        throw new RangeError("no b");
    }
    a = 1;
}
console.log(JSON.stringify(new Bad(), [
    "a"
]));
