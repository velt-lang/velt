const doc = {
    version: 3,
    shapes: [
        {
            name: "a",
            color: "red",
            points: [
                {
                    x: 1,
                    y: 2,
                    z: 0
                },
                {
                    x: 3,
                    y: 4,
                    z: 0
                }
            ]
        }
    ]
};
function move(d, by) {
    for (const s of d.shapes){
        for (const p of s.points){
            p.x += by;
            p.y -= by;
        }
        s.name += "'";
    }
}
move(doc, 10);
console.log(JSON.stringify(doc));
console.log(doc.shapes.flatMap((s)=>s.points).reduce((sum, p)=>sum + p.x * p.y, 0));
function double(t) {
    t.id *= 2;
    return t.id + t.children.reduce((sum, c)=>sum + double(c), 0);
}
const tree = {
    id: 1,
    w: 1,
    children: [
        {
            id: 2,
            w: 2,
            children: []
        },
        {
            id: 3,
            w: 3,
            children: [
                {
                    id: 4,
                    w: 4,
                    children: []
                }
            ]
        }
    ]
};
console.log(double(tree), JSON.stringify(tree));
const table = {
    rows: [
        {
            m: 1,
            n: "a"
        }
    ],
    more: null,
    grid: [
        [
            {
                m: 2,
                n: "b"
            }
        ],
        []
    ],
    fixed: [
        {
            m: 3,
            n: "c"
        }
    ]
};
const t = table;
t.rows[0].m = 10;
t.grid[0][0].m = 20;
t.fixed[0].m = 30;
console.log(t.rows.length, t.more, t.grid[1].length, table.rows[0], table.grid[0][0], table.fixed[0]);
const list = {
    v: 1,
    k: "a",
    next: {
        v: 2,
        k: "b",
        next: {
            v: 3,
            k: "c",
            next: null
        }
    }
};
for(let at = list; at; at = at.next){
    at.v *= 10;
}
console.log(JSON.stringify(list));
const person = {
    name: "a",
    x: 1,
    parent: null
};
const p = person;
person.parent = {
    name: "root",
    x: 2,
    parent: null
};
p.parent.name = "ROOT";
console.log(person.parent.name, p.parent === p.parent, p.boss);
p.parent = null;
console.log(person.parent);
class Item {
    n = "i";
    m;
    constructor(m){
        this.m = m;
    }
    get twice() {
        return this.m * 2;
    }
}
class Holder {
    rows = [
        new Item(1),
        new Item(2)
    ];
}
const holder = new Holder();
const held = holder;
const h = held;
h.rows.find((r)=>r.m === 2).m = 40;
const seen = new Map();
h.rows.forEach((r, i)=>seen.set(r, `row ${i}`));
console.log(holder.rows[1].twice, h.rows[1] === h.rows[1], seen.get(h.rows[1]));
const box = {
    rows: [
        {
            m: 3,
            n: 1
        },
        {
            m: 2,
            n: 2
        },
        {
            m: 1,
            n: 3
        }
    ]
};
const rows = box.rows;
rows.reverse();
console.log(JSON.stringify(box.rows));
[rows[0], rows[2]] = [
    rows[2],
    rows[0]
];
rows.unshift(rows.pop());
console.log(JSON.stringify(box.rows));
const other = {
    list: [
        1,
        2
    ],
    pair: [
        "k",
        1
    ],
    rows: [
        {
            m: 5,
            n: 5
        }
    ]
};
const o = other;
console.log(o.list.length, o.pair[0], o.rows.map((r)=>r.m));
function edit(k) {
    for (const i of k.items){
        if (i.t === "a") {
            i.x = 5;
        } else {
            i.y = "w";
        }
    }
    k.items.reverse();
    for (const row of k.deep ?? []){
        row.forEach((i)=>{
            if (i.t === "b") i.y += "!";
        });
    }
}
const mixed = {
    items: [
        {
            t: "a",
            x: 1,
            e: 0
        },
        {
            t: "b",
            y: "q",
            e: 0
        }
    ],
    deep: [
        [
            {
                t: "a",
                x: 1,
                e: 0
            }
        ],
        [
            {
                t: "b",
                y: "z",
                e: 1
            }
        ]
    ]
};
edit(mixed);
console.log(JSON.stringify(mixed), mixed.items[0] === mixed.items[0]);
