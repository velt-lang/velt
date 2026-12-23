// Node twin of element_assign_moved.velt.
function rows() {
    return [
        [
            1,
            "a"
        ],
        [
            2,
            "b"
        ]
    ];
}
function objs() {
    return [
        {
            n: 1,
            s: "a"
        },
        {
            n: 2,
            s: "b"
        }
    ];
}
const xs = rows();
const f = ()=>{
    xs.shift();
    return "q";
};
xs[0][1] = f();
console.log(xs);
const kept = rows();
const first = kept[0];
const g = ()=>{
    kept.reverse();
    return "q";
};
kept[0][1] = g();
console.log(kept, first);
const spliced = rows();
spliced[0][0] = spliced.splice(0, 1).length + 10;
console.log(spliced);
const popped = rows();
popped[1][1] = popped.pop()[1] + "!";
console.log(popped);
const emptied = rows();
const h = ()=>{
    emptied.length = 0;
    emptied.push([
        7,
        "new"
    ]);
    return 5;
};
emptied[0][0] += h();
console.log(emptied);
const os = objs();
const shiftObj = ()=>{
    os.shift();
    return "q";
};
os[0].s = shiftObj();
console.log(os);
const sorted = objs();
const sort = ()=>{
    sorted.sort((a, b)=>b.n - a.n);
    return 9;
};
sorted[0].n = sort();
console.log(sorted);
const filled = objs();
const fill = ()=>{
    filled.fill({
        n: 3,
        s: "f"
    });
    return 9;
};
filled[1].n = fill();
console.log(filled[0], filled[1]);
const deep = [
    [
        [
            1,
            "a"
        ],
        1
    ],
    [
        [
            2,
            "b"
        ],
        2
    ]
];
const shiftDeep = ()=>{
    deep.shift();
    return "q";
};
deep[0][0][1] = shiftDeep();
console.log(deep);
function moved(ys, change) {
    const v = ()=>{
        change(ys);
        return 8;
    };
    ys[0][1] = v();
    return ys;
}
console.log(moved([
    [
        "a",
        1
    ],
    [
        "b",
        2
    ]
], (zs)=>{
    zs.shift();
}));
console.log(moved([
    [
        1,
        1
    ],
    [
        2,
        2
    ]
], (zs)=>{
    zs.reverse();
}));
class Queue {
    items = rows();
    take() {
        this.items.shift();
        return "taken";
    }
    run() {
        this.items[0][1] = this.take();
        return this.items;
    }
}
console.log(new Queue().run());
const plain = rows();
const count = ()=>plain.length;
plain[1][0] = count();
console.log(plain);
class Item {
    s;
    n = 0;
    pos = new Pos();
    constructor(s){
        this.s = s;
    }
}
class Pos {
    x = 1;
}
const items = ()=>[
        new Item("a"),
        new Item("b"),
        new Item("c")
    ];
const text = (xs)=>xs.map((x)=>`${x.s}${x.n}${x.pos.x}`).join(" ");
const left = items();
left[2].s = left.pop().s + "!";
console.log(text(left));
const mirrored = items();
mirrored[0].s = (mirrored.reverse(), "v");
console.log(text(mirrored));
const queue = items();
const drop = ()=>{
    queue.shift();
    return 7;
};
queue[0].n = drop();
queue[1].n += drop();
queue[0].s += `${drop()}`;
console.log(text(queue));
const places = items();
places[2].pos.x = (places.pop(), 5);
places[0].pos.x = (places.reverse(), 6);
console.log(text(places));
const table = [
    items(),
    [
        new Item("z")
    ]
];
table[0][0].s = (table.reverse(), "g");
table[1][1].s = (table.pop(), "gone");
console.log(table.map(text).join(" | "));
const links = [
    [
        1,
        new Item("p")
    ],
    [
        2,
        new Item("q")
    ]
];
links[0][1].s = (links.reverse(), "r");
console.log(links.map(([k, x])=>k + x.s).join(" "));
class Shop {
    list = items();
    sell() {
        return this.list.splice(0, 1)[0].s;
    }
    run() {
        this.list[0].s = this.sell() + "2";
        this.list[1].s = this.sell() + "3";
        return text(this.list);
    }
}
console.log(new Shop().run());
