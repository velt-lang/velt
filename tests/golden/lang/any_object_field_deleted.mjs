// Node twin of any_object_field_deleted.velt: prints its .out.

const a = {
    tag: "a",
    n: 9,
    z: 1
};
const v = a;
v.tag = "q";
console.log(a);
delete v.tag;
console.log(a, "tag" in a, Object.keys(a).length);
const b = {
    tag: "b",
    n: 9
};
delete b.tag;
console.log(b, b.tag);
b.tag = "again";
console.log(b, JSON.stringify(b));
delete b["tag"];
console.log("tag" in b);
const deep = {
    meta: {
        tag: "m",
        k: 1
    },
    list: [
        {
            tag: "l",
            k: 2
        },
        {
            k: 3
        }
    ]
};
delete deep.meta.tag;
for (const x of deep.list){
    delete x.tag;
}
console.log(JSON.stringify(deep));
function load() {
    return {
        id: 1,
        tag: "x",
        num: 2,
        flag: true,
        when: {
            y: 1
        },
        xs: [
            1
        ]
    };
}
const row = load();
delete row.num;
delete row.flag;
delete row.when;
delete row.xs;
console.log(row, row.num === undefined);
row.num = 5;
console.log(row.num + 1, row);
class Holder {
    held = {
        tag: "c",
        n: 1
    };
    drop() {
        delete this.held.tag;
    }
}
const holder = new Holder();
holder.drop();
console.log(holder.held);
function send(i) {
    console.log(JSON.stringify(i));
}
const raw = {
    tag: "a",
    n: 1,
    e: 0
};
const item = raw;
delete item.tag;
send(item);
send(raw);
console.log(raw === item);
const whole = {
    in: {
        a: 1,
        b: 2
    },
    rows: [
        {
            a: 3,
            b: 4
        }
    ],
    may: {
        a: 5,
        b: 6
    },
    more: 0
};
const outer = whole;
outer.in.b = 7;
delete outer.in.a;
delete outer.rows[0].a;
if (outer.may) {
    delete outer.may.a;
}
console.log(JSON.stringify(whole));
const kept = {
    tag: "k",
    n: 1
};
const always = kept;
always.tag = "l";
always.n++;
console.log(kept, always.tag.length, always === kept);
const some = {
    tag: "x",
    n: 1
};
const kind = some;
if (kind.tag === "x") {
    kind.n = 4;
}
console.log(some);
const { tag, ...rest } = kept;
const copy = {
    ...kept
};
delete copy.tag;
console.log(tag, rest, copy, kept);
const fixed = {
    x: 1,
    y: {
        on: true
    }
};
const held = fixed;
const loose = held;
delete loose.x;
console.log(Object.keys(loose), fixed.y.on);
