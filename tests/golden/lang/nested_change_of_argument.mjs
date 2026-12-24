// The Node twin of nested_change_of_argument.velt: the same program without types.
class Counter {
    n = 0;
    log = [];
    next = null;
    bump(k) {
        this.n += k;
        this.log.push("a line for " + k);
        return this;
    }
    add(k) {
        this.n += k;
        return this.n;
    }
    same(o) {
        return this === o;
    }
    has(n) {
        return this.n === n;
    }
    own() {
        return read(this, this.add(1)) + this.same(this.bump(2));
    }
}
class Named extends Counter {
    name = "named";
    inherited() {
        return read(this, this.add(1)) + this.same(this.bump(2)) + this.name;
    }
}
function make(n) {
    const c = new Counter();
    c.n = n;
    return c;
}
function read(c, n) {
    return `${c.n}/${n} `;
}
function addTo(c, n) {
    c.n += n;
    return c.n;
}
function mix(a, b) {
    let out = "";
    for(let i = 0; i < 3; i++){
        a.n += 1;
        out += b.n + ",";
        b.n *= 2;
        out += a.n + ";";
    }
    return out;
}
const a = make(5);
console.log(a === a.bump(3), a !== a.bump(1).bump(2), Object.is(a, a.bump(1)));
console.log(a.same(a.bump(3)), a.has(a.add(2)), a.n);
console.log(read(a, a.add(1)), read(a, a.add(1) + a.add(1)), addTo(a, a.add(2)), a.log.length);
console.log(mix(a, a.bump(1)), mix(a.bump(1), a), a.n);
function locals(c) {
    let d = make(1);
    const e = make(2);
    return read(c, c.add(1)) + read(d, d.add(1)) + read(e, addTo(e, e.add(1))) + c.same(c.bump(1)) + d.own();
}
console.log(locals(a), new Counter().own(), new Named().inherited());
const held = {
    c: make(1)
};
const list = [
    make(10),
    make(20)
];
console.log(read(held.c, held.c.add(1)), list[0] === list[0].bump(1), read(list[1], list[1].add(1)));
class Slot {
    c = new Leaving();
}
class Leaving extends Counter {
    slot = null;
    leave() {
        const s = this.slot;
        if (s !== null) {
            s.c = new Leaving();
            s.c.n = 100;
        }
        return this.bump(7).n;
    }
}
const slot = new Slot();
slot.c.slot = slot;
console.log(read(slot.c, slot.c.leave()), slot.c.n);
function limit(c) {
    c.n++;
    if (c.n > 2) {
        throw new Error("at " + c.n);
    }
    return c.n;
}
async function slow(c) {
    c.n++;
    await Promise.resolve();
    c.n++;
    return c.n;
}
async function main() {
    const c = make(1);
    console.log(read(c, limit(c)));
    try {
        console.log(read(c, limit(c)));
    } catch (e) {
        console.log(e.message, c.n);
    }
    console.log(read(c, await slow(c)));
}
main();
