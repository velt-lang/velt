// The Node twin of object_view_adds_field_rows.velt.
const o = {
    name: "a",
    rows: [
        {
            n: 1,
            e: 0
        }
    ]
};
console.log("before");
const table = o;
table.name = "b";
for (const row of table.rows){
    row.n = 5;
    row.tag = "t";
}
console.log(JSON.stringify(o));
function add(item) {
    item.count = (item.count ?? 0) + 1;
}
const src = {
    k: "x",
    n: 1
};
add(src);
add(src);
const item = src;
item.k = "y";
console.log(src, "count" in item, Object.keys(item));
delete item.count;
console.log(src, "count" in item);
