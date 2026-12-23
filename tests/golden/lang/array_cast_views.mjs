const rows = [
    {
        m: 1,
        n: 2
    },
    {
        m: 3,
        n: 4
    }
];
for (const row of rows){
    row.m = 9;
}
console.log(rows[0].m, rows[1].m, JSON.stringify(rows));
const seen = rows;
seen[0].m = 5;
seen[1].m += 2;
seen[1].m++;
console.log(rows[0].m, rows[1].m, seen[0].m, seen[0] === rows[0]);
seen.forEach((row, i)=>{
    row.m = i;
});
seen.map((row)=>row)[0].m = 7;
console.log(rows[0].m, rows[1].m, seen.length, JSON.stringify(seen));
rows[1].m = 20;
console.log(seen[1].m, seen.reduce((sum, row)=>sum + row.m, 0));
seen.sort((a, b)=>b.m - a.m);
console.log(rows[0].m, rows[1].m);
const first = seen.find((row)=>row.m === 7);
if (first) {
    first.m = 70;
}
console.log(rows[1].m);
function bump(value) {
    for (const row of value){
        row.m += 1;
    }
}
const typed = [
    {
        m: 1,
        n: 2
    },
    {
        m: 2,
        n: 3
    }
];
bump(typed);
console.log(JSON.stringify(typed));
const nested = [
    [
        {
            m: 1,
            n: 2
        }
    ],
    []
];
const grid = nested;
grid[0][0].m = 4;
console.log(nested[0][0].m, grid[1].length);
const gaps = [
    {
        m: 1,
        n: 2
    },
    null
];
const maybe = gaps;
const one = maybe[0];
if (one) {
    one.m = 8;
}
console.log(gaps[0].m, maybe[1]);
class Point {
    x = 1;
    y = 2;
}
const points = [
    new Point(),
    new Point()
];
for (const p of points){
    p.x = 6;
}
console.log(points[0].x, points[1].x + points[1].y);
async function later(value) {
    const held = value;
    await null;
    held[0].m = 100;
}
later(typed).then(()=>console.log(typed[0].m, typed[0].n));
