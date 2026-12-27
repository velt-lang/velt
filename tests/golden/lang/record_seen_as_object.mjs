// Node twin of record_seen_as_object.velt.
const raw = JSON.parse('{"name":"d","items":[{"id":1,"next":{"id":2}},{"id":3,"x":1}],"meta":{"by":null},"more":true}');
const doc = raw;
doc.name += "!";
doc.items[0].id = 10;
doc.items[0].next.label = "deep";
doc.items.push({
    id: 5
});
doc.meta.n = 4;
doc.meta.by = "me";
console.log(JSON.stringify(raw), raw === doc);
for (const it of doc.items){
    it.id++;
}
delete doc.meta.n;
console.log(JSON.stringify(doc), Object.keys(doc).join(), "more" in doc);
console.log(doc.items.map((i)=>i.id).join(), doc.items[1].next === undefined);
const copy = {
    ...doc.meta,
    z: 1
};
copy.by = "other";
console.log(doc.meta.by, JSON.stringify(copy));
raw.name = "again";
console.log(doc.name);
const counts = {
    a: 1,
    b: 2
};
const seen = counts;
seen.a = 7;
seen.z = 3;
delete seen.b;
counts.a++;
console.log(JSON.stringify(counts), seen.a);
const drawn = JSON.parse('[{"kind":"circle","center":{"x":1},"r":3},{"kind":"poly","points":[{"x":0},{"x":1}]}]');
const shapes = drawn;
function move(s) {
    switch(s.kind){
        case "circle":
            s.center.x += 10;
            break;
        case "poly":
            for (const p of s.points){
                p.x -= 1;
            }
            s.points.push({
                x: 5
            });
    }
}
shapes.forEach(move);
console.log(JSON.stringify(drawn));
const given = JSON.parse('{"id":1,"q":0}');
const item = given;
item.id = 7;
function as(x) {
    return x;
}
as(given).label = "l";
console.log(JSON.stringify(given));
const held = JSON.parse('{"by":{"a":{"id":1}},"pair":[1,{"id":2}],"u":{"id":4}}');
const h = held;
h.by.a.id = 10;
h.pair[1].id = 20;
if (typeof h.u !== "string") {
    h.u.id = 40;
}
console.log(JSON.stringify(held));
const hooks = JSON.parse('{"n":1}');
const k = hooks;
k.n = 5;
console.log(JSON.stringify(hooks), k.done === undefined);
