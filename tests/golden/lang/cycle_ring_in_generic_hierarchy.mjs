class Nd {
    next = null;
}
class Lit extends Nd {
    v;
    constructor(v){
        super(), this.v = v;
    }
    get() {
        return this.v;
    }
}
class Pair extends Nd {
    l;
    r;
    constructor(l, r){
        super(), this.l = l, this.r = r;
        l.next = this;
        r.next = this;
    }
    get() {
        return this.l.get();
    }
}
function mk(i) {
    const p = new Pair(new Lit("l" + i), new Lit("r" + i));
    if (p.get() !== "l" + i) console.log("wrong");
    const q = new Pair(new Lit(i), new Pair(new Lit(1), new Lit(2)));
    if (q.get() !== i) console.log("wrong");
    return new WeakRef(p);
}
function main() {
    const live = new Pair(new Lit("x"), new Lit("y"));
    const w = new WeakRef(live);
    for(let i = 0; i < 20000; i++)mk(i);
    console.log(w.deref() === live, live.r.next === live, live.r.get());
}
main();
