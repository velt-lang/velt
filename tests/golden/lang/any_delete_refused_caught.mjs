// Node twin of tests/golden/lang/any_delete_refused_caught.velt.
class P {
  x = 1;
}
function tryDel(label, o, k) {
  try {
    const r = delete o[k];
    console.log(label, "deleted", r);
  } catch (e) {
    console.log(label, e instanceof TypeError, e.message);
  }
}
const xs = [1, 2];
tryDel("arr", xs, "length");
console.log(xs.length);
tryDel("arrfar", xs, 7);
const s = "abc";
tryDel("str", s, "length");
tryDel("strchar", s, 1);
tryDel("strfar", s, 5);
const o = { x: 1 };
Object.defineProperty(o, "k", { value: 1 });
tryDel("obj", o, "k");
const p = new P();
Object.defineProperty(p, "k", { value: 1 });
tryDel("inst", p, "k");
tryDel("num", 5, "x");
try {
  delete xs.length;
} catch (e) {
  console.log("member", e.message);
}
