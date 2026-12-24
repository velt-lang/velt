// Node twin of tests/golden/lang/object_spread_fields_unseen.velt.
const known = {
    a: 1
};
const n = {
    b: 3
};
const c = [
    1
].length > 0;
const counted = (o)=>{
    const p = o ?? {
        a: 0,
        ...n
    };
    p.a += 1;
    return p.a;
};
console.log(counted(), counted({
    a: 4
}));
const updated = (xs, i)=>xs.map((x, k)=>k === i ? {
            ...x,
            ...n
        } : x);
const back = updated([
    known,
    {
        a: 6
    }
], 1);
console.log(back.length, back[1].a);
const rows = [
    {
        x: known
    },
    {
        x: {
            a: 2,
            ...n
        }
    }
];
rows[1].x.a = 7;
for (const r of rows){
    r.x.a++;
}
const total = (xs)=>xs.length;
console.log(total(rows), rows.map((r)=>r.x.a).join());
const made = [
    1,
    2
].map((i)=>i === 1 ? known : {
        a: i,
        ...n
    });
made[0].a = 6;
console.log(made[0].a, known.a);
const inner = [
    [
        known
    ],
    [
        {
            a: 2,
            ...n
        }
    ]
];
inner[1][0].a = 5;
console.log(inner[1][0].a);
const list = [
    known,
    c ? {
        a: 2,
        ...n
    } : {
        a: 3
    }
];
const size = (xs)=>xs.length;
list[1].a = 7;
console.log(size(list), list[1].a);
