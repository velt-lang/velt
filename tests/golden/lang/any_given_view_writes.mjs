class Box {
    v = 1;
    w = 2;
}
class Source {
    tags = ["a"];
    n = 1;
    box = new Box();
    on = true;
    more = "m";
}
function change(x, k) {
    const r = x;
    if (k === 0)
        r.tags = ["b", "c"];
    if (k === 1)
        r.n = 2;
    if (k === 2 && r.box)
        r.box.v = 9;
    if (k === 3)
        r.on = false;
}
const source = new Source();
for (const k of [0, 1, 2, 3]) {
    change(source, k);
    console.log(JSON.stringify(source));
}
// Values a `Source` can't hold, in an object of the type itself.
const own = { tags: ["x"], n: 1, box: { v: 1 } };
own.tags = null;
own.n = "text";
own.box = null;
console.log(JSON.stringify(own));
class Inner {
    n = 1;
    k = 2;
}
class Config {
    a = new Inner();
    t = 3;
    z = 1;
}
function read(x) {
    const o = x;
    return o.a.n + o.t;
}
function replaced() {
    const o = { a: { n: 1 }, t: 1 };
    o.a = { n: 9 };
    return o;
}
console.log(read(new Config()), replaced().a.n);
const page = { title: "x", extra: 1, list: ["p", "q"] };
const p = page;
p.title = "y";
p.list[0] = "z";
p.list.push("w");
console.log(JSON.stringify(page), p.list.length, p.list.indexOf(null));
p.list = ["n"];
console.log(JSON.stringify(page));
const table = { rows: [{ n: 1, extra: 0 }], name: "a", more: 1 };
const t = table;
t.name = "b";
t.rows[0].n = 7;
console.log(JSON.stringify(table));
// A variable that is only read, beside code that writes such an object: what it reads is there.
let reads = 0;
class Counted {
    a = new Inner();
    get t() {
        reads++;
        return 4;
    }
}
function late(x) {
    const o = x;
    x.t = 40;
    return o.t;
}
function each(x) {
    let n = 0;
    for (let i = 0; i < 3; i++) {
        const o = x;
        n += o.a.n;
        x.a.n = n;
    }
    return n;
}
const config = new Config();
console.log(late(config), config.t, each(config), config.a.n, read(new Counted()), reads);
export {};
