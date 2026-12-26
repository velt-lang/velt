// Node twin of object_keys_field_after_extra.velt: prints object_keys_field_after_extra.out.
const show = (o)=>`${Object.keys(o).join()} ${JSON.stringify(o)}`;
const m = {
    count: 1,
    z: 1
};
const b = {
    ...m,
    count: 2
};
b.v = 1;
b.name = "b";
console.log(show(b), b);
b.w = 2;
b.age = 3;
b.name = "again";
console.log(show(b), show({
    ...b
}), show({
    ...b,
    count: 9
}));
delete b.name;
b.name = "last";
console.log(show(b));
for(const k in b){
    console.log(k);
}
const e = {
    ...{
        count: 1,
        name: "a",
        z: 1
    }
};
delete e.name;
e.q = 1;
e.name = "y";
console.log(show(e), Object.entries(e).join("|"));
delete e.q;
e.q = 2;
console.log(show(e));
const c = {
    a: 1
};
c.hidden = 1;
c.b = "late";
console.log(c, Object.keys(c).join());
c["c"] = "any";
c.more = 2;
console.log(c, c.b, "b" in c, c.b, structuredClone(c));
const copy = {
    ...c
};
delete copy.b;
copy.b = "x";
console.log(copy, c);
const d = {
    a: 1
};
Object.assign(d, {
    b: "1"
});
d.x = 1;
d.c ??= "2";
console.log(d);
