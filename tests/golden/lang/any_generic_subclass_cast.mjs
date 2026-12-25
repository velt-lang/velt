class A {
    k = 1;
}
class E extends A {
    v;
    constructor(v){
        super(), this.v = v;
    }
}
const e = new E(2);
const held = e;
const view = held;
view.v = 5;
console.log(e.v, view.v, view === held);
