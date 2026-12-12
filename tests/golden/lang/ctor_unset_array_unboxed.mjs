// Node twin of ctor_unset_array_unboxed.velt.
function isSet(a) {
  return a ? "y" : "n";
}
function probe(x) {
  const l = x.f;
  console.log(typeof l, l === undefined, l == null);
  if (!l) {
    console.log("unset");
  } else {
    console.log("set", l.length);
  }
  console.log(!x.f ? "field unset" : "field set", isSet(x.f));
}
class H {
  f;
  constructor() {
    probe(this);
    this.f = [1, 2];
    probe(this);
  }
}
new H();
