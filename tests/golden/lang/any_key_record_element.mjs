const ks = [];
let r = {
    a: 1,
    b: 2,
    "7": 7,
    long_key_text_1: 5
};
class Shrink {
    t;
    constructor(t){
        this.t = t;
    }
    toString() {
        ks.length = 0;
        return this.t;
    }
}
class Grow {
    toString() {
        for(let i = 0; i < 50; i++){
            ks.push("pad" + i);
        }
        return "long_key_text_" + 1;
    }
}
const log = [];
const at = (i)=>{
    log.push("i" + i);
    return i;
};
ks.push("a", 7, "long_key" + "_text_1");
console.log(r[ks[0]], r[ks[at(1)]], r[ks[2]], r[ks[0]] + r[ks[2]], log.join());
ks[0] = new Shrink("b");
console.log(r[ks[0]], ks.length);
ks.push(new Shrink("b" + ""));
r[ks[0]] = 20;
console.log(JSON.stringify(r), ks.length);
ks.push(new Shrink("a"));
r[ks[0]] += 5;
console.log(JSON.stringify(r), ks.length);
ks.push(new Grow());
console.log(r[ks[0]], ks.length);
ks[0] = new Grow();
r[ks[0]] = 6;
console.log(r["long_key_text_1"], ks.length);
const rows = [
    {
        k: "a"
    },
    {
        k: 7
    },
    {
        k: [
            "b"
        ]
    }
];
let s = 0;
for(let i = 0; i < 3; i++){
    s += r[rows[i].k];
    r[rows[i].k] = i;
    const k = rows[i].k;
    r[k] += 10;
    delete r[rows[0].k];
    r["a"] = 3;
}
console.log(s, JSON.stringify(r), rows[2].k in r, Object.hasOwn(r, rows[1].k));
const nested = [
    [
        "a"
    ],
    [
        null
    ],
    [
        true
    ]
];
const q = {
    a: "x",
    null: "n",
    true: "t"
};
console.log(nested.map((x)=>q[x[0]]).join(), q[nested[1][0]].length, q[nested[2][0]]);
const missing = [
    "zz",
    9
];
console.log(r[missing[0]], r[missing[1]], r[missing[0]] = 4, r[missing[0]]);
const late = async (i)=>{
    const v = r[ks2[i]];
    await null;
    r[ks2[i]] = v + await Promise.resolve(1);
    return r[ks2[i]];
};
const ks2 = [
    "b",
    7
];
console.log(await late(0), await late(1));
