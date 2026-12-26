// Node twin of record_held_as_any_cast.velt: prints its .out.

function bump(x) {
    x.p = 5;
}
function as(x) {
    return x;
}
const r = {
    p: 1
};
const m = r;
bump(m);
console.log(r["p"]);
m.p = 6;
console.log(r["p"]);
as(r).p = 7;
console.log(r["p"]);
r.s = 8;
console.log(r);
const xs = JSON.parse('[{"m":1,"n":2},{"m":3}]');
for (const x of xs){
    x.m = 9;
}
const record = {
    m: 1
};
const mixed = [
    record,
    {
        m: 3,
        n: 1
    }
];
for (const x of mixed){
    x.m = 9;
}
console.log(xs, record, mixed[1].m);
const data = JSON.parse('{"users":[{"name":"a"},{"name":"b","age":3}],"first":{"name":"f"}}');
const first = data.first;
first.age = 9;
for (const u of data.users){
    u.age = (u.age ?? 0) + 1;
}
console.log(JSON.stringify(data));
const again = data.first;
console.log(again === first, again.age, Object.keys(again));
delete first.age;
console.log(JSON.stringify(data.first), "age" in first);
function load(s) {
    const v = JSON.parse(s);
    const c = v;
    c.port ??= 80;
    return c;
}
const direct = JSON.parse('{"host":"h"}');
direct.host = "x";
console.log(load('{"host":"a"}'), direct);
