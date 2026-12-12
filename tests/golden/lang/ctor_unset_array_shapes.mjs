// Node twin of ctor_unset_array_shapes.velt.
class Outer {
  inner = null;
}
function kind(a) {
  switch (typeof a) {
    case "object":
      return "o";
    case "undefined":
      return "u";
  }
  return "?";
}
function kindOrOther(a) {
  switch (typeof a) {
    case "object":
      return "o";
    default:
      return "other";
  }
}
function probe(x) {
  const l = x.f;
  console.log(l ?? [0], kind(l), kindOrOther(l));
  switch (typeof l) {
    case "undefined":
      console.log("case undefined");
      break;
    case "object":
      console.log("case object");
      break;
  }
  console.log(l ?? "none");
  const z = l ?? "none";
  console.log(z);
  const ro = x.f;
  console.log(typeof ro, ro ?? [6], ro === undefined, ro ? "t" : "f");
  const o = new Outer();
  o.inner = x;
  if (o.inner !== null) {
    const f = o.inner.f;
    console.log(typeof o.inner.f, o.inner.f ?? [3], o.inner.f === undefined, o.inner.f ? "t" : "f");
    console.log(f === undefined);
  }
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
