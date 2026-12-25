function set(row, m) {
    row.m = m;
}
const o = {
    m: 1,
    n: 2
};
set(o, 5);
console.log(o.m);
const declared = o;
declared.m++;
let later;
later = o;
later.m++;
const held = {
    row: o
};
held.row.m++;
const back = (x)=>x;
back(o).m++;
const rows = [
    o
];
rows[0].m++;
const byName = new Map();
byName.set("a", o);
byName.get("a").m++;
console.log(o.m, declared.m, declared === later, back(o) === rows[0], later === o);
class Holder {
    row;
    constructor(x){
        this.row = x;
    }
}
new Holder(o).row.m = 20;
o.n = 3;
console.log(JSON.stringify(declared), o, Object.keys(declared), "n" in declared);
for (const k of [
    "m",
    "n",
    "z",
    "toString"
]){
    console.log(k, k in declared);
}
function bump(list) {
    for (const row of list){
        row.m *= 2;
    }
}
const xs = [
    {
        m: 1,
        n: "a"
    },
    {
        m: 2,
        n: "b"
    }
];
bump(xs);
console.log(xs);
function shift(s) {
    s.at.m += 100;
}
const outer = {
    at: {
        m: 1,
        k: "k"
    },
    z: 0
};
shift(outer);
console.log(JSON.stringify(outer));
class Point {
    m = 1;
    label = "p";
    get twice() {
        return this.m * 2;
    }
}
const point = new Point();
const hidden = point;
set(hidden, 21);
console.log(point.twice);
class Gauge {
    m = 0;
    high = 1;
    get kind() {
        return "g";
    }
    set level(x) {
        this.high = x;
    }
}
function pass(x) {
    return x;
}
const gauge = pass(new Gauge());
gauge.high = 7;
console.log(gauge.high, gauge.kind);
gauge.level = 5;
console.log(gauge.high);
async function wait(x) {
    return x;
}
(await wait(o)).m = 9;
console.log(o.m);
const id = "x";
const list = [
    1,
    2
];
const nothing = null;
const item = {
    id,
    list,
    maybe: nothing,
    n: 1
};
function change(i) {
    i.id += "y";
    i.list.push(3);
    i.maybe = "set";
    i.n = 4;
}
change(item);
console.log(item, list);
const open = {
    list: [
        1,
        2
    ],
    mixed: [
        1,
        "x"
    ],
    n: 1
};
const typed = open;
typed.n = 9;
typed.list.push(3);
typed.mixed[0] = "y";
console.log(JSON.stringify(open));
