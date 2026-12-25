const table = {
    a: {
        m: 1,
        n: 2
    },
    b: {
        m: 3,
        n: 4
    }
};
const byName = table;
byName.a.m = 5;
byName["b"].m += 1;
console.log(table.a.m, table.b.m, JSON.stringify(byName));
for (const row of Object.values(byName)){
    row.m = 6;
}
for(const key in byName){
    byName[key].m += key.length;
}
console.log(table.a.m, table.b.m, byName.a === table.a, Object.keys(byName).join());
table.a.m = 20;
console.log(byName.a.m);
const pair = [
    {
        m: 1,
        n: 2
    },
    3
];
const tuple = pair;
tuple[0].m = 7;
const [head, count] = tuple;
head.m += count;
console.log(pair[0].m, tuple[0].m, tuple[1]);
const cache = new Map([
    [
        "k",
        {
            m: 1,
            n: 2
        }
    ]
]);
const hit = cache.get("k");
hit.m = 8;
console.log(cache.get("k").m, hit.m);
const deep = {
    rows: [
        {
            m: 1,
            n: 2
        }
    ],
    names: {
        x: [
            {
                m: 3,
                n: 4
            }
        ]
    }
};
for (const row of deep.rows){
    row.m = 9;
}
const lists = deep.names;
lists.x[0].m = 10;
console.log(deep.rows[0].m, deep.names.x[0].m);
