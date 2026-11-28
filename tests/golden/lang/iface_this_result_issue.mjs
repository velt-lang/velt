class Counter {
    n = 0;
    step(n) {
        this.n += n;
        return this;
    }
    bump() {
        this.n += 100;
        return this;
    }
    count() {
        return this.n;
    }
}
function twice(t) {
    return t.bump().bump();
}
function main() {
    const f = new Counter();
    const r = f.step(1).step(2);
    if (r instanceof Counter) {
        console.log(r.n);
    }
    console.log(r === f);
    const s = new Counter();
    console.log(s.bump().bump().count(), s.bump() === s);
    const c = twice(new Counter());
    console.log(c.step(5).n, c.count());
}
main();
