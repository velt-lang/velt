// Node twin of tests/golden/lang/record_view_key_words_heap.velt: the instances sealed.
class P {
  field_alpha = 0;
  a_rather_long_field_name_one = 0;
}

function long(end) {
  return "a_rather_long_field_name_" + end;
}
function put(r, end, v) {
  const k = long(end);
  r[k] = v;
}
let seen = 0;
for (let i = 0; i < 1000; i++) {
  const y = Object.seal(new P());
  put(y, "one", i);
  if (y.a_rather_long_field_name_one === i) {
    seen++;
  }
}
console.log(seen);
const z = Object.seal(new P());
const rz = z;
put(rz, "one", 1);
console.log(z.a_rather_long_field_name_one);
put(rz, "two", 2);
console.log("not reached", z.a_rather_long_field_name_one);
