const v = {
    items: [
        1,
        2
    ],
    n: 1
};
function grow() {
    v.items.push(0);
    return 0;
}
function size(s) {
    return s.items.length + s.n;
}
function sizeAfter(s) {
    grow();
    return s.items.length;
}
function sizeAnd(s, n) {
    return s.items.length + n;
}
async function sizeLater(s) {
    await null;
    return s.items.length;
}
function reader(s) {
    return ()=>s.items.length;
}
function part(s) {
    return s.items;
}
function sum(s) {
    let total = 0;
    for(let i = 0; i < 3; i++){
        total += s.items.length;
        v.items.push(i);
    }
    return total;
}
function mark(s) {
    s.n = 5;
}
console.log(v.items.length, size(v));
console.log(sizeAfter(v), sizeAnd(v, grow()));
sizeLater(v).then((n)=>console.log(n));
const read = reader(v);
const items = part(v);
grow();
console.log(read(), items.length, sum(v), items.length);
mark(v);
console.log(v.n, size(v));
const u = {
    items: [
        1
    ],
    more: [
        "a"
    ]
};
const maybe = u;
u.items.push(2);
u.more.length = 0;
console.log(maybe.items?.length, maybe.more?.length);
class List {
    items = [
        1
    ];
}
const list = new List();
const seen = list;
list.items?.push(5);
console.log(seen.items?.length, seen.items, seen);
list.items = null;
console.log(seen.items);
