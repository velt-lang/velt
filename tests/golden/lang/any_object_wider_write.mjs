// The Node twin of tests/golden/lang/any_object_wider_write.velt; its .out is what Node 22 prints.
// check: no leaks
// An object with a declared type can't hold what a wider type it is seen at takes (#6861). Where
// nothing reads that field of the object after the write, the program goes on: `console.log` of the
// view, or reads of the object that all come before.
const alone = { v: 1 };
const seen = alone;
seen.v = "text";
console.log(seen.v, seen);
const first = { v: 2, w: true };
console.log(first.v, first);
const later = first;
const wide = later;
wide.v = first.v + " more";
console.log(wide);
// In a function that makes the object, and in a loop that does.
function made(n) {
    const o = { v: n, tag: "f" };
    const before = o.v;
    const w = o;
    w.v = "f" + before;
    return `${w.v} ${w.tag}`;
}
console.log(made(3), made(4));
for (let i = 0; i < 2; i++) {
    const o = { v: i, at: i };
    console.log(o.v);
    const w = o;
    w.v = "loop";
    console.log(w.v, w.at);
}
// A value the field does hold is one write of one object.
const both = { v: 5, both: 1 };
const other = both;
other.v = 6;
console.log(both.v);
both.v = 7;
console.log(other.v);
