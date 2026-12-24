// Node twin of any_str_literal_boxes_uncaught.velt.
function held(v) {
  return String(v);
}
const xs = ["a", "b", "a"];
console.log(xs.join(), held("c"));
throw new Error("ends " + held("d"));
