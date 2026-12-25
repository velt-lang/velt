class A {
    n = 1;
}
class B extends A {
    kind = "b";
    n = 2;
}
class C extends A {
    kind;
    constructor(kind){
        super(), this.kind = kind;
    }
}
class P {
    constructor(override){
        console.log(override);
    }
}
const b = new B();
const c = new C("c");
new P("param");
console.log(b.kind, b.n, c.kind);
