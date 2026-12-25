// Node twin of any_object_field_added_deleted.velt: prints its .out.

const other = {
    tag: "b",
    n: 9
};
other.tag = "c";
const lone = {
    n: 3
};
const item = lone;
delete item.tag;
item.n++;
console.log(lone, "tag" in lone, other);
const list = [
    {
        tag: "a",
        n: 1
    },
    {
        n: 3
    }
];
const items = list;
items[0].tag = "b";
for (const t of items){
    delete t.tag;
    t.n++;
}
console.log(list, JSON.stringify(list));
const two = {
    n: 2
};
const t = two;
t.tag = "new";
t.n++;
console.log(two, t.tag, Object.keys(two));
delete t.tag;
t.n++;
console.log(two, t.tag, "tag" in two, Object.keys(two));
t.tag = "again";
console.log(two, two.tag);
two.tag = "any";
console.log(t.tag);
delete two.tag;
console.log(t, t.tag === undefined, JSON.stringify(two));
const held = {
    in: {
        n: 5
    }
};
const h = held;
delete h.in.tag;
h.in.n++;
h.in.tag = "deep";
console.log(held);
