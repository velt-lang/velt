// Node twin of record_tuple_part.velt.
const raw = JSON.parse('{"list":[{"c":"x","z":1},7],"tag":""}');
const d = raw;
d.tag = "t";
raw.list[0].c = "y";
d.list[1] = 8;
function show(x) {
    return JSON.stringify(x.list ?? 0) + (x === raw);
}
console.log(show(d), JSON.stringify({
    ...d
}));
raw.list[0] = null;
console.log(d.list[0] === null, JSON.stringify(raw));
d.list = [
    {
        c: "new"
    },
    1
];
d.list[0].n = 2;
console.log(JSON.stringify(raw), d.list[0]?.n);
