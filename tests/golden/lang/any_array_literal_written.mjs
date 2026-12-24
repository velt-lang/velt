// Node twin of any_array_literal_written.velt: prints its .out.

const d = [
    null
];
d[0] = 4;
console.log(d[0]);
const c = [
    null,
    "s"
];
c[0] = 4;
console.log(c[0], c[1]);
class Box {
    items = [
        1,
        "a"
    ];
    raw;
    constructor(){
        this.raw = [
            true,
            null
        ];
    }
}
const b = new Box();
b.items[0] = "x";
b.items.push({
    k: 1
});
b.raw[1] = 7;
b.raw.unshift("first");
console.log(b.items, b.raw);
let late;
late = [
    1,
    2
];
late[2] = "three";
console.log(late, late.length);
const rows = [
    [
        1,
        2
    ],
    [
        "a"
    ]
];
rows[0][1] = "two";
rows[1].push(3);
rows[1][0] = null;
console.log(rows);
function f() {
    const local = [
        undefined,
        1
    ];
    local[0] = "l";
    const g = ()=>{
        local.push(false);
    };
    g();
    return local;
}
console.log(f());
const t = [
    null,
    "s"
];
const v = t;
t[0] = 4;
console.log(v[0], v[1], t);
const w = t;
w.push(9);
t[1] = "z";
console.log(w, t, w.length);
const n = [
    1,
    2,
    3
];
n[0] += 5;
n[1]++;
n.splice(2, 1, "end");
console.log(n, JSON.stringify(n));
const g = [
    [
        1
    ],
    2
];
g.push([
    5
]);
g[2][0] = "five";
g[0].push("one");
console.log(g);
class Sums {
    nums = [];
    add(x) {
        this.nums.push(x);
        return this.nums.length;
    }
}
const nums = [
    1,
    2,
    3
];
console.log(new Sums().add(4), nums.reduce((a, b)=>a + b, 0));
