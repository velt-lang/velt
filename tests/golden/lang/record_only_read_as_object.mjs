// Node twin of record_only_read_as_object.velt.
function load(s) {
    const v = JSON.parse(s);
    if (typeof v !== "object" || v === null) {
        throw new Error("no object");
    }
    return v;
}
const flat = load('{"name":"a","n":1,"more":{"x":[1]}}');
console.log(flat.name, flat.n);
const raw = JSON.parse('{"title":"t","owner":{"name":"o","z":1},"rows":[1,2]}');
const doc = raw;
console.log(doc.title, doc.owner.name);
const counts = {
    p: 1,
    q: 2
};
const held = counts;
console.log(held.p);
