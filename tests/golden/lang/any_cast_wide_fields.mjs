// Node twin of any_cast_wide_fields.velt.
const l = {
    e: "s",
    n: 1
};
const b = l;
b.n++;
b.e = "t";
console.log(l.n, l.e, b.e);
l.e = "u";
console.log(b.e, b === l, JSON.stringify(b));
const row = {
    name: "r",
    size: 2,
    on: true,
    data: {
        z: 1
    },
    tags: [
        "a"
    ],
    run: ()=>3,
    n: 0,
    more: "kept"
};
const r = row;
r.name = "renamed";
r.n = 5;
r.tags.push("b");
r.data.z = 8;
if (typeof r.on === "boolean") {
    r.on = !r.on;
}
if (r.size !== undefined) {
    r.size = r.size * 2;
}
console.log(row.name, row.n, row.tags.length, row.data.z, row.on, row.size, row.more);
if (typeof r.run === "function") {
    console.log(r.run());
}
const h = {
    o: "1",
    i: {
        t: "a",
        x: 1
    }
};
const holder = h;
if (holder.i.t === "a") {
    holder.i.x = 5;
}
holder.o = "2";
console.log(JSON.stringify(h));
class Item {
    a = 1;
}
const m = {
    c: new Item(),
    l: [
        "x"
    ],
    n: 1
};
const mixed = m;
mixed.n++;
if (typeof mixed.c !== "string") {
    mixed.c.a = 9;
}
if (typeof mixed.l !== "string") {
    mixed.l[0] = "z";
    mixed.l.push("w");
}
console.log(m.n, m.c.a, m.l.join());
let v = "v0";
class Live {
    count = 1;
    get text() {
        return v;
    }
}
const live = new Live();
const seen = live;
v = "v1";
function change(x) {
    x.count += 10;
}
change(seen);
console.log(seen.text, live.count);
const empty = {
    text: null,
    count: 1
};
const filled = empty;
filled.count++;
console.log(empty.count, filled.text);
