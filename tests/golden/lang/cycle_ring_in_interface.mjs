class Bus {
    subs = [];
    last = null;
    on(l) {
        this.subs.push(l);
        this.last = l;
    }
    emit(n) {
        let t = 0;
        for (const s of this.subs)t += s.fire(n);
        return t;
    }
}
class Counter {
    bus;
    k;
    seen = [];
    constructor(bus, k){
        this.bus = bus;
        this.k = k;
        bus.on(this);
    }
    fire(n) {
        this.seen.push("n" + n);
        return n * this.k;
    }
}
class Base {
    bus = null;
}
class Loud extends Base {
    words = [
        "loud"
    ];
    fire(n) {
        this.words.push("w" + n);
        return this.words.length;
    }
}
function round(i) {
    const b = new Bus();
    new Counter(b, 2);
    const l = new Loud();
    l.bus = b;
    b.on(l);
    return b.emit(i % 7);
}
function main() {
    const kept = new Bus();
    const c = new Counter(kept, 3);
    let sum = 0;
    for(let i = 0; i < 30000; i++)sum += round(i);
    console.log(sum, kept.emit(5), c.seen.length, c.bus === kept);
}
main();
