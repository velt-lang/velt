// The Node twin of record_view_key_words.velt.
// Keys built at run time written in turn through a view of a class instance (velt_vir
// lower/record_view.rs `view_key_seen`): a key the view took before is written with no test, so
// another key must never pass for it. Two keys of one length sharing their first eight bytes
// (inline strings, compared in full); and in many views, a long key the instance has, then one
// of the same length it doesn't, built after the first one's buffer was freed (heap strings,
// never kept: the allocator hands that buffer out again). The second of each goes to the view
// made a copy.
class P {
  field_alpha = 0;
  a_rather_long_field_name_one = 0;
}
const x= new P();
const r = x;
const head = "field_alp";
r[head + "ha"] = 1;
r[head + "ha"] = 2;
r[head + "hb"] = 3;
console.log(x.field_alpha, r.field_alpha, r.field_alphb, Object.keys(r).join(","));

function long(end) {
  return "a_rather_long_field_name_" + end;
}
function put(r, end, v) {
  const k = long(end);
  r[k] = v;
}
let seen = 0;
for (let i = 0; i < 10000; i++) {
  const y= new P();
  const ry = y;
  put(ry, "one", i);
  put(ry, "two", i);
  if (y.a_rather_long_field_name_one === i && ry[long("two")] === i) {
    seen++;
  }
}
console.log(seen);
