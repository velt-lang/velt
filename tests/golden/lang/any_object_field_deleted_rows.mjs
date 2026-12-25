// Node twin of any_object_field_deleted_rows.velt: prints its .out.

const mixed = [
    {
        tag: "a",
        n: 1
    },
    {
        n: 3
    }
];
for (const t of mixed){
    delete t.tag;
    t.n++;
}
console.log(JSON.stringify(mixed));
function strip(i) {
    delete i.tag;
    i.n *= 2;
}
const bare = {
    n: 5,
    more: true
};
strip(bare);
const one = bare;
one.n++;
console.log(bare, "tag" in bare);
