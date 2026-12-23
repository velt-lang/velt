// The program of union_member_field_held.velt, for Node.
"use strict";
class Both {
    n = 4;
    cry() {
        return "both";
    }
}
class Loudest extends Both {
    extra = 1;
}
class Mute {
    cry() {
        return "";
    }
}
class Late extends Mute {
    n = 9;
    tags = ["a"];
}
const all = [new Both(), { n: 1 }, new Loudest(), new Late()];
for (const v of all) {
    console.log(v.n, v.n > 3 ? "big" : "small", -v.n);
}
let i = 0;
console.log(all[i++].n, all[i++].n, i);
let calls = 0;
function make(k) {
    calls++;
    return k % 2 === 0 ? new Late() : { n: k };
}
console.log(make(2).n, make(3).n, calls);
const byName = new Map([["late", new Late()]]);
console.log(byName.get("late").n);
const late = new Late();
const tagged = [late, { tags: [] }];
for (const t of tagged) {
    t.tags.push("b");
}
console.log(late.tags, tagged[1].tags);
const named = [new Both(), { n: 1 }, { n: 2, name: "two" }];
for (const v of named) {
    console.log(v.name, v.name === undefined, v.n);
}
const some = [new Mute(), new Both()];
for (const v of some) {
    console.log(v.n === undefined, v.n ?? "none", v.n ? "yes" : "no");
}
class Base {
    k = 1;
}
class Sub extends Base {
    n = 3;
}
const bases = [new Sub(), { n: 2 }];
console.log(bases.map((b) => b.n));
class Box {
    inner = { a: 1 };
    maybe = { a: 2 };
    twice;
    constructor(n) {
        this.twice = n * 2;
    }
    get n() {
        return this.twice + this.inner.a;
    }
    cry() {
        return "box";
    }
}
const box = new Box(5);
const parts = [box, { maybe: null }];
const inner = parts[0].inner;
if (inner) {
    inner.a = 10;
}
const maybe = parts[0].maybe;
if (maybe) {
    maybe.a = 20;
}
console.log(box.inner, box.maybe, inner === box.inner, parts[1].inner);
const wide = [box, { n: "text" }, new Both()];
console.log(wide.map((w) => typeof w.n), wide[0].n);
