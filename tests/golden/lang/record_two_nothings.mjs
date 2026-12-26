// Node twin of record_two_nothings.velt.
const raw = JSON.parse('{"pos":2,"b":{"tag":7}}');
const c = raw;
c.b.tag = 2;
console.log(c.b.tag, JSON.stringify(raw), c.b === c.b, c.b === raw.b);
if (c.b) {
    c.b.tag += 1;
}
const held = c.b;
if (held) {
    held.tag *= 10;
}
console.log(raw.b.tag);
c.b = null;
console.log(raw.b, c.b === null);
c.b = {
    tag: 1
};
raw.b.tag = 5;
console.log(c.b?.tag);
c.b = undefined;
console.log(c.b === undefined, "b" in raw);
const text = `{"plain":{"tag":1},"text":{"tag":2},"union":{"k":"a","v":3},"part":{"in":{"tag":4}},
  "list":[{"tag":5},null],"pair":[{"tag":6},0],"by":{"k":{"tag":7}}}`;
const all = JSON.parse(text);
const t = all;
t.plain.tag += 10;
if (t.text && typeof t.text !== "string") {
    t.text.tag += 10;
}
const u = t.union;
if (u && u.k === "a") {
    u.v += 10;
}
t.part.in.tag += 10;
for (const x of t.list){
    if (x) {
        x.tag += 10;
    }
}
t.pair[0].tag += 10;
t.by["k"].tag += 10;
console.log(JSON.stringify(all));
