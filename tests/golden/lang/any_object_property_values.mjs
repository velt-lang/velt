// The Node twin of any_object_property_values.velt.
const o = {
    v: 1,
    w: "s",
    x: {
        a: 1
    },
    list: {
        v: 2
    }
};
o.v = "s";
o.w = null;
o.x = {
    b: 2
};
o["list"] = [
    1,
    "two"
];
console.log(o, JSON.stringify(o));
const items = {
    v: 1,
    e: 0,
    next: {
        v: 2,
        e: 0,
        next: null
    }
};
const first = items;
first.v = 5;
const second = first.next;
first.next = null;
console.log(JSON.stringify(items), second?.v);
first.next = {
    v: 7,
    next: second
};
items.next.v = 8;
console.log(JSON.stringify(items), first.next.v);
const root = {
    v: 1,
    l: null,
    r: {
        v: 2,
        l: null,
        r: null
    }
};
const tree = root;
tree.l = tree.r;
tree.r = null;
tree.v = 4;
console.log(JSON.stringify(root));
const source = {
    v: 1,
    tags: [
        "old"
    ]
};
const wide = source;
wide.v = "x";
source.tags = null;
console.log(source, wide.v, wide.tags);
source.v = 3;
wide.tags = "none";
console.log(source, wide.v, wide.tags);
const rows = [];
for(let i = 0; i < 3; i++)rows.push(make());
function make() {
    return {
        on: false,
        at: {
            z: 1
        }
    };
}
function set(row) {
    row.on = "yes";
    row.at = undefined;
}
set(rows[1]);
console.log(rows);
class Holder {
    held = {
        v: 1
    };
    put() {
        this.held.v = [
            "a"
        ];
        this.held.v.push("b");
    }
}
const h = new Holder();
h.put();
console.log(h.held);
const names = [
    {
        name: "a"
    },
    {
        name: "b"
    }
];
const other = {
    name: "x"
};
other.name = 4;
let text = "";
for (const n of names)text += n.name;
console.log(text, other);
