// Node twin of any_union_cast_writes.velt.
const s = {
    t: "b",
    y: "q"
};
const e = s;
if (e.t === "b") {
    e.y += "!";
}
console.log(s.y, JSON.stringify(s));
s.y = "later";
console.log(e.t === "b" ? e.y : "");
function change(v) {
    const e = v;
    switch(e.t){
        case "a":
            e.x++;
            break;
        case "b":
            e.y = "changed";
    }
}
const more = {
    t: "a",
    x: 1,
    extra: 2
};
const other = {
    t: "b",
    y: ""
};
change(more);
change(other);
console.log(more, other);
class Item {
    t = "b";
    y = "item";
}
const item = new Item();
change(item);
console.log(item.y);
const maybe = s;
if (maybe && maybe.t === "b") {
    maybe.y = "maybe";
}
console.log(s.y);
const list = [
    {
        t: "b",
        y: "1"
    },
    {
        t: "a",
        x: 1
    }
];
for (const e of list){
    if (e.t === "a") {
        e.x = 5;
    } else {
        e.y += "?";
    }
}
const es = list;
es.forEach((e)=>{
    if (e.t === "a") {
        e.x++;
    }
});
const first = es[0];
if (first.t === "b") {
    first.y += "!";
}
console.log(JSON.stringify(list), es.indexOf(first));
const leaves = [
    "q",
    1,
    {
        k: 2,
        v: "s"
    },
    {
        k: 1,
        v: 3
    }
];
for (const l of leaves){
    if (typeof l === "object") {
        if (l.k === 2) {
            l.v = "t";
        } else {
            l.v *= 2;
        }
    }
}
console.log(JSON.stringify(leaves));
const wide = {
    n: 1,
    m: 2
};
const named = wide;
if (typeof named !== "string") {
    named.n = 5;
}
console.log(wide.n, wide.m);
const res = {
    ok: true,
    v: {
        n: 1,
        z: 2
    }
};
const r = res;
if (r.ok) {
    r.v.n = 4;
}
console.log(JSON.stringify(res), JSON.stringify(r));
const shown = {
    s: 1,
    p: "p",
    more: true
};
const one = shown;
console.log(one === shown, JSON.stringify(one));
