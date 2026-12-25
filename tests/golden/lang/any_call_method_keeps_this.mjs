class Counter {
    n = 0;
    adder(by) {
        return ()=>this.n += by;
    }
    get next() {
        return ()=>++this.n;
    }
    chain() {
        this.n += 100;
        return this;
    }
    keep() {
        const s = "k" + this.n;
        return (x)=>s + x + this.n;
    }
}
class Sub extends Counter {
    tag;
    constructor(tag){
        super(), this.tag = tag;
    }
    tagged() {
        return ()=>this.tag;
    }
}
const c = new Counter();
const add = c.adder(5);
console.log(add(), add(), c.n, c.next(), c.next(), c.n);
console.log(c.chain().chain().n, c.keep()("x"));
const held = [
    new Sub("t"),
    new Sub(7),
    new Counter()
];
for (const h of held){
    const a = h;
    console.log(a.adder(1)(), a.next(), a instanceof Sub ? a.tagged()() : "none", h.n);
}
