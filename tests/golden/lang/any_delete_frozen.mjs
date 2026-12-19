// Node twin of tests/golden/lang/any_delete_frozen.velt.
function tryDel(label, o, k) {
  try {
    const r = delete o[k];
    console.log(label, "deleted", r);
  } catch (e) {
    console.log(label, e instanceof TypeError, e.message);
  }
}
const lit = Object.freeze({ a: 1, b: "x" });
tryDel("lit", lit, "a");
tryDel("litmissing", lit, "zz");
const o = { a: 1, m: 2 };
Object.freeze(o);
const oa = o;
tryDel("obj", oa, "a");
tryDel("objmissing", oa, "q");
console.log(Reflect.deleteProperty(lit, "a"), Reflect.deleteProperty(oa, "a"), Reflect.deleteProperty(oa, "q"));
