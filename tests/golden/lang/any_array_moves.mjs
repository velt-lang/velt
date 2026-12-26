function swap(rows, i, j) {
    const kept = rows[i];
    rows[i] = rows[j];
    rows[j] = kept;
}
function show(what, change) {
    const xs = [
        {
            m: 3,
            n: "c"
        },
        {
            m: 2,
            n: "b"
        },
        {
            m: 1,
            n: "a"
        }
    ];
    change(xs);
    console.log(what, xs.map((x)=>`${x.m}${x.n}`).join());
}
show("swap", (rows)=>swap(rows, 0, 2));
show("pattern", (rows)=>{
    [rows[0], rows[1]] = [
        rows[1],
        rows[0]
    ];
});
show("assigned", (rows)=>{
    rows[0] = rows.find((r)=>r.m === 1);
});
show("reverse", (rows)=>rows.reverse());
show("splice", (rows)=>rows.splice(0, 1));
show("splice in", (rows)=>rows.splice(1, 1, rows[0]));
show("copyWithin", (rows)=>rows.copyWithin(0, 1));
show("fill", (rows)=>rows.fill(rows[1]));
show("unshift", (rows)=>rows.unshift(rows[2]));
show("shift, push", (rows)=>rows.push(rows.shift()));
show("sort", (rows)=>rows.sort((a, b)=>a.m - b.m));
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
const own = [];
for (const r of xs){
    own.push(r);
}
own.reverse();
console.log(own.map((r)=>r.m).join(), xs[0].m);
