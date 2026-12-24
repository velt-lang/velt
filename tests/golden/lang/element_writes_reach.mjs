const rows = [
    {
        name: "a",
        age: 1,
        id: 1
    },
    {
        name: "b",
        age: 2,
        id: 2
    }
];
const db = {
    rows
};
function first(us) {
    return us[0];
}
function birthday(u) {
    u.age++;
}
birthday(first(db.rows));
console.log(rows[0].age);
let cur = null;
function pick(i) {
    cur = db.rows[i];
}
pick(1);
if (cur) {
    cur.age = 50;
}
console.log(rows[1].age);
db.rows.forEach((u)=>{
    u.age += 1;
});
console.log(rows.map((r)=>r.age).join());
class Sel {
    u = undefined;
    set(us) {
        this.u = us.find((x)=>x.name === "b");
    }
}
const sel = new Sel();
sel.set(db.rows);
if (sel.u) {
    sel.u.age = 9;
}
console.log(rows[1].age);
const [p, q] = db.rows;
p.age = 70;
q.age += 1;
console.log(rows.map((r)=>r.age).join());
const src = [
    {
        o: {
            k: 1,
            z: 2
        },
        n: 1,
        x: "q"
    },
    {
        o: {
            k: 3,
            z: 4
        },
        n: 2,
        x: "r"
    }
];
for (const e of src){
    e.o.k += 76;
}
const o = src[0].o;
o.k++;
console.log(JSON.stringify(src));
const byKey = new Map();
for (const r of src){
    byKey.set("k" + r.n, r);
}
byKey.get("k2").n = 20;
const later = (r)=>()=>{
        r.n = 30;
    };
later(src[0])();
console.log(src[0].n, src[1].n);
const again = src[1];
again.n = 40;
console.log(src[1].n);
const record = {
    a: {
        n: 1,
        o: {
            k: 1
        },
        x: 1
    }
};
const rows2 = record;
rows2["a"].n = 6;
for (const v of Object.values(rows2)){
    v.n++;
}
const pair = [
    {
        n: 1,
        o: {
            k: 1
        },
        x: 2
    },
    "s"
];
const [head] = pair;
head.n = 8;
console.log(record.a.n, pair[0].n);
function* each() {
    yield src[0];
}
for (const r of each()){
    r.n = 50;
}
const mixed = [
    {
        n: 0,
        o: {
            k: 0
        }
    }
];
const alias = mixed;
alias.push(src[1]);
mixed[1].n = 60;
class Held {
    rows = [];
    last = null;
}
const held = new Held();
held.rows = src;
held.last = held.rows[0];
held.last.o.k = 5;
console.log(JSON.stringify(src), mixed[0].n);
function eachOf(xs, f) {
    for (const x of xs){
        f(x);
    }
}
class Box {
    items = [];
    add(x) {
        this.items.push(x);
        return this;
    }
    each(f) {
        this.items.forEach((x)=>f(x));
    }
}
const others = [
    {
        n: 0,
        o: {
            k: 0
        }
    }
];
eachOf(others, (r)=>{
    r.n = -1;
});
eachOf(src, (r)=>{
    r.n = 70;
});
new Box().add(others[0]).each((r)=>{
    r.o.k = -2;
});
new Box().add(src[1]).each((r)=>{
    r.o.k = 71;
});
const table = {
    p: {
        n: 1,
        o: {
            k: 1
        },
        x: 1
    }
};
const held2 = table;
class Statics {
    static one = held2["p"];
}
Statics.one.n = 72;
console.log(JSON.stringify(src), JSON.stringify(others), table.p.n);
