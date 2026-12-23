// The program of static_of_constrained_class.velt, for Node.
"use strict";
class Box {
    all;
    constructor(all) {
        this.all = all;
    }
    static of(n) {
        return new Box([n]);
    }
    static zero() {
        return 0;
    }
    static make() {
        return Box.of("m");
    }
    static async later(n) {
        await null;
        return Box.of(n);
    }
    static small(n) {
        if (n > 1) {
            throw new RangeError(`too big: ${n}`);
        }
        return n;
    }
}
class Names extends Box {
    static both() {
        return Names.of(1).all.length + Names.zero();
    }
}
class Table {
    static size(...keys) {
        return keys.length;
    }
    row;
    constructor(row) {
        this.row = row;
    }
}
class Repo {
    item;
    constructor(item) {
        this.item = item;
    }
    static from(u) {
        return new Repo(u);
    }
}
class Picker {
    static pick(a, b) {
        return a[b];
    }
}
class Over {
    static f(x) {
        return x;
    }
}
function via(n) {
    return Box.of(n).all[0];
}
console.log(Box.of(1.5).all, Box.of("a").all, Box.zero(), Box.make().all);
console.log(Names.both(), Names.of("s").all, via("v"), via(7));
console.log(Table.size("a", "b"), Repo.from({ id: 1, n: "x" }).item, Over.f(1), Over.f("s"));
console.log(Picker.pick({ x: 1, y: "s" }, "y"));
const zero = Box.zero;
console.log(zero(), ["a", "b"].map((s) => Box.of(s).all[0]));
try {
    console.log(Box.small(1), Box.small(2));
}
catch (e) {
    console.log(String(e));
}
Box.later(5).then((b) => console.log(b.all));
