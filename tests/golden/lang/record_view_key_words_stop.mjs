// Node twin of tests/golden/lang/record_view_key_words_stop.velt: the instance sealed.
class P {
  field_alpha = 0;
}
const x = Object.seal(new P());
const r = x;
const head = "field_alp";
r[head + "ha"] = 1;
console.log(x.field_alpha);
r[head + "hb"] = 3;
console.log("not reached");
