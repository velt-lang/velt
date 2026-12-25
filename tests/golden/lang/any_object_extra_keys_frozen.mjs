// Node twin of any_object_extra_keys_frozen.velt: its .out is this program's output.


function back(x) {
  return x;
}

const src = { a: 1, b: 2 };
const p = src;
Object.freeze(p);
const v = back(p);
console.log(v.a, v.b, "b" in v, Object.isFrozen(p));
try {
  v.b = 9;
  console.log("written");
} catch (e) {
  console.log((e).message);
}
try {
  v.a = 9;
  console.log("written");
} catch (e) {
  console.log((e).message);
}
console.log(v.a, v.b);
