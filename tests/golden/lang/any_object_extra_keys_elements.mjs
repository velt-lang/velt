// An `any` that a write through `any` puts into an array, a map, a set, a record or a generic class's
// field keeps the keys the element type lacks, as Node's object does (#5360).

const make = ()=>{
    const s = Object.create(null);
    s.d = 1;
    s.head = 2;
    return s;
};
const show = (a)=>`${a.head} ${Object.keys(a).join()}`;
const list = [];
const a = list;
a.push(make());
a.unshift(make());
a.push(make(), make());
a[0] = make();
a.splice(1, 1, make());
console.log(list.map((s)=>show(s)).join(" | "));
const map = new Map();
map.set("k", make());
console.log(show(map.get("k")));
const set = new Set();
set.add(make());
console.log(show([
    ...set
][0]));
const record = {};
const r = record;
r.k = make();
for (const key of [
    "l",
    "m"
]){
    r[key] = make();
}
console.log(show(record["k"]), "|", show(record["l"]), "|", show(record["m"]));
const nested = [
    []
];
const n = nested;
n[0].push(make());
n.push([
    make()
]);
console.log(show(nested[0][0]), "|", show(nested[1][0]));
class Box {
    value = null;
    all = [];
    put(x) {
        this.value = x;
    }
}
const box = new Box();
const b = box;
b.put(make());
console.log(show(box.value));
b.value = make();
b.all.push(make());
console.log(show(box.value), "|", show(box.all[0]));
